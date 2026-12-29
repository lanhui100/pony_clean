<script setup lang="ts">
import { computed, ref, onMounted, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { emitTo, listen, type UnlistenFn } from '@tauri-apps/api/event'
import { getVersion } from '@tauri-apps/api/app'
import { relaunch } from '@tauri-apps/plugin-process'
import {
  Check,
  ChevronDown,
  ChevronRight,
  Download,
  Eye,
  FolderOpen,
  Loader2,
  Orbit,
  Pencil,
  PlugZap,
  Plus,
  RefreshCw,
  Save,
  Trash2,
  X,
} from 'lucide-vue-next'
import { Button } from '../components/ui/button'
import { Progress } from '../components/ui/progress'
import { Toast } from '../components/ui/toast'
import OptionPicker from '../components/OptionPicker.vue'
import { humanizeError } from '../lib/humanizeError'
import { useMonitor } from '../composables/useMonitor'
import { useAi } from '../composables/useAi'
import {
  autoUpdateEnabled,
  checkingUpdate,
  downloadingUpdate,
  downloadProgress,
  updateAvailable,
  updateVersion,
  lastCheckError,
  markUpdateSeen,
  checkForUpdate,
  installUpdate,
} from '../composables/useUpdater'

import type {
  AgentAutonomyMode,
  AiProfileView,
  AppConfig,
  ConnectionTestResult,
  CustomTarget,
  PowerPlanKind,
  ProtocolKind,
  ProviderKind,
} from '../types/ipc'
import type { DockEdge } from '../lib/windowMorphConfig'

const CATEGORY_OPTIONS = [
  { value: 'temp', label: '临时文件' },
  { value: 'browser_cache', label: '浏览器缓存' },
  { value: 'system_cache', label: '系统缓存' },
  { value: 'cache', label: '缓存（旧版）' },
  { value: 'logs', label: '日志' },
  { value: 'app_cache', label: '应用缓存' },
  { value: 'dev_cache', label: '开发缓存' },
]

const LEVEL_OPTIONS = [
  { value: 'safe', label: '安全（默认勾选）' },
  { value: 'confirm', label: '需确认（不勾选）' },
]

const PROTOCOL_OPTIONS: { value: ProtocolKind; label: string }[] = [
  { value: 'openai_responses', label: 'OpenAI Responses' },
  { value: 'openai_chat', label: 'OpenAI Chat' },
  { value: 'anthropic_messages', label: 'Anthropic Messages' },
]

const MIN_MB_OPTIONS = [
  { value: 100, label: '≥ 100 MB' },
  { value: 500, label: '≥ 500 MB' },
  { value: 1000, label: '≥ 1 GB' },
]
const DEPTH_OPTIONS = [1, 2, 3, 4, 5].map((v) => ({ value: v, label: `${v} 层` }))
const minBytesMb = ref(100)
const dirDepth = ref(3)

const { setAlertThresholds } = useMonitor()

/* ═══════════ AI 模型配置 ═══════════ */
const {
  presets: aiPresets,
  profiles: aiProfiles,
  activeProfileId,
  activeProfile,
  loadConfig: loadAiConfig,
  saveProfile: saveAiProfile,
  deleteProfile: deleteAiProfile,
  setActiveProfile: setAiActiveProfile,
  fetchModels: fetchAiModels,
  testConnection: testAiConnection,
  previewRedactedContext,
} = useAi()

const aiAdvancedOpen = ref(false)
const aiEditingId = ref<string | null>(null)
const aiFormName = ref('')
const aiFormProvider = ref<ProviderKind>('openai')
const aiFormProtocol = ref<ProtocolKind>('openai_responses')
const aiFormBaseUrl = ref('https://api.openai.com/v1')
const aiFormModel = ref('')
const aiFormApiKey = ref('')
const aiFormMaskedKey = ref<string | null>(null)
const aiFormClearKey = ref(false)
const aiFormModels = ref<string[]>([])

const aiSavingProfile = ref(false)
const aiFetchingModels = ref(false)
const aiTestingConn = ref(false)
const aiStatusMsg = ref('')
const aiModelsHint = ref('')
const aiTestResult = ref<ConnectionTestResult | null>(null)

const redactedModalOpen = ref(false)
const redactedLoading = ref(false)
const redactedJson = ref('')

const providerPickerOptions = computed(() =>
  aiPresets.value.map((p) => ({ value: p.kind, label: p.display_name })),
)

const currentPreset = computed(() =>
  aiPresets.value.find((p) => p.kind === aiFormProvider.value) ?? null,
)

const availableProtocolOptions = computed(() => {
  const allowed = currentPreset.value?.supported_protocols
  if (!allowed || allowed.length === 0) return PROTOCOL_OPTIONS
  return PROTOCOL_OPTIONS.filter((o) => allowed.includes(o.value))
})

function loadProfileIntoForm(profile: AiProfileView) {
  aiEditingId.value = profile.id
  aiFormName.value = profile.name
  aiFormProvider.value = profile.provider_kind
  aiFormProtocol.value = profile.protocol
  aiFormBaseUrl.value = profile.base_url
  aiFormModel.value = profile.model
  aiFormApiKey.value = ''
  aiFormMaskedKey.value = profile.api_key_masked ?? null
  aiFormClearKey.value = false
  aiFormModels.value = [...(profile.cached_models ?? [])]
  aiModelsHint.value = ''
  aiTestResult.value = null
  aiStatusMsg.value = ''
}

function resetNewAiProfileForm() {
  const defaultPreset = aiPresets.value[0]
  aiEditingId.value = null
  aiFormName.value = defaultPreset ? `${defaultPreset.display_name} 配置` : '新模型配置'
  aiFormProvider.value = defaultPreset?.kind ?? 'openai'
  aiFormProtocol.value = defaultPreset?.default_protocol ?? 'openai_responses'
  aiFormBaseUrl.value = defaultPreset?.default_base_url ?? 'https://api.openai.com/v1'
  aiFormModel.value = ''
  aiFormApiKey.value = ''
  aiFormMaskedKey.value = null
  aiFormClearKey.value = false
  aiFormModels.value = []
  aiModelsHint.value = ''
  aiTestResult.value = null
  aiStatusMsg.value = ''
}

function syncAiFormFromActive() {
  const target = activeProfile.value ?? aiProfiles.value[0] ?? null
  if (target) {
    loadProfileIntoForm(target)
  } else {
    resetNewAiProfileForm()
  }
}

function handleProviderPresetChange(nextVal: string | number) {
  const kind = String(nextVal) as ProviderKind
  aiFormProvider.value = kind
  const preset = aiPresets.value.find((p) => p.kind === kind)
  if (!preset) return
  aiFormProtocol.value = preset.default_protocol
  aiFormBaseUrl.value = preset.default_base_url
  if (!aiEditingId.value) {
    aiFormName.value = `${preset.display_name} 配置`
  }
}

function handleApiKeyInput() {
  if (aiFormApiKey.value.trim()) {
    aiFormClearKey.value = false
  }
}

function handleClearSavedKey() {
  aiFormClearKey.value = true
  aiFormApiKey.value = ''
}

function handleModelSelectChange(e: Event) {
  const target = e.target as HTMLSelectElement | null
  if (target) {
    aiFormModel.value = target.value
  }
}

async function handleSelectActiveProfile(id: string) {
  try {
    await setAiActiveProfile(id)
    const found = aiProfiles.value.find((p) => p.id === id)
    if (found) loadProfileIntoForm(found)
  } catch (e) {
    aiStatusMsg.value = `✗ ${e}`
  }
}

async function handleDeleteAiProfile(id: string) {
  try {
    await deleteAiProfile(id)
    if (aiEditingId.value === id) {
      syncAiFormFromActive()
    }
  } catch (e) {
    aiStatusMsg.value = `✗ ${e}`
  }
}

async function handleFetchModels() {
  if (aiFetchingModels.value) return
  aiFetchingModels.value = true
  aiModelsHint.value = ''
  try {
    const res = await fetchAiModels(aiEditingId.value, {
      id: aiEditingId.value,
      name: aiFormName.value,
      provider_kind: aiFormProvider.value,
      protocol: aiFormProtocol.value,
      base_url: aiFormBaseUrl.value,
      model: aiFormModel.value,
      api_key: aiFormApiKey.value.trim() || null,
    })
    aiFormModels.value = res.models
    if (res.warning) {
      aiModelsHint.value = res.warning
    } else if (res.models.length > 0) {
      aiModelsHint.value = `已获取 ${res.models.length} 个可用模型`
      if (!aiFormModel.value.trim()) {
        aiFormModel.value = res.models[0]
      }
    }
  } catch (e) {
    aiModelsHint.value = `获取失败，可直接手动输入模型名：${e}`
  } finally {
    aiFetchingModels.value = false
  }
}

async function handleTestConnection() {
  if (aiTestingConn.value) return
  aiTestingConn.value = true
  aiTestResult.value = null
  try {
    aiTestResult.value = await testAiConnection(aiEditingId.value, {
      id: aiEditingId.value,
      name: aiFormName.value,
      provider_kind: aiFormProvider.value,
      protocol: aiFormProtocol.value,
      base_url: aiFormBaseUrl.value,
      model: aiFormModel.value,
      api_key: aiFormApiKey.value.trim() || null,
    })
  } catch (e) {
    aiTestResult.value = {
      ok: false,
      latency_ms: 0,
      supports_tool_calling: false,
      degraded_read_only: true,
      message: String(e),
    }
  } finally {
    aiTestingConn.value = false
  }
}

async function handleSaveAiProfile() {
  if (aiSavingProfile.value) return
  if (!aiFormBaseUrl.value.trim()) {
    aiStatusMsg.value = '✗ 请在高级选项中填写服务地址'
    return
  }
  if (!aiFormModel.value.trim()) {
    aiStatusMsg.value = '✗ 请选择或输入模型名称'
    return
  }
  aiSavingProfile.value = true
  aiStatusMsg.value = ''
  try {
    const id = aiEditingId.value ?? `profile_${Date.now().toString(36)}`
    const shouldActivate = !activeProfileId.value || aiEditingId.value === null || aiEditingId.value === activeProfileId.value
    await saveAiProfile(
      {
        id,
        name: aiFormName.value.trim() || `${currentPreset.value?.display_name ?? 'AI'} 配置`,
        provider_kind: aiFormProvider.value,
        protocol: aiFormProtocol.value,
        base_url: aiFormBaseUrl.value.trim(),
        model: aiFormModel.value.trim(),
        api_key: aiFormApiKey.value.trim() ? aiFormApiKey.value.trim() : null,
        clear_api_key: aiFormClearKey.value,
        cached_models: aiFormModels.value,
      },
      shouldActivate,
    )
    const saved = aiProfiles.value.find((p) => p.id === id)
    if (saved) {
      loadProfileIntoForm(saved)
    }
    aiStatusMsg.value = '✓ 已加密保存'
  } catch (e) {
    aiStatusMsg.value = `✗ ${e}`
  } finally {
    aiSavingProfile.value = false
  }
}

async function handleOpenRedactedPreview() {
  redactedModalOpen.value = true
  redactedLoading.value = true
  redactedJson.value = ''
  try {
    const data = await previewRedactedContext()
    redactedJson.value = JSON.stringify(data, null, 2)
  } catch (e) {
    redactedJson.value = `预览生成失败：${e}`
  } finally {
    redactedLoading.value = false
  }
}

/* ═══════════ 胶囊贴边位置 ═══════════ */
const DOCK_EDGE_OPTIONS: { value: DockEdge; label: string }[] = [
  { value: 'top', label: '顶边' },
  { value: 'left', label: '左边' },
  { value: 'right', label: '右边' },
]
const DOCK_STORAGE_KEY = 'ponyclean.dock'
const dockEdge = ref<DockEdge>('top')
let unlistenDockEdge: UnlistenFn | null = null

function readSavedDockEdge(): DockEdge {
  try {
    const raw = localStorage.getItem(DOCK_STORAGE_KEY)
    if (!raw) return 'top'
    const obj = JSON.parse(raw)
    if (obj?.edge === 'top' || obj?.edge === 'left' || obj?.edge === 'right') {
      return obj.edge
    }
  } catch {
    // 忽略解析异常
  }
  return 'top'
}

async function handleSelectDockEdge(edge: DockEdge) {
  dockEdge.value = edge
  await emitTo('capsule', 'set-capsule-dock-edge', { edge }).catch(() => {})
}

/* ═══════════ 基础应用配置 ═══════════ */
const cpuPct = ref(80)
const memPct = ref(85)
const autostart = ref(false)
const loading = ref(true)
const saving = ref(false)
const savedMsg = ref('')
const saveError = ref('')
let savedTimer: ReturnType<typeof setTimeout> | null = null

// 软件更新与日志目录
const appVersion = ref('')
const updateMsg = ref('')
const updateError = ref('')
const openingLogsDir = ref(false)
let updateTimer: ReturnType<typeof setTimeout> | null = null

function flashUpdateMsg(msg: string) {
  updateMsg.value = msg
  if (updateTimer) clearTimeout(updateTimer)
  updateTimer = setTimeout(() => { updateMsg.value = '' }, 6000)
}

async function handleOpenLogsDir() {
  if (openingLogsDir.value) return
  openingLogsDir.value = true
  try {
    await invoke('open_logs_dir')
  } catch (e) {
    flashUpdateMsg(`✗ 打开日志目录失败：${humanizeError(e)}`)
  } finally {
    openingLogsDir.value = false
  }
}

async function handleCheckUpdate() {
  if (checkingUpdate.value || downloadingUpdate.value) return
  flashUpdateMsg('')
  const version = await checkForUpdate()
  if (version) {
    flashUpdateMsg(`发现新版本 ${version}，可点击安装`)
  } else if (lastCheckError.value) {
    flashUpdateMsg(`✗ 检查失败：${humanizeError(lastCheckError.value)}`)
  } else if (updateAvailable.value && updateVersion.value) {
    flashUpdateMsg(`未能确认更新，稍后可重试安装 v${updateVersion.value}`)
  } else {
    flashUpdateMsg('✓ 已是最新版本')
  }
}

async function handleInstallUpdate() {
  if (downloadingUpdate.value) return
  flashUpdateMsg('')
  try {
    const found = await installUpdate()
    if (!found) {
      flashUpdateMsg('✓ 已是最新版本')
      return
    }
    await relaunch()
  } catch (e) {
    updateMsg.value = ''
    updateError.value = e instanceof Error ? e.message : String(e)
  }
}

// 自动内存守护配置
const GUARD_COOLDOWN_OPTIONS = [
  { value: 60, label: '1 分钟' },
  { value: 180, label: '3 分钟' },
  { value: 300, label: '5 分钟' },
  { value: 600, label: '10 分钟' },
]
const memoryGuardEnabled = ref(true)
const memoryGuardThreshold = ref(85)
const memoryGuardCooldown = ref(180)
const memoryGuardExcludeFg = ref(true)
const memoryGuardWhitelistText = ref('')

// 自动后台节能（Auto EcoQoS）配置
const AUTO_ECO_DELAY_OPTIONS = [
  { value: 15, label: '15 秒' },
  { value: 30, label: '30 秒' },
  { value: 60, label: '1 分钟' },
  { value: 180, label: '3 分钟' },
]
const AUTO_ECO_PRESET_APPS = ['WeChat.exe', 'chrome.exe', 'msedge.exe', 'Code.exe', 'Discord.exe']
const autoEcoEnabled = ref(true)
const autoEcoDelaySecs = ref(30)
const autoEcoAppsText = ref('')

// 插电 / 电池自动切换电源计划配置
const AUTO_POWER_PLAN_OPTIONS: { value: PowerPlanKind; label: string }[] = [
  { value: 'power_saver', label: '节能' },
  { value: 'balanced', label: '平衡' },
  { value: 'high_performance', label: '高性能' },
]
const autoPowerEnabled = ref(false)
const autoPowerBatteryPlan = ref<PowerPlanKind>('power_saver')
const autoPowerAcPlan = ref<PowerPlanKind>('balanced')

// 电脑管家三档模式（面向普通用户的一句话选择；细节参数默认折叠）
const AGENT_MODE_OPTIONS: { value: AgentAutonomyMode; label: string; desc: string }[] = [
  {
    value: 'auto_safe',
    label: '省心自动托管',
    desc: '后台高耗电与内存压力自动安全处理，删除或关闭软件仍需你确认',
  },
  {
    value: 'notify_only',
    label: '仅提醒我',
    desc: '发现卡顿、发胖软件或低电耗电时只给建议，由你决定是否处理',
  },
  {
    value: 'silent',
    label: '静默勿扰',
    desc: '不主动弹窗、不自动干预，仅保留实时监控与手动操作',
  },
]
const agentMode = ref<AgentAutonomyMode>('auto_safe')
const agentFullscreenDnd = ref(true)
const agentIgnoredAppsText = ref('')
const advancedAutoOpen = ref(false)

function toggleAutoEcoPresetApp(app: string) {
  const list = autoEcoAppsText.value
    .split(/[,，\n]/)
    .map((s) => s.trim())
    .filter(Boolean)
  const lower = app.toLowerCase()
  const idx = list.findIndex((item) => item.toLowerCase() === lower)
  if (idx >= 0) {
    list.splice(idx, 1)
  } else {
    list.push(app)
  }
  autoEcoAppsText.value = list.join(', ')
}

function isAutoEcoPresetSelected(app: string): boolean {
  const lower = app.toLowerCase()
  return autoEcoAppsText.value
    .split(/[,，\n]/)
    .some((s) => s.trim().toLowerCase() === lower)
}

// 自定义清理规则
const customTargets = ref<CustomTarget[]>([])
const customSectionOpen = ref(false)
const showAddForm = ref(false)
const newPath = ref('')
const newCategory = ref('temp')
const newLevel = ref<'safe' | 'confirm'>('safe')
const newDesc = ref('')
const ruleMsg = ref('')
let ruleTimer: ReturnType<typeof setTimeout> | null = null

onMounted(async () => {
  markUpdateSeen()
  dockEdge.value = readSavedDockEdge()
  unlistenDockEdge = await listen<{ edge?: DockEdge }>('capsule-dock-edge-changed', (e) => {
    if (e.payload?.edge === 'top' || e.payload?.edge === 'left' || e.payload?.edge === 'right') {
      dockEdge.value = e.payload.edge
    }
  }).catch(() => null)
  const aiInit = loadAiConfig().then(() => {
    syncAiFormFromActive()
  })
  try {
    appVersion.value = await getVersion()
  } catch {
    // 版本获取失败不阻塞设置页
  }
  try {
    const cfg = await invoke<AppConfig>('get_config')
    cpuPct.value = cfg.alert_cpu_pct || 80
    memPct.value = cfg.alert_mem_pct || 85
    autostart.value = cfg.autostart ?? false
    autoUpdateEnabled.value = cfg.auto_update ?? true
    customTargets.value = cfg.custom_targets ?? []
    minBytesMb.value = cfg.disk_scan?.min_bytes_mb ?? 100
    dirDepth.value = cfg.disk_scan?.dir_depth ?? 3
    if (cfg.memory_guard) {
      memoryGuardEnabled.value = cfg.memory_guard.enabled ?? true
      memoryGuardThreshold.value = cfg.memory_guard.threshold_pct ?? 85
      memoryGuardCooldown.value = cfg.memory_guard.cooldown_secs ?? 180
      memoryGuardExcludeFg.value = cfg.memory_guard.exclude_foreground ?? true
      memoryGuardWhitelistText.value = (cfg.memory_guard.whitelist ?? []).join(', ')
    }
    if (cfg.auto_eco) {
      autoEcoEnabled.value = cfg.auto_eco.enabled ?? true
      autoEcoDelaySecs.value = cfg.auto_eco.background_delay_secs ?? 30
      autoEcoAppsText.value = (cfg.auto_eco.apps ?? []).join(', ')
    }
    if (cfg.auto_power) {
      autoPowerEnabled.value = cfg.auto_power.enabled ?? false
      autoPowerBatteryPlan.value = cfg.auto_power.on_battery_plan ?? 'power_saver'
      autoPowerAcPlan.value = cfg.auto_power.on_ac_plan ?? 'balanced'
    }
    if (cfg.agent_policy) {
      agentMode.value = cfg.agent_policy.mode ?? 'auto_safe'
      agentFullscreenDnd.value = cfg.agent_policy.fullscreen_dnd ?? true
      agentIgnoredAppsText.value = (cfg.agent_policy.ignored_apps ?? []).join(', ')
    }
  } catch {
    // 使用默认值
  }
  await aiInit
  loading.value = false
})

onUnmounted(() => {
  unlistenDockEdge?.()
  if (savedTimer) clearTimeout(savedTimer)
  if (ruleTimer) clearTimeout(ruleTimer)
  if (updateTimer) clearTimeout(updateTimer)
})

function flashRuleMsg(msg: string) {
  ruleMsg.value = msg
  if (ruleTimer) clearTimeout(ruleTimer)
  ruleTimer = setTimeout(() => { ruleMsg.value = '' }, 2500)
}

function addRule() {
  const path = newPath.value.trim()
  if (!path) {
    flashRuleMsg('请输入目录路径')
    return
  }
  customTargets.value.push({
    id: `custom_${Date.now().toString(36)}`,
    path,
    level: newLevel.value,
    category: newCategory.value,
    description: newDesc.value.trim() || path,
    enabled: true,
  })
  newPath.value = ''
  newDesc.value = ''
  showAddForm.value = false
}

function removeRule(index: number) {
  customTargets.value.splice(index, 1)
}

function toggleRule(index: number) {
  customTargets.value[index].enabled = !customTargets.value[index].enabled
}

async function handleSave() {
  if (saving.value) return
  saving.value = true
  savedMsg.value = ''
  try {
    const cfg = await invoke<AppConfig>('get_config')
    cfg.alert_cpu_pct = cpuPct.value
    cfg.alert_mem_pct = memPct.value
    cfg.autostart = autostart.value
    cfg.auto_update = autoUpdateEnabled.value
    cfg.custom_targets = customTargets.value
    cfg.disk_scan = { min_bytes_mb: minBytesMb.value, dir_depth: dirDepth.value }
    cfg.memory_guard = {
      enabled: memoryGuardEnabled.value,
      threshold_pct: memoryGuardThreshold.value,
      cooldown_secs: memoryGuardCooldown.value,
      exclude_foreground: memoryGuardExcludeFg.value,
      min_process_mb: cfg.memory_guard?.min_process_mb ?? 50,
      whitelist: memoryGuardWhitelistText.value
        .split(/[,，\n]/)
        .map((s) => s.trim())
        .filter(Boolean),
    }
    cfg.auto_eco = {
      enabled: autoEcoEnabled.value,
      background_delay_secs: autoEcoDelaySecs.value,
      apps: autoEcoAppsText.value
        .split(/[,，\n]/)
        .map((s) => s.trim())
        .filter(Boolean),
    }
    cfg.auto_power = {
      enabled: autoPowerEnabled.value,
      on_battery_plan: autoPowerBatteryPlan.value,
      on_ac_plan: autoPowerAcPlan.value,
    }
    cfg.agent_policy = {
      mode: agentMode.value,
      fullscreen_dnd: agentFullscreenDnd.value,
      daily_llm_limit: cfg.agent_policy?.daily_llm_limit ?? 10,
      ignored_apps: agentIgnoredAppsText.value
        .split(/[,，\n]/)
        .map((s) => s.trim())
        .filter(Boolean),
    }
    await invoke('set_config', { config: cfg })
    setAlertThresholds(cpuPct.value, memPct.value)

    savedMsg.value = '✓ 设置已保存'
    if (savedTimer) clearTimeout(savedTimer)
    savedTimer = setTimeout(() => { savedMsg.value = '' }, 2500)
  } catch (e) {
    savedMsg.value = ''
    saveError.value = String(e)
  }
  saving.value = false
}

function categoryLabel(value: string) {
  return CATEGORY_OPTIONS.find(o => o.value === value)?.label ?? value
}
</script>

<template>
  <div class="scrollbar-none flex h-full flex-col gap-3 overflow-y-auto px-1 py-1.5">
    <div v-if="loading" class="flex flex-1 items-center justify-center">
      <Loader2 class="h-4 w-4 animate-spin text-muted-foreground" />
    </div>

    <template v-else>
      <!-- ═══ 卡片 1：基础设置 ═══ -->
      <section
        class="space-y-4 rounded-2xl bg-white/[0.045] p-3.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
      >
        <div class="flex items-center justify-between">
          <h3 class="text-xs font-semibold text-foreground/95">基础设置</h3>
          <span
            v-if="savedMsg"
            class="text-[11px]"
            :class="savedMsg.startsWith('✓') ? 'text-success' : 'text-destructive'"
          >
            {{ savedMsg }}
          </span>
        </div>

        <!-- 开机自启 -->
        <div class="flex items-center justify-between gap-3">
          <div>
            <p class="text-xs text-foreground/90">开机自动启动</p>
            <p class="mt-0.5 text-[10px] text-muted-foreground/75">进入桌面后自动在后台待命</p>
          </div>
          <button
            type="button"
            class="relative h-4.5 w-8 shrink-0 rounded-full transition-colors"
            :class="autostart ? 'bg-success/85' : 'bg-white/15'"
            role="switch"
            :aria-checked="autostart"
            @click="autostart = !autostart"
          >
            <span
              class="absolute top-0.5 h-3.5 w-3.5 rounded-full bg-white shadow transition-all"
              :class="autostart ? 'left-[16px]' : 'left-0.5'"
            />
          </button>
        </div>

        <!-- 悬浮胶囊贴边位置 -->
        <div class="flex items-center justify-between gap-3">
          <div>
            <p class="text-xs text-foreground/90">悬浮胶囊贴边位置</p>
            <p class="mt-0.5 text-[10px] text-muted-foreground/75">也可直接拖动胶囊到顶边、左边或右边自动吸附</p>
          </div>
          <div class="inline-flex shrink-0 rounded-xl bg-white/[0.06] p-0.5">
            <button
              v-for="opt in DOCK_EDGE_OPTIONS"
              :key="opt.value"
              type="button"
              class="rounded-lg px-2.5 py-1 text-[11px] font-medium transition-colors"
              :class="
                dockEdge === opt.value
                  ? 'bg-primary text-primary-foreground shadow-sm'
                  : 'text-muted-foreground/80 hover:text-foreground'
              "
              @click="handleSelectDockEdge(opt.value)"
            >
              {{ opt.label }}
            </button>
          </div>
        </div>

        <!-- 提醒阈值 -->
        <div class="space-y-3 rounded-xl bg-white/[0.03] p-2.5">
          <div>
            <div class="flex items-baseline justify-between">
              <span class="text-[11px] text-foreground/90">处理器高占用提醒</span>
              <span class="text-[11px] font-medium tabular-nums text-primary">{{ cpuPct }}%</span>
            </div>
            <input
              v-model.number="cpuPct"
              type="range"
              min="50"
              max="100"
              step="5"
              class="slider-capsule mt-2 w-full"
            />
          </div>

          <div>
            <div class="flex items-baseline justify-between">
              <span class="text-[11px] text-foreground/90">内存偏紧提醒</span>
              <span class="text-[11px] font-medium tabular-nums text-primary">{{ memPct }}%</span>
            </div>
            <input
              v-model.number="memPct"
              type="range"
              min="50"
              max="100"
              step="5"
              class="slider-capsule mt-2 w-full"
            />
          </div>
        </div>

        <!-- 电脑管家模式（普通用户一句话选择，无需理解底层参数） -->
        <div class="space-y-3 rounded-xl bg-white/[0.04] p-3">
          <div>
            <p class="text-xs font-semibold text-foreground/95">电脑管家模式</p>
            <p class="mt-0.5 text-[10px] text-muted-foreground/75">
              选择管家的主动程度：默认推荐「省心自动托管」，安全可逆操作自动处理
            </p>
          </div>
          <div class="space-y-1.5">
            <button
              v-for="opt in AGENT_MODE_OPTIONS"
              :key="opt.value"
              type="button"
              class="flex w-full items-start justify-between gap-2 rounded-xl border px-2.5 py-2 text-left transition-colors"
              :class="agentMode === opt.value
                ? 'border-primary/50 bg-primary/15'
                : 'border-white/[0.06] bg-white/[0.02] hover:bg-white/[0.05]'"
              @click="agentMode = opt.value"
            >
              <div class="min-w-0">
                <p class="text-[11px] font-semibold text-foreground/95">{{ opt.label }}</p>
                <p class="mt-0.5 text-[10px] leading-snug text-muted-foreground/80">{{ opt.desc }}</p>
              </div>
              <span
                class="mt-0.5 h-3.5 w-3.5 shrink-0 rounded-full border-2 transition-colors"
                :class="agentMode === opt.value ? 'border-primary bg-primary' : 'border-white/25'"
              />
            </button>
          </div>

          <div class="flex items-center justify-between gap-3 border-t border-white/[0.06] pt-2.5">
            <div>
              <p class="text-[11px] text-foreground/90">全屏免打扰（游戏 / 演示 / 会议）</p>
              <p class="mt-0.5 text-[10px] text-muted-foreground/70">检测到全屏应用时自动暂停提醒弹窗</p>
            </div>
            <button
              type="button"
              class="relative h-4.5 w-8 shrink-0 rounded-full transition-colors"
              :class="agentFullscreenDnd ? 'bg-success/85' : 'bg-white/15'"
              role="switch"
              :aria-checked="agentFullscreenDnd"
              @click="agentFullscreenDnd = !agentFullscreenDnd"
            >
              <span
                class="absolute top-0.5 h-3.5 w-3.5 rounded-full bg-white shadow transition-all"
                :class="agentFullscreenDnd ? 'left-[16px]' : 'left-0.5'"
              />
            </button>
          </div>
        </div>

        <!-- 高级自动化参数折叠入口（默认折叠，不打扰普通用户） -->
        <button
          type="button"
          class="flex w-full items-center justify-between rounded-xl bg-white/[0.03] px-2.5 py-2 text-left text-[11px] font-medium text-muted-foreground/90 transition-colors hover:bg-white/[0.06] hover:text-foreground"
          @click="advancedAutoOpen = !advancedAutoOpen"
        >
          <span>高级自动化参数（内存守护 / 后台省电 / 电源切换）</span>
          <ChevronDown v-if="advancedAutoOpen" class="h-3.5 w-3.5" />
          <ChevronRight v-else class="h-3.5 w-3.5" />
        </button>

        <div v-if="advancedAutoOpen" class="space-y-3">
        <!-- 自动内存守护（防 90%+ 高压卡顿） -->
        <div class="space-y-3 rounded-xl bg-white/[0.03] p-2.5">
          <div class="flex items-center justify-between gap-3">
            <div>
              <p class="text-xs font-medium text-foreground/90">自动内存守护</p>
              <p class="mt-0.5 text-[10px] text-muted-foreground/75">
                内存持续偏高时自动安全释放后台闲置工作集，防止 90%+ 卡顿
              </p>
            </div>
            <button
              type="button"
              class="relative h-4.5 w-8 shrink-0 rounded-full transition-colors"
              :class="memoryGuardEnabled ? 'bg-success/85' : 'bg-white/15'"
              role="switch"
              :aria-checked="memoryGuardEnabled"
              @click="memoryGuardEnabled = !memoryGuardEnabled"
            >
              <span
                class="absolute top-0.5 h-3.5 w-3.5 rounded-full bg-white shadow transition-all"
                :class="memoryGuardEnabled ? 'left-[16px]' : 'left-0.5'"
              />
            </button>
          </div>

          <template v-if="memoryGuardEnabled">
            <div>
              <div class="flex items-baseline justify-between">
                <span class="text-[11px] text-foreground/90">自动释放触发阈值</span>
                <span class="text-[11px] font-medium tabular-nums text-primary">{{ memoryGuardThreshold }}%</span>
              </div>
              <input
                v-model.number="memoryGuardThreshold"
                type="range"
                min="70"
                max="95"
                step="5"
                class="slider-capsule mt-2 w-full"
              />
            </div>

            <div class="flex items-center justify-between gap-3">
              <div>
                <p class="text-[11px] text-foreground/90">保护前台活动窗口</p>
                <p class="mt-0.5 text-[10px] text-muted-foreground/70">跳过当前正在使用的软件，避免画面或输入抖动</p>
              </div>
              <button
                type="button"
                class="relative h-4.5 w-8 shrink-0 rounded-full transition-colors"
                :class="memoryGuardExcludeFg ? 'bg-success/85' : 'bg-white/15'"
                role="switch"
                :aria-checked="memoryGuardExcludeFg"
                @click="memoryGuardExcludeFg = !memoryGuardExcludeFg"
              >
                <span
                  class="absolute top-0.5 h-3.5 w-3.5 rounded-full bg-white shadow transition-all"
                  :class="memoryGuardExcludeFg ? 'left-[16px]' : 'left-0.5'"
                />
              </button>
            </div>

            <div class="space-y-1">
              <p class="text-[11px] text-foreground/90">最小冷却间隔</p>
              <div class="rounded-xl bg-white/[0.05] p-0.5">
                <OptionPicker
                  :model-value="memoryGuardCooldown"
                  :options="GUARD_COOLDOWN_OPTIONS"
                  @update:model-value="(val) => (memoryGuardCooldown = Number(val))"
                />
              </div>
            </div>

            <div class="space-y-1">
              <p class="text-[11px] text-foreground/90">跳过整理的程序白名单（逗号分隔）</p>
              <input
                v-model="memoryGuardWhitelistText"
                type="text"
                placeholder="例如：obs64.exe, photoshop.exe"
                class="w-full rounded-lg bg-white/[0.06] px-2.5 py-1.5 text-[11px] text-foreground placeholder:text-muted-foreground/50 focus:outline-none focus:ring-1 focus:ring-primary/60"
              />
            </div>
          </template>
        </div>

        <!-- 自动后台节能（Auto EcoQoS） -->
        <div class="space-y-3 rounded-xl bg-white/[0.03] p-2.5">
          <div class="flex items-center justify-between gap-3">
            <div>
              <p class="text-xs font-medium text-foreground/90">自动后台节能（Auto EcoQoS）</p>
              <p class="mt-0.5 text-[10px] text-muted-foreground/75">
                指定应用切到后台后自动降为能效模式省电降温，切回前台秒恢复
              </p>
            </div>
            <button
              type="button"
              class="relative h-4.5 w-8 shrink-0 rounded-full transition-colors"
              :class="autoEcoEnabled ? 'bg-success/85' : 'bg-white/15'"
              role="switch"
              :aria-checked="autoEcoEnabled"
              @click="autoEcoEnabled = !autoEcoEnabled"
            >
              <span
                class="absolute top-0.5 h-3.5 w-3.5 rounded-full bg-white shadow transition-all"
                :class="autoEcoEnabled ? 'left-[16px]' : 'left-0.5'"
              />
            </button>
          </div>

          <template v-if="autoEcoEnabled">
            <div class="space-y-1">
              <p class="text-[11px] text-foreground/90">切到后台多久后开启节能</p>
              <div class="rounded-xl bg-white/[0.05] p-0.5">
                <OptionPicker
                  :model-value="autoEcoDelaySecs"
                  :options="AUTO_ECO_DELAY_OPTIONS"
                  @update:model-value="(val) => (autoEcoDelaySecs = Number(val))"
                />
              </div>
            </div>

            <div class="space-y-1.5">
              <p class="text-[11px] text-foreground/90">自动节能应用列表（逗号分隔）</p>
              <div class="flex flex-wrap gap-1">
                <button
                  v-for="preset in AUTO_ECO_PRESET_APPS"
                  :key="preset"
                  type="button"
                  class="rounded-md px-1.5 py-0.5 text-[10px] transition-colors"
                  :class="isAutoEcoPresetSelected(preset)
                    ? 'bg-success/20 text-success'
                    : 'bg-white/[0.06] text-muted-foreground/80 hover:bg-white/[0.12] hover:text-foreground'"
                  @click="toggleAutoEcoPresetApp(preset)"
                >
                  {{ isAutoEcoPresetSelected(preset) ? '✓ ' : '+ ' }}{{ preset }}
                </button>
              </div>
              <input
                v-model="autoEcoAppsText"
                type="text"
                placeholder="例如：WeChat.exe, chrome.exe, Discord.exe"
                class="w-full rounded-lg bg-white/[0.06] px-2.5 py-1.5 text-[11px] text-foreground placeholder:text-muted-foreground/50 focus:outline-none focus:ring-1 focus:ring-primary/60"
              />
            </div>
          </template>
        </div>

        <!-- 插电 / 电池自动切换电源计划 -->
        <div class="space-y-3 rounded-xl bg-white/[0.03] p-2.5">
          <div class="flex items-center justify-between gap-3">
            <div>
              <p class="text-xs font-medium text-foreground/90">插电 / 电池自动切电源计划</p>
              <p class="mt-0.5 text-[10px] text-muted-foreground/75">
                笔记本拔电自动省电续航，插电自动恢复性能（仅供电状态变化时触发）
              </p>
            </div>
            <button
              type="button"
              class="relative h-4.5 w-8 shrink-0 rounded-full transition-colors"
              :class="autoPowerEnabled ? 'bg-success/85' : 'bg-white/15'"
              role="switch"
              :aria-checked="autoPowerEnabled"
              @click="autoPowerEnabled = !autoPowerEnabled"
            >
              <span
                class="absolute top-0.5 h-3.5 w-3.5 rounded-full bg-white shadow transition-all"
                :class="autoPowerEnabled ? 'left-[16px]' : 'left-0.5'"
              />
            </button>
          </div>

          <template v-if="autoPowerEnabled">
            <div class="space-y-1">
              <p class="text-[11px] text-foreground/90">使用电池时自动切换为</p>
              <div class="rounded-xl bg-white/[0.05] p-0.5">
                <OptionPicker
                  :model-value="autoPowerBatteryPlan"
                  :options="AUTO_POWER_PLAN_OPTIONS"
                  @update:model-value="(val) => (autoPowerBatteryPlan = val as PowerPlanKind)"
                />
              </div>
            </div>

            <div class="space-y-1">
              <p class="text-[11px] text-foreground/90">接通电源时自动切换为</p>
              <div class="rounded-xl bg-white/[0.05] p-0.5">
                <OptionPicker
                  :model-value="autoPowerAcPlan"
                  :options="AUTO_POWER_PLAN_OPTIONS"
                  @update:model-value="(val) => (autoPowerAcPlan = val as PowerPlanKind)"
                />
              </div>
            </div>
          </template>
        </div>

        <!-- 管家免打扰应用列表 -->
        <div class="space-y-1.5 rounded-xl bg-white/[0.03] p-2.5">
          <p class="text-[11px] font-medium text-foreground/90">管家免打扰应用（逗号分隔）</p>
          <p class="text-[10px] text-muted-foreground/70">
            点过「别管它」的软件会自动记在这里，管家不再对它们弹窗或降速
          </p>
          <input
            v-model="agentIgnoredAppsText"
            type="text"
            placeholder="例如：obs64.exe, WeChat.exe"
            class="w-full rounded-lg bg-white/[0.06] px-2.5 py-1.5 text-[11px] text-foreground placeholder:text-muted-foreground/50 focus:outline-none focus:ring-1 focus:ring-primary/60"
          />
        </div>
        </div>

        <!-- 空间扫描范围 -->
        <div class="space-y-1.5">
          <p class="text-[11px] text-foreground/90">大文件扫描范围</p>
          <div class="flex gap-2">
            <div class="flex-1 rounded-xl bg-white/[0.05] p-0.5">
              <OptionPicker
                :model-value="minBytesMb"
                :options="MIN_MB_OPTIONS"
                @update:model-value="(val) => (minBytesMb = Number(val))"
              />
            </div>
            <div class="flex-1 rounded-xl bg-white/[0.05] p-0.5">
              <OptionPicker
                :model-value="dirDepth"
                :options="DEPTH_OPTIONS"
                @update:model-value="(val) => (dirDepth = Number(val))"
              />
            </div>
          </div>
          <p class="text-[10px] text-muted-foreground/65">
            大文件最小体积 · 文件夹统计深度（保存后下次扫描生效）
          </p>
        </div>

        <!-- 自定义清理目录（柔和折叠） -->
        <div class="rounded-xl bg-white/[0.03] px-2.5 py-2">
          <button
            type="button"
            class="flex w-full items-center justify-between text-[11px] font-medium text-muted-foreground/85 transition-colors hover:text-foreground"
            @click="customSectionOpen = !customSectionOpen"
          >
            <span>自定义清理目录（{{ customTargets.length }}）</span>
            <ChevronDown v-if="customSectionOpen" class="h-3.5 w-3.5" />
            <ChevronRight v-else class="h-3.5 w-3.5" />
          </button>

          <div v-if="customSectionOpen" class="mt-2 space-y-2">
            <div class="flex items-center justify-between">
              <p class="text-[10px] text-muted-foreground/70">扫描时一并纳入你添加的缓存目录</p>
              <button
                type="button"
                class="inline-flex h-6 items-center gap-1 rounded-lg bg-white/[0.06] px-2 text-[10px] text-foreground/85 transition-colors hover:bg-white/[0.12]"
                @click="showAddForm = !showAddForm"
              >
                <Plus class="h-3 w-3" />
                <span>添加</span>
              </button>
            </div>

            <div v-if="showAddForm" class="space-y-2 rounded-xl bg-white/[0.04] p-2.5">
              <input
                v-model="newPath"
                type="text"
                placeholder="目录路径，支持 %TEMP% 等环境变量"
                class="w-full rounded-lg bg-white/[0.06] px-2.5 py-1.5 text-[11px] text-foreground placeholder:text-muted-foreground/50 focus:bg-white/[0.09] focus:outline-none"
              />
              <div class="flex gap-2">
                <div class="flex-1 rounded-lg bg-white/[0.06] p-0.5">
                  <OptionPicker
                    :model-value="newCategory"
                    :options="CATEGORY_OPTIONS"
                    @update:model-value="(val) => (newCategory = String(val))"
                  />
                </div>
                <div class="flex-1 rounded-lg bg-white/[0.06] p-0.5">
                  <OptionPicker
                    :model-value="newLevel"
                    :options="LEVEL_OPTIONS"
                    @update:model-value="(val) => (newLevel = String(val) as 'safe' | 'confirm')"
                  />
                </div>
              </div>
              <input
                v-model="newDesc"
                type="text"
                placeholder="备注（可选）"
                class="w-full rounded-lg bg-white/[0.06] px-2.5 py-1.5 text-[11px] text-foreground placeholder:text-muted-foreground/50 focus:bg-white/[0.09] focus:outline-none"
              />
              <div class="flex items-center justify-end gap-1.5">
                <span v-if="ruleMsg" class="mr-auto text-[10px] text-warning">{{ ruleMsg }}</span>
                <Button size="sm" variant="ghost" class="h-6 rounded-lg px-2 text-[10px]" @click="showAddForm = false">
                  取消
                </Button>
                <Button size="sm" class="h-6 rounded-lg px-2.5 text-[10px]" @click="addRule">
                  确定
                </Button>
              </div>
            </div>

            <div v-if="customTargets.length > 0" class="space-y-1">
              <div
                v-for="(rule, i) in customTargets"
                :key="rule.id"
                class="group flex items-center gap-2 rounded-lg px-1.5 py-1 transition-colors hover:bg-white/[0.05]"
              >
                <button
                  type="button"
                  class="relative h-4 w-7 shrink-0 rounded-full transition-colors"
                  :class="rule.enabled ? 'bg-success/75' : 'bg-white/15'"
                  role="switch"
                  :aria-checked="rule.enabled"
                  :title="rule.enabled ? '已启用' : '已停用'"
                  @click="toggleRule(i)"
                >
                  <span
                    class="absolute top-0.5 h-3 w-3 rounded-full bg-white shadow transition-all"
                    :class="rule.enabled ? 'left-[14px]' : 'left-0.5'"
                  />
                </button>
                <div class="min-w-0 flex-1">
                  <p class="truncate text-[11px] text-foreground/90" :title="rule.path">{{ rule.path }}</p>
                  <p class="text-[10px] text-muted-foreground/70">
                    {{ categoryLabel(rule.category) }} · {{ rule.level === 'safe' ? '安全' : '需确认' }}
                  </p>
                </div>
                <button
                  type="button"
                  class="flex h-5 w-5 shrink-0 items-center justify-center rounded-md text-muted-foreground/60 opacity-0 transition-all hover:bg-destructive/20 hover:text-destructive group-hover:opacity-100"
                  title="删除"
                  @click="removeRule(i)"
                >
                  <Trash2 class="h-3 w-3" />
                </button>
              </div>
            </div>
            <p v-else-if="!showAddForm" class="text-[10px] text-muted-foreground/55">暂无自定义目录</p>
          </div>
        </div>

        <div class="flex justify-end">
          <button
            type="button"
            class="inline-flex h-7 items-center gap-1.5 rounded-xl bg-primary px-3 text-[11px] font-semibold text-primary-foreground shadow-sm transition-all hover:bg-primary/90 active:scale-[0.98] disabled:opacity-50"
            :disabled="saving"
            @click="handleSave"
          >
            <Loader2 v-if="saving" class="h-3 w-3 animate-spin" />
            <Save v-else class="h-3 w-3" />
            <span>{{ saving ? '保存中…' : '保存设置' }}</span>
          </button>
        </div>
      </section>

      <!-- ═══ 卡片 2：AI 模型配置（极简外层 + 可折叠高级选项） ═══ -->
      <section
        class="space-y-3 rounded-2xl bg-white/[0.045] p-3.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
      >
        <div class="flex items-center gap-1.5">
          <Orbit class="h-3.5 w-3.5 text-amber-300" />
          <h3 class="text-xs font-semibold text-foreground/95">AI 模型配置</h3>
        </div>

        <p class="text-[10px] leading-relaxed text-muted-foreground/75">
          配置一个大模型即可在首页使用 AI 管家，帮你排查卡顿、清理垃圾或关闭广告；所有系统改动均需你亲自确认。
        </p>

        <!-- 普通用户极简 3 步配置：服务商 + API 密钥 + 模型 -->
        <div class="space-y-2.5">
          <div class="space-y-1">
            <label class="text-[10px] text-muted-foreground/80">选择服务商</label>
            <div class="rounded-xl bg-white/[0.06] p-0.5">
              <OptionPicker
                :model-value="aiFormProvider"
                :options="providerPickerOptions"
                @update:model-value="handleProviderPresetChange"
              />
            </div>
          </div>

          <div class="space-y-1">
            <div class="flex items-center justify-between">
              <label class="text-[10px] text-muted-foreground/80">
                API 密钥 {{ currentPreset?.requires_api_key ? '' : '（本地服务可留空）' }}
              </label>
              <button
                v-if="aiFormMaskedKey && !aiFormClearKey"
                type="button"
                class="text-[10px] text-destructive/80 hover:underline"
                @click="handleClearSavedKey"
              >
                清除密钥
              </button>
            </div>
            <input
              v-model="aiFormApiKey"
              type="password"
              autocomplete="off"
              :placeholder="
                aiFormClearKey
                  ? '保存后将清除已存密钥'
                  : aiFormMaskedKey
                    ? `已加密保存 (${aiFormMaskedKey})，留空保持不变`
                    : '粘贴你的 API 密钥（本地加密保存）'
              "
              class="w-full rounded-xl bg-white/[0.06] px-2.5 py-2 text-[11px] text-foreground placeholder:text-muted-foreground/45 focus:bg-white/[0.09] focus:outline-none"
              @input="handleApiKeyInput"
            />
          </div>

          <div class="space-y-1">
            <div class="flex items-center justify-between">
              <label class="text-[10px] text-muted-foreground/80">模型选择</label>
              <button
                type="button"
                class="inline-flex items-center gap-1 text-[10px] text-amber-300 transition-opacity hover:opacity-85 disabled:opacity-45"
                :disabled="aiFetchingModels"
                @click="handleFetchModels"
              >
                <Loader2 v-if="aiFetchingModels" class="h-2.5 w-2.5 animate-spin" />
                <RefreshCw v-else class="h-2.5 w-2.5" />
                <span>获取模型列表</span>
              </button>
            </div>
            <input
              v-model="aiFormModel"
              type="text"
              list="ai-fetched-models"
              placeholder="例如：gpt-4.1-mini / deepseek-chat / qwen2.5:14b"
              class="w-full rounded-xl bg-white/[0.06] px-2.5 py-2 text-[11px] text-foreground placeholder:text-muted-foreground/45 focus:bg-white/[0.09] focus:outline-none"
            />
            <datalist id="ai-fetched-models">
              <option v-for="m in aiFormModels" :key="m" :value="m" />
            </datalist>
            <select
              v-if="aiFormModels.length > 0"
              :value="aiFormModel"
              class="w-full rounded-xl bg-white/[0.06] px-2.5 py-1.5 text-[11px] text-foreground/90 focus:bg-white/[0.09] focus:outline-none"
              @change="handleModelSelectChange"
            >
              <option value="" disabled class="bg-[hsl(28_12%_12%)]">快速选择已获取的模型…</option>
              <option
                v-for="m in aiFormModels"
                :key="m"
                :value="m"
                class="bg-[hsl(28_12%_12%)] text-foreground"
              >
                {{ m }}
              </option>
            </select>
            <p v-if="aiModelsHint" class="text-[10px] text-muted-foreground/75">{{ aiModelsHint }}</p>
          </div>

          <!-- 连接测试结果 -->
          <div
            v-if="aiTestResult"
            class="rounded-xl px-2.5 py-2 text-[10px]"
            :class="
              aiTestResult.ok
                ? aiTestResult.supports_tool_calling
                  ? 'bg-emerald-500/15 text-emerald-300'
                  : 'bg-amber-400/15 text-amber-200'
                : 'bg-destructive/15 text-destructive'
            "
          >
            <p>{{ aiTestResult.message }}</p>
            <p v-if="aiTestResult.ok" class="mt-0.5 text-[9px] opacity-80">
              响应延迟 {{ aiTestResult.latency_ms }}ms ·
              {{ aiTestResult.supports_tool_calling ? '支持完整智能排查与执行' : '仅提供文字建议' }}
            </p>
          </div>

          <!-- 测试连接 + 保存 -->
          <div class="flex items-center justify-between gap-2 pt-0.5">
            <button
              type="button"
              class="inline-flex h-8 items-center gap-1.5 rounded-xl bg-white/[0.07] px-3 text-[11px] font-medium text-foreground/85 transition-colors hover:bg-white/[0.12] disabled:opacity-45"
              :disabled="aiTestingConn"
              @click="handleTestConnection"
            >
              <Loader2 v-if="aiTestingConn" class="h-3 w-3 animate-spin" />
              <PlugZap v-else class="h-3 w-3" />
              <span>测试连接</span>
            </button>

            <button
              type="button"
              class="inline-flex h-8 items-center gap-1.5 rounded-xl bg-amber-400/20 px-4 text-[11px] font-semibold text-amber-100 transition-colors hover:bg-amber-400/30 disabled:opacity-45"
              :disabled="aiSavingProfile"
              @click="handleSaveAiProfile"
            >
              <Loader2 v-if="aiSavingProfile" class="h-3 w-3 animate-spin" />
              <Save v-else class="h-3 w-3" />
              <span>{{ aiSavingProfile ? '保存中…' : '保存' }}</span>
            </button>
          </div>

          <p
            v-if="aiStatusMsg"
            class="text-[10px]"
            :class="aiStatusMsg.startsWith('✓') ? 'text-success' : 'text-destructive'"
          >
            {{ aiStatusMsg }}
          </p>
        </div>

        <!-- ── 可折叠：高级选项（线协议、自定义 Base URL、多配置档管理、预览出站脱敏数据） ── -->
        <div class="rounded-xl bg-white/[0.03] px-2.5 py-2">
          <button
            type="button"
            class="flex w-full items-center justify-between text-[11px] font-medium text-muted-foreground/85 transition-colors hover:text-foreground"
            @click="aiAdvancedOpen = !aiAdvancedOpen"
          >
            <span>高级选项</span>
            <ChevronDown v-if="aiAdvancedOpen" class="h-3.5 w-3.5" />
            <ChevronRight v-else class="h-3.5 w-3.5" />
          </button>

          <div v-if="aiAdvancedOpen" class="mt-2.5 space-y-3">
            <!-- 配置档名称 -->
            <div class="space-y-1">
              <label class="text-[10px] text-muted-foreground/75">配置档名称</label>
              <input
                v-model="aiFormName"
                type="text"
                placeholder="例如：本机 Ollama / 云端 DeepSeek"
                class="w-full rounded-xl bg-white/[0.06] px-2.5 py-1.5 text-[11px] text-foreground placeholder:text-muted-foreground/45 focus:bg-white/[0.09] focus:outline-none"
              />
            </div>

            <!-- 线协议 -->
            <div class="space-y-1">
              <label class="text-[10px] text-muted-foreground/75">线协议</label>
              <div class="rounded-xl bg-white/[0.06] p-0.5">
                <OptionPicker
                  :model-value="aiFormProtocol"
                  :options="availableProtocolOptions"
                  @update:model-value="(val) => (aiFormProtocol = String(val) as ProtocolKind)"
                />
              </div>
              <p v-if="currentPreset" class="text-[9px] text-muted-foreground/65">
                {{ currentPreset.description }}
              </p>
            </div>

            <!-- 自定义 Base URL -->
            <div class="space-y-1">
              <label class="text-[10px] text-muted-foreground/75">自定义 Base URL</label>
              <input
                v-model="aiFormBaseUrl"
                type="text"
                placeholder="https://api.openai.com/v1"
                class="w-full rounded-xl bg-white/[0.06] px-2.5 py-1.5 text-[11px] text-foreground placeholder:text-muted-foreground/45 focus:bg-white/[0.09] focus:outline-none"
              />
            </div>

            <!-- 多配置档管理 -->
            <div class="space-y-1.5 pt-1">
              <div class="flex items-center justify-between">
                <span class="text-[10px] font-medium text-muted-foreground/80">
                  已保存配置档（{{ aiProfiles.length }}）
                </span>
                <button
                  type="button"
                  class="inline-flex items-center gap-1 rounded-lg bg-white/[0.06] px-2 py-0.5 text-[10px] text-foreground/85 transition-colors hover:bg-amber-400/15 hover:text-amber-200"
                  @click="resetNewAiProfileForm"
                >
                  <Plus class="h-3 w-3" />
                  <span>新建配置档</span>
                </button>
              </div>

              <div v-if="aiProfiles.length > 0" class="space-y-1">
                <div
                  v-for="p in aiProfiles"
                  :key="p.id"
                  class="flex items-center gap-2 rounded-xl px-2.5 py-1.5 transition-colors"
                  :class="
                    activeProfileId === p.id
                      ? 'bg-amber-400/12'
                      : 'bg-white/[0.03] hover:bg-white/[0.06]'
                  "
                >
                  <button
                    type="button"
                    class="flex min-w-0 flex-1 items-center gap-2 text-left"
                    @click="handleSelectActiveProfile(p.id)"
                  >
                    <span
                      class="flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-full"
                      :class="
                        activeProfileId === p.id
                          ? 'bg-amber-400/25 text-amber-200'
                          : 'bg-white/10 text-transparent'
                      "
                    >
                      <Check class="h-2.5 w-2.5" />
                    </span>
                    <div class="min-w-0 flex-1">
                      <p class="truncate text-[11px] font-medium text-foreground/90">{{ p.name }}</p>
                      <p class="truncate text-[9px] text-muted-foreground/70">
                        {{ p.model || '未指定模型' }} · {{ p.protocol }}
                        <span v-if="p.api_key_masked"> · {{ p.api_key_masked }}</span>
                      </p>
                    </div>
                  </button>
                  <button
                    type="button"
                    class="flex h-5 w-5 shrink-0 items-center justify-center rounded-md text-muted-foreground/70 hover:bg-white/10 hover:text-foreground"
                    title="载入编辑"
                    @click="loadProfileIntoForm(p)"
                  >
                    <Pencil class="h-3 w-3" />
                  </button>
                  <button
                    type="button"
                    class="flex h-5 w-5 shrink-0 items-center justify-center rounded-md text-muted-foreground/60 hover:bg-destructive/20 hover:text-destructive"
                    title="删除配置档"
                    @click="handleDeleteAiProfile(p.id)"
                  >
                    <Trash2 class="h-3 w-3" />
                  </button>
                </div>
              </div>
              <p v-else class="text-[10px] text-muted-foreground/55">
                保存上方配置后会自动出现在这里
              </p>
            </div>

            <!-- 预览出站脱敏数据 -->
            <div class="pt-1">
              <button
                type="button"
                class="inline-flex items-center gap-1.5 rounded-xl bg-white/[0.06] px-2.5 py-1.5 text-[10px] text-muted-foreground transition-colors hover:bg-white/[0.1] hover:text-foreground"
                @click="handleOpenRedactedPreview"
              >
                <Eye class="h-3 w-3" />
                <span>预览出站脱敏数据</span>
              </button>
            </div>
          </div>
        </div>
      </section>

      <!-- ═══ 卡片 3：软件与更新 ═══ -->
      <section
        class="space-y-3 rounded-2xl bg-white/[0.045] p-3.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
      >
        <div class="flex items-baseline justify-between">
          <h3 class="text-xs font-semibold text-foreground/95">软件与更新</h3>
          <span v-if="appVersion" class="text-[10px] tabular-nums text-muted-foreground/70">
            当前版本 v{{ appVersion }}
          </span>
        </div>

        <div class="flex items-center justify-between gap-3">
          <div>
            <p class="text-xs text-foreground/90">自动检查更新</p>
            <p class="mt-0.5 text-[10px] text-muted-foreground/75">发现新版本时提醒，由你决定是否安装</p>
          </div>
          <button
            type="button"
            class="relative h-4.5 w-8 shrink-0 rounded-full transition-colors"
            :class="autoUpdateEnabled ? 'bg-success/85' : 'bg-white/15'"
            role="switch"
            :aria-checked="autoUpdateEnabled"
            @click="autoUpdateEnabled = !autoUpdateEnabled"
          >
            <span
              class="absolute top-0.5 h-3.5 w-3.5 rounded-full bg-white shadow transition-all"
              :class="autoUpdateEnabled ? 'left-[16px]' : 'left-0.5'"
            />
          </button>
        </div>

        <div class="flex items-center justify-between gap-2 pt-0.5">
          <div class="min-w-0 flex-1">
            <div v-if="downloadingUpdate" class="flex items-center gap-2">
              <Progress :model-value="downloadProgress" class="h-1.5 min-w-0 flex-1" />
              <span class="shrink-0 text-[10px] tabular-nums text-muted-foreground">
                {{ downloadProgress === null ? '准备中…' : `${downloadProgress}%` }}
              </span>
            </div>
            <span v-else-if="updateAvailable && updateVersion" class="text-[11px] font-medium text-warning">
              有新版本 v{{ updateVersion }} 可用
            </span>
            <span
              v-else-if="updateMsg"
              class="text-[11px]"
              :class="updateMsg.startsWith('✓') ? 'text-success' : 'text-destructive'"
            >
              {{ updateMsg }}
            </span>
            <span v-else class="text-[10px] text-muted-foreground/60">
              定期获取性能优化与新功能
            </span>
          </div>

          <div class="flex shrink-0 items-center gap-1.5">
            <button
              v-if="updateAvailable && !downloadingUpdate"
              type="button"
              class="inline-flex h-7 items-center gap-1 rounded-xl bg-primary px-2.5 text-[11px] font-semibold text-primary-foreground transition-colors hover:bg-primary/90 disabled:opacity-45"
              :disabled="checkingUpdate"
              @click="handleInstallUpdate"
            >
              <Download class="h-3 w-3" />
              <span>立即更新</span>
            </button>
            <button
              type="button"
              class="inline-flex h-7 items-center gap-1 rounded-xl bg-white/[0.06] px-2.5 text-[11px] font-medium text-foreground/85 transition-colors hover:bg-white/[0.12] disabled:opacity-45"
              :disabled="checkingUpdate || downloadingUpdate"
              @click="handleCheckUpdate"
            >
              <Loader2 v-if="checkingUpdate" class="h-3 w-3 animate-spin" />
              <RefreshCw v-else class="h-3 w-3" />
              <span>检查更新</span>
            </button>
          </div>
        </div>

        <!-- 本地 Debug 日志目录快捷入口 -->
        <div class="flex items-center justify-between border-t border-white/[0.06] pt-2.5">
          <span class="text-[10px] text-muted-foreground/65">本地运行与排查日志</span>
          <button
            type="button"
            class="inline-flex h-6 items-center gap-1 rounded-lg bg-white/[0.05] px-2 text-[10px] text-muted-foreground/85 transition-colors hover:bg-white/[0.1] hover:text-foreground disabled:opacity-45"
            :disabled="openingLogsDir"
            @click="handleOpenLogsDir"
          >
            <FolderOpen class="h-3 w-3" />
            <span>打开日志目录</span>
          </button>
        </div>
      </section>
    </template>

    <!-- ═══ 预览出站脱敏数据弹窗 ═══ -->
    <div
      v-if="redactedModalOpen"
      data-drag-ignore
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-md"
      @click.self="redactedModalOpen = false"
    >
      <div
        class="flex max-h-[82%] w-full max-w-[380px] flex-col rounded-2xl bg-[hsl(28_12%_11%/0.96)] shadow-2xl ring-1 ring-white/[0.08]"
      >
        <div class="flex items-center justify-between px-4 py-3">
          <div class="flex items-center gap-1.5 text-xs font-semibold text-amber-200">
            <Eye class="h-3.5 w-3.5" />
            <span>出站脱敏数据预览</span>
          </div>
          <button
            type="button"
            class="flex h-6 w-6 items-center justify-center rounded-lg text-muted-foreground/70 transition-colors hover:bg-white/10 hover:text-foreground"
            @click="redactedModalOpen = false"
          >
            <X class="h-3.5 w-3.5" />
          </button>
        </div>
        <p class="px-4 text-[10px] text-muted-foreground/75">
          发往模型前会自动隐藏用户名（替换为 &lt;USER&gt;）并剥离命令行中的敏感密钥：
        </p>
        <div class="scrollbar-none flex-1 overflow-auto p-4 pt-2.5">
          <div v-if="redactedLoading" class="flex items-center justify-center py-8">
            <Loader2 class="h-4 w-4 animate-spin text-muted-foreground" />
          </div>
          <pre
            v-else
            class="whitespace-pre-wrap break-all rounded-xl bg-black/35 p-3 font-mono text-[10px] leading-relaxed text-foreground/85"
          >{{ redactedJson }}</pre>
        </div>
        <div class="flex justify-end px-4 pb-3">
          <Button
            size="sm"
            variant="ghost"
            class="h-7 rounded-xl bg-white/[0.06] px-3 text-[11px]"
            @click="redactedModalOpen = false"
          >
            关闭
          </Button>
        </div>
      </div>
    </div>

    <!-- 保存失败 toast -->
    <Toast
      :show="!!saveError"
      :message="`保存失败：${saveError}`"
      :raw-error="saveError"
      variant="error"
      @close="saveError = ''"
    />

    <!-- 更新失败 toast -->
    <Toast
      :show="!!updateError"
      :message="`更新失败：${humanizeError(updateError)}`"
      :raw-error="updateError"
      variant="error"
      @close="updateError = ''"
    />
  </div>
</template>