import { invoke } from '@tauri-apps/api/core'
import { computed, ref } from 'vue'
import type {
  ActionPlan,
  AiConfigView,
  AiProfileView,
  ConnectionTestResult,
  ModelsFetchResult,
  PlanExecutionReport,
  PlanRevertReport,
  PlanningOutcome,
  ProfileProbeInput,
  ProviderPreset,
  SaveAiProfileInput,
  SentinelAlert,
} from '../types/ipc'

/** 记录已自动触发过 AI 诊断的哨兵事件 ID，避免重复消耗额度 */
const diagnosedAlertIds = new Set<string>()

export interface AiChatEntry {
  id: string
  role: 'user' | 'assistant'
  text: string
  createdAt: number
  l0CallsUsed?: number
  degradedReadOnly?: boolean
  plan?: ActionPlan | null
  planStatus?: 'pending' | 'executing' | 'executed' | 'rejected' | 'reverted'
  executionReport?: PlanExecutionReport | null
  revertReport?: PlanRevertReport | null
  error?: string | null
}

/* ═══════════ 模块级单例状态（TitleBar / IslandWindow / AiDrawer / SettingsPanel 共享） ═══════════ */

const presets = ref<ProviderPreset[]>([])
const config = ref<AiConfigView>({
  enabled: true,
  active_profile_id: null,
  timeout_sec: 15,
  profiles: [],
})

const configLoaded = ref(false)
const drawerOpen = ref(false)
const sending = ref(false)
const entries = ref<AiChatEntry[]>([])
const lastError = ref('')

let initPromise: Promise<void> | null = null

function errMessage(e: unknown): string {
  return typeof e === 'string' ? e : e instanceof Error ? e.message : String(e ?? '未知错误')
}

export function useAi() {
  const profiles = computed<AiProfileView[]>(() => config.value.profiles)
  const activeProfileId = computed(() => config.value.active_profile_id ?? null)
  const activeProfile = computed<AiProfileView | null>(() => {
    const id = config.value.active_profile_id
    if (!id) return null
    return config.value.profiles.find((p) => p.id === id) ?? null
  })
  /** 是否已配置可用模型（不再依赖 aiEnabled 开关门控） */
  const hasConfiguredProfile = computed(
    () => Boolean(activeProfile.value && activeProfile.value.model.trim().length > 0),
  )
  const aiEnabled = computed(() => hasConfiguredProfile.value)

  async function loadConfig(force = false): Promise<void> {
    if (configLoaded.value && !force) return
    if (initPromise && !force) return initPromise

    initPromise = (async () => {
      try {
        const [presetList, cfg] = await Promise.all([
          presets.value.length > 0
            ? Promise.resolve(presets.value)
            : invoke<ProviderPreset[]>('ai_list_provider_presets'),
          invoke<AiConfigView>('ai_get_config'),
        ])
        presets.value = presetList
        config.value = cfg
        configLoaded.value = true
      } catch (e) {
        lastError.value = errMessage(e)
      } finally {
        initPromise = null
      }
    })()

    return initPromise
  }

  async function setEnabled(enabled: boolean): Promise<AiConfigView> {
    const next = await invoke<AiConfigView>('ai_set_enabled', { enabled })
    config.value = next
    return next
  }

  async function saveProfile(
    profile: SaveAiProfileInput,
    setActive = false,
  ): Promise<AiConfigView> {
    const next = await invoke<AiConfigView>('ai_save_profile', {
      profile,
      setActive,
    })
    config.value = next
    return next
  }

  async function deleteProfile(profileId: string): Promise<AiConfigView> {
    const next = await invoke<AiConfigView>('ai_delete_profile', { profileId })
    config.value = next
    return next
  }

  async function setActiveProfile(profileId: string): Promise<AiConfigView> {
    const next = await invoke<AiConfigView>('ai_set_active_profile', { profileId })
    config.value = next
    return next
  }

  async function fetchModels(
    profileId?: string | null,
    draft?: ProfileProbeInput | null,
  ): Promise<ModelsFetchResult> {
    const res = await invoke<ModelsFetchResult>('ai_fetch_models', {
      profileId: profileId ?? null,
      draft: draft ?? null,
    })
    if (!res.fallback_manual_input && profileId) {
      await loadConfig(true)
    }
    return res
  }

  async function testConnection(
    profileId?: string | null,
    draft?: ProfileProbeInput | null,
  ): Promise<ConnectionTestResult> {
    return invoke<ConnectionTestResult>('ai_test_connection', {
      profileId: profileId ?? null,
      draft: draft ?? null,
    })
  }

  async function previewRedactedContext(): Promise<unknown> {
    return invoke<unknown>('ai_preview_redacted_context')
  }

  async function sendPrompt(prompt: string, profileId?: string | null): Promise<void> {
    const text = prompt.trim()
    if (!text || sending.value) return

    lastError.value = ''
    entries.value.push({
      id: `u-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
      role: 'user',
      text,
      createdAt: Date.now(),
    })

    sending.value = true
    try {
      const outcome = await invoke<PlanningOutcome>('ai_send_prompt', {
        prompt: text,
        profileId: profileId ?? activeProfileId.value,
        degradedReadOnly: null,
      })

      entries.value.push({
        id: `a-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
        role: 'assistant',
        text: outcome.assistant_text || (outcome.plan ? '已生成待确认行动计划，请核对后执行。' : '排查完成。'),
        createdAt: Date.now(),
        l0CallsUsed: outcome.l0_calls_used,
        degradedReadOnly: outcome.degraded_read_only,
        plan: outcome.plan ?? null,
        planStatus: outcome.plan ? 'pending' : undefined,
      })
    } catch (e) {
      const msg = errMessage(e)
      lastError.value = msg
      entries.value.push({
        id: `e-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
        role: 'assistant',
        text: '',
        createdAt: Date.now(),
        error: msg,
      })
    } finally {
      sending.value = false
    }
  }

  /** 事件驱动：由哨兵异常提醒自动或手动唤醒 LLM 诊断并签发行动单 */
  async function diagnoseAlert(alert: SentinelAlert, proactive = false): Promise<void> {
    if (!hasConfiguredProfile.value || sending.value) return
    if (proactive) {
      if (diagnosedAlertIds.has(alert.id)) return
      diagnosedAlertIds.add(alert.id)
    }

    lastError.value = ''
    entries.value.push({
      id: `u-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
      role: 'user',
      text: proactive ? `【管家自动诊断】${alert.title}` : `帮我诊断：${alert.title}`,
      createdAt: Date.now(),
    })

    sending.value = true
    try {
      const outcome = await invoke<PlanningOutcome>('ai_diagnose_alert', {
        alert,
        proactive,
      })
      entries.value.push({
        id: `a-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
        role: 'assistant',
        text: outcome.assistant_text || (outcome.plan ? '已生成待确认行动计划，请核对后执行。' : '诊断完成。'),
        createdAt: Date.now(),
        l0CallsUsed: outcome.l0_calls_used,
        degradedReadOnly: outcome.degraded_read_only,
        plan: outcome.plan ?? null,
        planStatus: outcome.plan ? 'pending' : undefined,
      })
    } catch (e) {
      const msg = errMessage(e)
      lastError.value = msg
      entries.value.push({
        id: `e-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
        role: 'assistant',
        text: '',
        createdAt: Date.now(),
        error: msg,
      })
    } finally {
      sending.value = false
    }
  }

  async function cancelPrompt(): Promise<void> {
    try {
      await invoke('ai_cancel')
    } catch {
      // 忽略取消时的竞态错误
    } finally {
      sending.value = false
    }
  }

  async function approvePlan(
    entryId: string,
    planId: string,
    selectedStepIds: string[],
  ): Promise<PlanExecutionReport | null> {
    const entry = entries.value.find((item) => item.id === entryId)
    if (!entry) return null
    entry.planStatus = 'executing'
    entry.error = null
    try {
      const report = await invoke<PlanExecutionReport>('ai_approve_plan', {
        planId,
        selectedStepIds,
      })
      entry.executionReport = report
      entry.planStatus = 'executed'
      return report
    } catch (e) {
      entry.planStatus = 'pending'
      entry.error = errMessage(e)
      return null
    }
  }

  async function rejectPlan(entryId: string, planId: string): Promise<void> {
    const entry = entries.value.find((item) => item.id === entryId)
    if (!entry) return
    try {
      await invoke('ai_reject_plan', { planId })
      entry.planStatus = 'rejected'
    } catch (e) {
      entry.error = errMessage(e)
    }
  }

  async function revertPlan(entryId: string, planId: string): Promise<PlanRevertReport | null> {
    const entry = entries.value.find((item) => item.id === entryId)
    if (!entry) return null
    entry.error = null
    try {
      const report = await invoke<PlanRevertReport>('ai_revert_plan', { planId })
      entry.revertReport = report
      entry.planStatus = 'reverted'
      return report
    } catch (e) {
      entry.error = errMessage(e)
      return null
    }
  }

  function clearConversation() {
    entries.value = []
    lastError.value = ''
  }

  function toggleDrawer() {
    drawerOpen.value = !drawerOpen.value
  }

  function closeDrawer() {
    drawerOpen.value = false
  }

  return {
    presets,
    config,
    configLoaded,
    aiEnabled,
    profiles,
    activeProfileId,
    activeProfile,
    hasConfiguredProfile,
    drawerOpen,
    sending,
    entries,
    lastError,
    loadConfig,
    setEnabled,
    saveProfile,
    deleteProfile,
    setActiveProfile,
    fetchModels,
    testConnection,
    previewRedactedContext,
    sendPrompt,
    diagnoseAlert,
    cancelPrompt,
    approvePlan,
    rejectPlan,
    revertPlan,
    clearConversation,
    toggleDrawer,
    closeDrawer,
  }
}
