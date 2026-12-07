<script setup lang="ts">
import { computed, ref, onMounted, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { getVersion } from '@tauri-apps/api/app'
import { relaunch } from '@tauri-apps/plugin-process'
import {
  Check,
  Download,
  Eye,
  Loader2,
  Pencil,
  PlugZap,
  Plus,
  RefreshCw,
  Save,
  Sparkles,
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
  AiProfileView,
  AppConfig,
  ConnectionTestResult,
  CustomTarget,
  ProtocolKind,
  ProviderKind,
} from '../types/ipc'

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
  { value: 'openai_responses', label: 'OpenAI Responses (openai_responses)' },
  { value: 'openai_chat', label: 'OpenAI Chat (openai_chat)' },
  { value: 'anthropic_messages', label: 'Anthropic Messages (anthropic_messages)' },
]

// TASK-028：扫描与清理参数（大文件阈值 + 目录占用分解层数）
const MIN_MB_OPTIONS = [
  { value: 100, label: '≥ 100 MB' },
  { value: 500, label: '≥ 500 MB' },
  { value: 1000, label: '≥ 1 GB' },
]
const DEPTH_OPTIONS = [1, 2, 3, 4, 5].map((v) => ({ value: v, label: `${v} 层` }))
const minBytesMb = ref(100)
const dirDepth = ref(3)

const { setAlertThresholds } = useMonitor()

/* ═══════════ AI 模型接入状态（SPEC-040） ═══════════ */
const {
  presets: aiPresets,
  aiEnabled,
  profiles: aiProfiles,
  activeProfileId,
  loadConfig: loadAiConfig,
  setEnabled: setAiEnabled,
  saveProfile: saveAiProfile,
  deleteProfile: deleteAiProfile,
  setActiveProfile: setAiActiveProfile,
  fetchModels: fetchAiModels,
  testConnection: testAiConnection,
  previewRedactedContext,
} = useAi()

const aiEditorOpen = ref(false)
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

function openNewAiProfile() {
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
  aiEditorOpen.value = true
}

function openEditAiProfile(profile: AiProfileView) {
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
  aiEditorOpen.value = true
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

async function handleToggleAiEnabled() {
  try {
    await setAiEnabled(!aiEnabled.value)
  } catch (e) {
    aiStatusMsg.value = `✗ ${e}`
  }
}

async function handleSelectActiveProfile(id: string) {
  try {
    await setAiActiveProfile(id)
  } catch (e) {
    aiStatusMsg.value = `✗ ${e}`
  }
}

async function handleDeleteAiProfile(id: string) {
  try {
    await deleteAiProfile(id)
    if (aiEditingId.value === id) {
      aiEditorOpen.value = false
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
      aiModelsHint.value = `已拉取 ${res.models.length} 个模型，可下拉选择或手动输入`
      if (!aiFormModel.value.trim()) {
        aiFormModel.value = res.models[0]
      }
    }
  } catch (e) {
    aiModelsHint.value = `拉取失败（可手动输入模型 ID）：${e}`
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
    aiStatusMsg.value = '✗ 请填写 Base URL'
    return
  }
  if (!aiFormModel.value.trim()) {
    aiStatusMsg.value = '✗ 请选择或输入模型 ID'
    return
  }
  aiSavingProfile.value = true
  aiStatusMsg.value = ''
  try {
    const id = aiEditingId.value ?? `profile_${Date.now().toString(36)}`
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
      !activeProfileId.value,
    )
    aiEditorOpen.value = false
    aiStatusMsg.value = '✓ 模型配置档已加密保存'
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

/* ═══════════ 基础应用配置 ═══════════ */
const cpuPct = ref(80)
const memPct = ref(85)
const autostart = ref(false)
const loading = ref(true)
const saving = ref(false)
const savedMsg = ref('')
/** 保存失败原始错误（toast 复制按钮使用） */
const saveError = ref('')
let savedTimer: ReturnType<typeof setTimeout> | null = null

// 软件更新（tauri-plugin-updater，状态集中在 useUpdater 单例）
const appVersion = ref('')
const updateMsg = ref('')
/** 更新失败原始错误（toast 复制按钮使用） */
const updateError = ref('')
let updateTimer: ReturnType<typeof setTimeout> | null = null

function flashUpdateMsg(msg: string) {
  updateMsg.value = msg
  if (updateTimer) clearTimeout(updateTimer)
  updateTimer = setTimeout(() => { updateMsg.value = '' }, 6000)
}

async function handleCheckUpdate() {
  if (checkingUpdate.value || downloadingUpdate.value) return
  flashUpdateMsg('')
  const version = await checkForUpdate()
  if (version) {
    flashUpdateMsg(`发现新版本 ${version}，可点击安装`)
  } else if (lastCheckError.value) {
    // 检查失败 ≠ 无更新：端点/网络故障如实提示，不再伪装「已是最新版本」
    flashUpdateMsg(`✗ 检查失败：${humanizeError(lastCheckError.value)}`)
  } else if (updateAvailable.value && updateVersion.value) {
    // 端点全部「成功响应」但清单滞后（如备用端点未同步新版）时 check() 静默
    // 返回 null 且无错误——已知存在待更版本时不谎报「已是最新版本」
    flashUpdateMsg(`未能确认更新（更新源清单可能滞后），稍后可重试安装 v${updateVersion.value}`)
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
    // Windows：passive 安装器会接管进程（/R 自动重启），走不到这里；
    // macOS/Linux 需显式重启完成替换
    await relaunch()
  } catch (e) {
    updateMsg.value = ''
    // Error 实例取 message，避免 toast 出现「Error: 」前缀伪影
    updateError.value = e instanceof Error ? e.message : String(e)
  }
}

// 自定义清理规则
const customTargets = ref<CustomTarget[]>([])
const showAddForm = ref(false)
const newPath = ref('')
const newCategory = ref('temp')
const newLevel = ref<'safe' | 'confirm'>('safe')
const newDesc = ref('')
const ruleMsg = ref('')
let ruleTimer: ReturnType<typeof setTimeout> | null = null

onMounted(async () => {
  // 进入设置页：清除设置 tab 的更新角标（用户已注意到）
  markUpdateSeen()
  void loadAiConfig()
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
    // TASK-028：旧配置 disk_scan 缺失/null → 回退默认
    minBytesMb.value = cfg.disk_scan?.min_bytes_mb ?? 100
    dirDepth.value = cfg.disk_scan?.dir_depth ?? 3
  } catch {
    // 使用默认值
  }
  loading.value = false
})

onUnmounted(() => {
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
    // 统一读取现有配置并合并更新全部字段（单配置唯一真源）
    const cfg = await invoke<AppConfig>('get_config')
    cfg.alert_cpu_pct = cpuPct.value
    cfg.alert_mem_pct = memPct.value
    cfg.autostart = autostart.value
    cfg.auto_update = autoUpdateEnabled.value
    cfg.custom_targets = customTargets.value
    cfg.disk_scan = { min_bytes_mb: minBytesMb.value, dir_depth: dirDepth.value }
    await invoke('set_config', { config: cfg })
    setAlertThresholds(cpuPct.value, memPct.value)

    savedMsg.value = '✓ 已保存'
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
  <div class="scrollbar-none flex h-full flex-col gap-6 overflow-y-auto px-1 py-1">
    <div v-if="loading" class="flex flex-1 items-center justify-center">
      <Loader2 class="h-4 w-4 animate-spin text-muted-foreground" />
    </div>

    <template v-else>
      <!-- ═══ 告警阈值：边距分区，无背景块 ═══ -->
      <section class="space-y-4">
        <h3 class="text-[11px] font-semibold text-foreground/85">告警阈值</h3>

        <div class="space-y-4">
          <!-- CPU threshold -->
          <div>
            <div class="flex items-baseline justify-between">
              <span class="text-xs text-foreground/90">CPU 告警阈值</span>
              <span class="text-xs tabular-nums text-primary">{{ cpuPct }}%</span>
            </div>
            <input
              v-model.number="cpuPct"
              type="range"
              min="50"
              max="100"
              step="5"
              class="slider-capsule mt-2.5 w-full"
            />
            <p class="mt-1 text-[10px] text-muted-foreground/70">CPU 占用超过该值时发送系统通知</p>
          </div>

          <!-- Memory threshold -->
          <div>
            <div class="flex items-baseline justify-between">
              <span class="text-xs text-foreground/90">内存告警阈值</span>
              <span class="text-xs tabular-nums text-primary">{{ memPct }}%</span>
            </div>
            <input
              v-model.number="memPct"
              type="range"
              min="50"
              max="100"
              step="5"
              class="slider-capsule mt-2.5 w-full"
            />
            <p class="mt-1 text-[10px] text-muted-foreground/70">内存占用超过该值时发送系统通知</p>
          </div>
        </div>
      </section>

      <!-- ═══ 启动 ═══ -->
      <section class="space-y-2.5">
        <h3 class="text-[11px] font-semibold text-foreground/85">启动</h3>
        <div class="flex items-center justify-between">
          <div>
            <span class="text-xs text-foreground/90">开机自启</span>
            <p class="mt-0.5 text-[10px] text-muted-foreground/70">登录 Windows 后自动启动 PonyClean</p>
          </div>
          <button
            class="relative h-4 w-7 shrink-0 rounded-full transition-colors"
            :class="autostart ? 'bg-success/80' : 'bg-white/15'"
            role="switch"
            :aria-checked="autostart"
            @click="autostart = !autostart"
          >
            <span
              class="absolute top-0.5 h-3 w-3 rounded-full bg-white shadow transition-all"
              :class="autostart ? 'left-[14px]' : 'left-0.5'"
            />
          </button>
        </div>
      </section>

      <!-- ═══ 自定义清理规则 ═══ -->
      <section class="space-y-2.5">
        <div class="flex items-center justify-between">
          <h3 class="text-[11px] font-semibold text-foreground/85">自定义清理规则</h3>
          <button
            class="flex h-5 w-5 items-center justify-center rounded text-muted-foreground transition-colors hover:bg-primary/15 hover:text-primary"
            title="添加规则"
            @click="showAddForm = !showAddForm"
          >
            <Plus class="h-3.5 w-3.5" />
          </button>
        </div>
        <p class="text-[10px] text-muted-foreground/70">
          添加你自己的缓存/临时目录，扫描时一并纳入（受保护路径自动跳过）
        </p>

        <!-- Add form -->
        <div v-if="showAddForm" class="space-y-2 pt-0.5">
          <input
            v-model="newPath"
            type="text"
            placeholder="目录路径，支持 %TEMP% 等环境变量"
            class="w-full border-0 border-b border-white/10 bg-transparent px-0.5 pb-1 pt-0.5 text-[11px] text-foreground placeholder:text-muted-foreground/50 focus:border-primary/60 focus:outline-none"
          />
          <div class="flex gap-2">
            <OptionPicker
              v-model="newCategory"
              :options="CATEGORY_OPTIONS"
            />
            <OptionPicker
              v-model="newLevel"
              :options="LEVEL_OPTIONS"
            />
          </div>
          <input
            v-model="newDesc"
            type="text"
            placeholder="描述（可选）"
            class="w-full border-0 border-b border-white/10 bg-transparent px-0.5 pb-1 pt-0.5 text-[11px] text-foreground placeholder:text-muted-foreground/50 focus:border-primary/60 focus:outline-none"
          />
          <div class="flex items-center justify-end gap-1.5">
            <span v-if="ruleMsg" class="text-[10px] text-warning">{{ ruleMsg }}</span>
            <Button size="sm" variant="ghost" @click="showAddForm = false">取消</Button>
            <Button size="sm" @click="addRule">添加</Button>
          </div>
        </div>

        <!-- Rule list -->
        <div v-if="customTargets.length > 0" class="space-y-0.5 pt-0.5">
          <div
            v-for="(rule, i) in customTargets"
            :key="rule.id"
            class="group flex items-center gap-2 rounded px-1 py-1 transition-colors hover:bg-muted/20"
          >
            <button
              class="relative h-4 w-7 shrink-0 rounded-full transition-colors"
              :class="rule.enabled ? 'bg-success/70' : 'bg-white/15'"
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
              class="flex h-5 w-5 shrink-0 items-center justify-center rounded text-muted-foreground/60 opacity-60 transition-all group-hover:opacity-100 hover:bg-destructive/20 hover:text-destructive"
              title="删除规则"
              @click="removeRule(i)"
            >
              <Trash2 class="h-3 w-3" />
            </button>
          </div>
        </div>
        <p v-else-if="!showAddForm" class="text-[10px] text-muted-foreground/50">暂无自定义规则</p>
      </section>

      <!-- ═══ 扫描与清理参数（TASK-028） ═══ -->
      <section class="space-y-2.5">
        <h3 class="text-[11px] font-semibold text-foreground/85">扫描与清理参数</h3>
        <p class="text-[10px] text-muted-foreground/70">
          调整空间分析的范围，保存后下次扫描生效
        </p>
        <div class="flex gap-2">
          <OptionPicker v-model="minBytesMb" :options="MIN_MB_OPTIONS" />
          <OptionPicker v-model="dirDepth" :options="DEPTH_OPTIONS" />
        </div>
        <p class="text-[10px] text-muted-foreground/60">
          大文件最小体积 · 目录占用分解层数（层数只影响目录分解粒度，不影响扫描范围）
        </p>
      </section>

      <!-- ═══ AI 模型接入（SPEC-040） ═══ -->
      <section class="space-y-3 rounded-lg border border-white/8 bg-white/[0.02] p-3">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-1.5">
            <Sparkles class="h-3.5 w-3.5 text-amber-300" />
            <h3 class="text-[11px] font-semibold text-foreground/90">AI 模型接入</h3>
          </div>
          <button
            type="button"
            class="relative h-4 w-7 shrink-0 rounded-full transition-colors"
            :class="aiEnabled ? 'bg-amber-400/80' : 'bg-white/15'"
            role="switch"
            :aria-checked="aiEnabled"
            title="启用或关闭 AI 副驾"
            @click="handleToggleAiEnabled"
          >
            <span
              class="absolute top-0.5 h-3 w-3 rounded-full bg-white shadow transition-all"
              :class="aiEnabled ? 'left-[14px]' : 'left-0.5'"
            />
          </button>
        </div>

        <p class="text-[10px] leading-relaxed text-muted-foreground/75">
          默认关闭、100% 离线。启用后将在侧栏露出 AI 副驾入口；API Key 经 Windows DPAPI 加密存储，所有写操作均需人工确认。
        </p>

        <!-- 快捷操作栏：添加配置档 + 预览出站脱敏数据 -->
        <div class="flex flex-wrap items-center gap-1.5">
          <Button
            size="sm"
            variant="ghost"
            class="h-6 gap-1 bg-white/6 px-2 text-[10px] text-foreground/90 hover:bg-amber-400/15 hover:text-amber-200"
            @click="openNewAiProfile"
          >
            <Plus class="h-3 w-3" />
            <span>新增配置档</span>
          </Button>
          <Button
            size="sm"
            variant="ghost"
            class="h-6 gap-1 bg-white/6 px-2 text-[10px] text-muted-foreground hover:bg-white/10 hover:text-foreground"
            @click="handleOpenRedactedPreview"
          >
            <Eye class="h-3 w-3" />
            <span>预览出站脱敏数据</span>
          </Button>
        </div>

        <!-- 多 Profile 列表 -->
        <div v-if="aiProfiles.length > 0" class="space-y-1">
          <div
            v-for="p in aiProfiles"
            :key="p.id"
            class="flex items-center gap-2 rounded-md border px-2 py-1.5 transition-colors"
            :class="
              activeProfileId === p.id
                ? 'border-amber-300/35 bg-amber-400/10'
                : 'border-white/6 bg-white/[0.02] hover:bg-white/[0.05]'
            "
          >
            <button
              type="button"
              class="flex min-w-0 flex-1 items-center gap-2 text-left"
              @click="handleSelectActiveProfile(p.id)"
            >
              <span
                class="flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-full border"
                :class="
                  activeProfileId === p.id
                    ? 'border-amber-300 bg-amber-400/25 text-amber-200'
                    : 'border-white/20 text-transparent'
                "
              >
                <Check class="h-2.5 w-2.5" />
              </span>
              <div class="min-w-0 flex-1">
                <p class="truncate text-[11px] font-medium text-foreground/90">{{ p.name }}</p>
                <p class="truncate text-[9px] text-muted-foreground/70">
                  {{ p.model || '未指定模型' }} · {{ p.protocol }}
                  <span v-if="p.api_key_masked"> · {{ p.api_key_masked }}</span>
                  <span v-else> · 无 Key</span>
                </p>
              </div>
            </button>
            <button
              type="button"
              class="flex h-5 w-5 shrink-0 items-center justify-center rounded text-muted-foreground/70 hover:bg-white/10 hover:text-foreground"
              title="编辑配置档"
              @click="openEditAiProfile(p)"
            >
              <Pencil class="h-3 w-3" />
            </button>
            <button
              type="button"
              class="flex h-5 w-5 shrink-0 items-center justify-center rounded text-muted-foreground/60 hover:bg-destructive/20 hover:text-destructive"
              title="删除配置档"
              @click="handleDeleteAiProfile(p.id)"
            >
              <Trash2 class="h-3 w-3" />
            </button>
          </div>
        </div>
        <p v-else-if="!aiEditorOpen" class="text-[10px] text-muted-foreground/55">
          暂无模型配置档，点击「新增配置档」接入 OpenAI / DeepSeek / Gemini / Anthropic / Ollama 等服务
        </p>

        <!-- Profile 编辑表单 -->
        <div
          v-if="aiEditorOpen"
          class="space-y-2.5 rounded-md border border-white/10 bg-black/25 p-2.5 text-[11px]"
        >
          <div class="flex items-center justify-between">
            <span class="text-[10px] font-semibold text-amber-200">
              {{ aiEditingId ? '编辑模型配置档' : '新建模型配置档' }}
            </span>
            <button
              type="button"
              class="text-muted-foreground/60 hover:text-foreground"
              @click="aiEditorOpen = false"
            >
              <X class="h-3.5 w-3.5" />
            </button>
          </div>

          <div class="space-y-1">
            <label class="text-[10px] text-muted-foreground/75">配置档名称</label>
            <input
              v-model="aiFormName"
              type="text"
              placeholder="例如：本机 Ollama / 云端 DeepSeek"
              class="w-full rounded border border-white/10 bg-white/5 px-2 py-1 text-[11px] text-foreground placeholder:text-muted-foreground/45 focus:border-amber-300/50 focus:outline-none"
            />
          </div>

          <!-- Provider 预设选择 + 协议选择 -->
          <div class="grid grid-cols-2 gap-2">
            <div class="space-y-1">
              <label class="text-[10px] text-muted-foreground/75">Provider 预设</label>
              <OptionPicker
                :model-value="aiFormProvider"
                :options="providerPickerOptions"
                @update:model-value="handleProviderPresetChange"
              />
            </div>
            <div class="space-y-1">
              <label class="text-[10px] text-muted-foreground/75">线协议</label>
              <OptionPicker
                :model-value="aiFormProtocol"
                :options="availableProtocolOptions"
                @update:model-value="(val) => (aiFormProtocol = String(val) as ProtocolKind)"
              />
            </div>
          </div>

          <p v-if="currentPreset" class="text-[9px] text-muted-foreground/65">
            {{ currentPreset.description }}
          </p>

          <!-- Base URL -->
          <div class="space-y-1">
            <label class="text-[10px] text-muted-foreground/75">Base URL</label>
            <input
              v-model="aiFormBaseUrl"
              type="text"
              placeholder="https://api.openai.com/v1"
              class="w-full rounded border border-white/10 bg-white/5 px-2 py-1 text-[11px] text-foreground placeholder:text-muted-foreground/45 focus:border-amber-300/50 focus:outline-none"
            />
          </div>

          <!-- API Key 安全输入与掩码回显 -->
          <div class="space-y-1">
            <div class="flex items-center justify-between">
              <label class="text-[10px] text-muted-foreground/75">
                API Key {{ currentPreset?.requires_api_key ? '（必填）' : '（本地/自定义可留空）' }}
              </label>
              <button
                v-if="aiFormMaskedKey && !aiFormClearKey"
                type="button"
                class="text-[9px] text-destructive/80 hover:underline"
                @click="aiFormClearKey = true; aiFormApiKey = ''"
              >
                清除已保存 Key
              </button>
            </div>
            <input
              v-model="aiFormApiKey"
              type="password"
              @input="if (aiFormApiKey.trim()) aiFormClearKey = false"
              autocomplete="off"
              :placeholder="
                aiFormClearKey
                  ? '保存后将清除已存储的 API Key'
                  : aiFormMaskedKey
                    ? `已加密存储 (${aiFormMaskedKey})，留空则保持不变`
                    : '输入 API Key（Windows DPAPI 加密落盘）'
              "
              class="w-full rounded border border-white/10 bg-white/5 px-2 py-1 text-[11px] text-foreground placeholder:text-muted-foreground/45 focus:border-amber-300/50 focus:outline-none"
            />
          </div>

          <!-- 模型列表拉取 + 手动输入双模式 -->
          <div class="space-y-1">
            <div class="flex items-center justify-between">
              <label class="text-[10px] text-muted-foreground/75">模型 ID（支持拉取选择或直接手输）</label>
              <button
                type="button"
                class="flex items-center gap-1 text-[10px] text-amber-300 hover:underline disabled:opacity-50"
                :disabled="aiFetchingModels"
                @click="handleFetchModels"
              >
                <Loader2 v-if="aiFetchingModels" class="h-2.5 w-2.5 animate-spin" />
                <RefreshCw v-else class="h-2.5 w-2.5" />
                <span>刷新模型列表</span>
              </button>
            </div>
            <input
              v-model="aiFormModel"
              type="text"
              list="ai-fetched-models"
              placeholder="例如：gpt-4.1-mini / deepseek-chat / qwen2.5:14b"
              class="w-full rounded border border-white/10 bg-white/5 px-2 py-1 text-[11px] text-foreground placeholder:text-muted-foreground/45 focus:border-amber-300/50 focus:outline-none"
            />
            <datalist id="ai-fetched-models">
              <option v-for="m in aiFormModels" :key="m" :value="m" />
            </datalist>
            <select
              v-if="aiFormModels.length > 0"
              :value="aiFormModel"
              class="w-full rounded border border-white/10 bg-white/5 px-2 py-1 text-[10px] text-foreground/90 focus:border-amber-300/40 focus:outline-none"
              @change="aiFormModel = ($event.target as HTMLSelectElement).value"
            >
              <option value="" disabled class="bg-[hsl(28_12%_12%)]">从已拉取模型中快速选择…</option>
              <option
                v-for="m in aiFormModels"
                :key="m"
                :value="m"
                class="bg-[hsl(28_12%_12%)] text-foreground"
              >
                {{ m }}
              </option>
            </select>
            <p v-if="aiModelsHint" class="text-[9px] text-muted-foreground/75">{{ aiModelsHint }}</p>
          </div>

          <!-- 测试连接结果（含 Tool Calling 探测提示） -->
          <div
            v-if="aiTestResult"
            class="rounded px-2 py-1.5 text-[10px]"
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
              延迟 {{ aiTestResult.latency_ms }}ms ·
              {{ aiTestResult.supports_tool_calling ? '支持 Tool Calling 受控执行' : '降级为只读建议模式' }}
            </p>
          </div>

          <div class="flex items-center justify-between gap-2 pt-1">
            <Button
              size="sm"
              variant="ghost"
              class="h-6 gap-1 bg-white/6 px-2 text-[10px] text-foreground/85 hover:bg-white/12"
              :disabled="aiTestingConn"
              @click="handleTestConnection"
            >
              <Loader2 v-if="aiTestingConn" class="h-3 w-3 animate-spin" />
              <PlugZap v-else class="h-3 w-3" />
              <span>测试连接</span>
            </Button>
            <div class="flex items-center gap-1.5">
              <Button size="sm" variant="ghost" class="h-6 px-2 text-[10px]" @click="aiEditorOpen = false">
                取消
              </Button>
              <Button
                size="sm"
                class="h-6 bg-amber-400/20 px-2.5 text-[10px] text-amber-200 hover:bg-amber-400/30"
                :disabled="aiSavingProfile"
                @click="handleSaveAiProfile"
              >
                {{ aiSavingProfile ? '保存中…' : '保存配置档' }}
              </Button>
            </div>
          </div>
        </div>

        <p
          v-if="aiStatusMsg"
          class="text-[10px]"
          :class="aiStatusMsg.startsWith('✓') ? 'text-success' : 'text-destructive'"
        >
          {{ aiStatusMsg }}
        </p>
      </section>

      <!-- ═══ 软件更新 ═══ -->
      <section class="space-y-2.5">
        <div class="flex items-baseline justify-between">
          <h3 class="text-[11px] font-semibold text-foreground/85">软件更新</h3>
          <span v-if="appVersion" class="text-[10px] tabular-nums text-muted-foreground/60">当前版本 v{{ appVersion }}</span>
        </div>
        <p class="text-[10px] text-muted-foreground/70">
          自动检查新版本并提醒；安装由你确认，安装后自动重启应用
        </p>

        <!-- 自动更新开关 -->
        <div class="flex items-center justify-between">
          <div>
            <span class="text-xs text-foreground/90">自动检查更新</span>
            <p class="mt-0.5 text-[10px] text-muted-foreground/70">每 1 小时自动检查，发现新版本提醒，不自动安装</p>
          </div>
          <button
            class="relative h-4 w-7 shrink-0 rounded-full transition-colors"
            :class="autoUpdateEnabled ? 'bg-success/80' : 'bg-white/15'"
            role="switch"
            :aria-checked="autoUpdateEnabled"
            @click="autoUpdateEnabled = !autoUpdateEnabled"
          >
            <span
              class="absolute top-0.5 h-3 w-3 rounded-full bg-white shadow transition-all"
              :class="autoUpdateEnabled ? 'left-[14px]' : 'left-0.5'"
            />
          </button>
        </div>

        <!-- 更新状态 + 操作 -->
        <div class="flex items-center justify-between gap-2">
          <div class="min-w-0 flex-1">
            <!-- 下载中：仅进度条 + 百分比指示（不再叠加 spinner，避免多重 loading） -->
            <div v-if="downloadingUpdate" class="flex items-center gap-2">
              <Progress :model-value="downloadProgress" class="h-1.5 min-w-0 flex-1" />
              <span class="shrink-0 text-[10px] tabular-nums text-muted-foreground">
                {{ downloadProgress === null ? '准备中…' : `${downloadProgress}%` }}
              </span>
            </div>
            <span
              v-else-if="updateAvailable && updateVersion"
              class="text-[11px] text-warning"
            >
              有可用更新 v{{ updateVersion }}
            </span>
            <span v-else-if="updateMsg" class="text-[11px]" :class="updateMsg.startsWith('✓') ? 'text-success' : 'text-destructive'">
              {{ updateMsg }}
            </span>
          </div>

          <div class="flex shrink-0 items-center gap-1.5">
            <!-- 下载中隐藏安装按钮：进度条行已完整表达进行中状态 -->
            <Button
              v-if="updateAvailable && !downloadingUpdate"
              size="icon-sm"
              variant="ghost"
              :disabled="checkingUpdate"
              title="下载并安装更新"
              aria-label="下载并安装更新"
              @click="handleInstallUpdate"
            >
              <Download class="h-3.5 w-3.5" />
            </Button>
            <Button
              size="icon-sm"
              variant="ghost"
              :disabled="checkingUpdate || downloadingUpdate"
              title="检查更新"
              aria-label="检查更新"
              @click="handleCheckUpdate"
            >
              <RefreshCw v-if="!checkingUpdate" class="h-3.5 w-3.5" />
              <Loader2 v-else class="h-3.5 w-3.5 animate-spin" />
            </Button>
          </div>
        </div>
      </section>

      <!-- Save -->
      <div class="mt-auto flex items-center justify-between pt-2">
        <span v-if="savedMsg" class="text-[11px]" :class="savedMsg.startsWith('✓') ? 'text-success' : 'text-destructive'">
          {{ savedMsg }}
        </span>
        <span v-else class="text-[10px] text-muted-foreground/60">设置保存在本地配置文件中</span>
        <Button
          size="icon-sm"
          variant="ghost"
          :disabled="saving"
          title="保存设置"
          aria-label="保存设置"
          @click="handleSave"
        >
          <Save v-if="!saving" class="h-3.5 w-3.5" />
          <Loader2 v-else class="h-3.5 w-3.5 animate-spin" />
        </Button>
      </div>
    </template>

    <!-- ═══ 预览出站脱敏数据弹窗 ═══ -->
    <div
      v-if="redactedModalOpen"
      data-drag-ignore
      class="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-sm"
      @click.self="redactedModalOpen = false"
    >
      <div class="flex max-h-[82%] w-full max-w-[380px] flex-col rounded-xl border border-white/12 bg-[hsl(28_12%_11%)] shadow-2xl">
        <div class="flex items-center justify-between border-b border-white/10 px-3 py-2">
          <div class="flex items-center gap-1.5 text-xs font-semibold text-amber-200">
            <Eye class="h-3.5 w-3.5" />
            <span>出站脱敏数据预览</span>
          </div>
          <button
            type="button"
            class="text-muted-foreground/70 hover:text-foreground"
            @click="redactedModalOpen = false"
          >
            <X class="h-3.5 w-3.5" />
          </button>
        </div>
        <p class="px-3 pt-2 text-[10px] text-muted-foreground/75">
          以下为发往云端/本地模型前的真实脱敏样本（用户名已替换为 &lt;USER&gt;，命令行密钥已剥离）：
        </p>
        <div class="scrollbar-none flex-1 overflow-auto p-3">
          <div v-if="redactedLoading" class="flex items-center justify-center py-8">
            <Loader2 class="h-4 w-4 animate-spin text-muted-foreground" />
          </div>
          <pre
            v-else
            class="whitespace-pre-wrap break-all rounded-md border border-white/8 bg-black/40 p-2.5 font-mono text-[10px] leading-relaxed text-foreground/85"
          >{{ redactedJson }}</pre>
        </div>
        <div class="flex justify-end border-t border-white/10 px-3 py-2">
          <Button size="sm" variant="ghost" class="h-6 px-2.5 text-[10px]" @click="redactedModalOpen = false">
            关闭
          </Button>
        </div>
      </div>
    </div>

    <!-- ═══ 保存失败 toast ═══ -->
    <Toast
      :show="!!saveError"
      :message="`保存失败：${saveError}`"
      :raw-error="saveError"
      variant="error"
      @close="saveError = ''"
    />

    <!-- ═══ 更新失败 toast ═══ -->
    <Toast
      :show="!!updateError"
      :message="`更新失败：${humanizeError(updateError)}`"
      :raw-error="updateError"
      variant="error"
      @close="updateError = ''"
    />
  </div>
</template>