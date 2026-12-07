<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import {
  AlertCircle,
  AlertTriangle,
  ChevronDown,
  ChevronRight,
  History,
  Loader2,
  RefreshCw,
  RotateCcw,
  ShieldAlert,
  Sparkles,
  Undo2,
} from 'lucide-vue-next'
import { Button } from '../components/ui/button'
import { Switch } from '../components/ui/switch'
import { Toast } from '../components/ui/toast'
import StartupPanel from './StartupPanel.vue'
import {
  useDebloat,
  type DebloatRuleItem,
  type DebloatSnapshot,
} from '../composables/useDebloat'

type OptimizeGroup = 'ads_telemetry' | 'ai_apps' | 'startup'

interface PendingConfirmAction {
  kind: 'apply' | 'rollback_snapshot'
  title: string
  confirmText: string
  label?: string
  rules?: DebloatRuleItem[]
  snapshot?: DebloatSnapshot
}

const activeGroup = ref<OptimizeGroup>('ads_telemetry')
const showSnapshotHistory = ref(false)
const pendingConfirm = ref<PendingConfirmAction | null>(null)

const {
  rules,
  snapshots,
  driftItems,
  driftMap,
  loading,
  loadFailed,
  busy,
  busyRuleId,
  toastMsg,
  toastVariant,
  rawError,
  appliedCount,
  driftCount,
  safePendingRules,
  latestActiveSnapshot,
  restorableRuleIds,
  adsRules,
  telemetryRules,
  aiRules,
  preinstalledRules,
  loadAll,
  applyRules,
  rollbackRule,
  rollbackSnapshot,
  clearToast,
} = useDebloat()

const adsTelemetryCount = computed(() => adsRules.value.length + telemetryRules.value.length)
const aiAppsCount = computed(() => aiRules.value.length + preinstalledRules.value.length)

const pendingHasConfirmRisk = computed(() =>
  (pendingConfirm.value?.rules ?? []).some((r) => r.risk === 'confirm'),
)
const pendingRequiresAdmin = computed(() => {
  if (pendingConfirm.value?.kind === 'apply') {
    return (pendingConfirm.value.rules ?? []).some((r) => r.requires_admin)
  }
  if (pendingConfirm.value?.kind === 'rollback_snapshot') {
    const snap = pendingConfirm.value.snapshot
    if (!snap) return false
    const ruleSet = new Set(snap.rule_ids)
    return rules.value.some((r) => ruleSet.has(r.id) && r.requires_admin)
  }
  return false
})

function formatSnapshotTime(ts: string): string {
  if (!ts) return ''
  return ts.replace('T', ' ').replace(/\.\d+Z?$/, '').slice(0, 16)
}

function handleRuleToggle(rule: DebloatRuleItem, nextChecked: boolean) {
  if (busy.value || rule.state === 'not_applicable') return

  if (nextChecked) {
    if (rule.risk === 'confirm') {
      pendingConfirm.value = {
        kind: 'apply',
        title: `确认应用「${rule.name}」`,
        confirmText: '确认应用',
        label: `应用规则：${rule.name}`,
        rules: [rule],
      }
      return
    }
    void applyRules([rule.id], `应用规则：${rule.name}`)
  } else {
    void rollbackRule(rule.id)
  }
}

function handleSingleRollback(rule: DebloatRuleItem) {
  if (busy.value) return
  void rollbackRule(rule.id)
}

function requestOneClickSafeAds() {
  if (busy.value || safePendingRules.value.length === 0) return
  pendingConfirm.value = {
    kind: 'apply',
    title: '确认一键去广告（仅 Safe 级）',
    confirmText: `确认应用 (${safePendingRules.value.length} 项)`,
    label: '一键去广告（Safe 级）',
    rules: safePendingRules.value,
  }
}

function requestReapplyDrifted() {
  if (busy.value || driftItems.value.length === 0) return
  const driftSet = new Set(driftItems.value.map((d) => d.rule_id))
  const targetRules = rules.value.filter((r) => driftSet.has(r.id))
  if (targetRules.length === 0) return
  pendingConfirm.value = {
    kind: 'apply',
    title: '确认重新应用漂移规则',
    confirmText: `重新应用 (${targetRules.length} 项)`,
    label: '漂移项一键重新应用',
    rules: targetRules,
  }
}

function requestUndoLastSnapshot() {
  const snap = latestActiveSnapshot.value
  if (busy.value || !snap) return
  requestRollbackSnapshot(snap)
}

function requestRollbackSnapshot(snap: DebloatSnapshot) {
  if (busy.value || snap.rolled_back) return
  pendingConfirm.value = {
    kind: 'rollback_snapshot',
    title: '确认撤销优化并还原快照',
    confirmText: '确认还原',
    snapshot: snap,
  }
}

async function executePendingConfirm() {
  const action = pendingConfirm.value
  pendingConfirm.value = null
  if (!action) return

  if (action.kind === 'apply' && action.rules && action.rules.length > 0) {
    await applyRules(
      action.rules.map((r) => r.id),
      action.label,
    )
  } else if (action.kind === 'rollback_snapshot' && action.snapshot) {
    await rollbackSnapshot(action.snapshot.id)
  }
}

function cancelPendingConfirm() {
  pendingConfirm.value = null
}

function canRestoreRule(rule: DebloatRuleItem): boolean {
  return rule.applied || rule.state === 'partial' || restorableRuleIds.value.has(rule.id)
}

onMounted(() => {
  void loadAll()
})
</script>

<template>
  <div class="relative flex h-full flex-col gap-2.5 overflow-hidden px-1 py-1">
    <!-- ═══ 顶部摘要条与快捷操作 ═══ -->
    <div class="shrink-0 space-y-2 rounded-lg border border-white/10 bg-white/[0.03] px-2.5 py-2">
      <div class="flex items-center justify-between gap-2">
        <div class="flex min-w-0 flex-wrap items-center gap-1.5 text-[11px]">
          <span class="text-foreground/85">
            已生效瘦身
            <span class="font-semibold tabular-nums text-success">{{ appliedCount }}</span>
            项
          </span>
          <span class="text-muted-foreground/40">·</span>
          <span :class="driftCount > 0 ? 'font-medium text-warning' : 'text-muted-foreground/75'">
            漂移
            <span class="font-semibold tabular-nums">{{ driftCount }}</span>
            项
          </span>
          <button
            v-if="driftCount > 0"
            type="button"
            class="ml-0.5 inline-flex items-center gap-0.5 rounded bg-warning/15 px-1.5 py-0.5 text-[10px] font-medium text-warning transition-colors hover:bg-warning/25 disabled:opacity-50"
            :disabled="busy"
            title="Windows 更新可能重置了部分配置，点击重新应用"
            @click="requestReapplyDrifted"
          >
            <AlertTriangle class="h-2.5 w-2.5" />
            重新应用
          </button>
        </div>

        <Button
          size="icon-sm"
          variant="ghost"
          title="刷新状态与漂移检测"
          aria-label="刷新状态与漂移检测"
          :disabled="loading || busy"
          @click="loadAll"
        >
          <RefreshCw class="h-3.5 w-3.5" :class="loading ? 'animate-spin' : ''" />
        </Button>
      </div>

      <div class="flex flex-wrap items-center gap-1.5">
        <Button
          size="sm"
          variant="soft"
          class="h-7 gap-1 px-2.5 text-[11px]"
          :disabled="busy || loading || safePendingRules.length === 0"
          @click="requestOneClickSafeAds"
        >
          <Loader2 v-if="busy && !busyRuleId" class="h-3 w-3 animate-spin" />
          <Sparkles v-else class="h-3 w-3" />
          <span>一键去广告</span>
          <span
            v-if="safePendingRules.length > 0"
            class="rounded-full bg-primary/20 px-1 text-[9px] tabular-nums"
          >{{ safePendingRules.length }}</span>
        </Button>

        <Button
          size="sm"
          variant="ghost"
          class="h-7 gap-1 border border-white/10 px-2.5 text-[11px] text-foreground/80 hover:text-foreground"
          :disabled="busy || loading || !latestActiveSnapshot"
          :title="latestActiveSnapshot
            ? `撤销「${latestActiveSnapshot.label}」（${formatSnapshotTime(latestActiveSnapshot.created_at)}）`
            : '暂无可撤销的优化快照'"
          @click="requestUndoLastSnapshot"
        >
          <Undo2 class="h-3 w-3" />
          <span>撤销上次优化</span>
        </Button>
      </div>
    </div>

    <!-- ═══ 三大分组视图切换条 ═══ -->
    <div
      class="grid shrink-0 grid-cols-3 gap-1 rounded-lg bg-white/[0.04] p-0.5"
      role="tablist"
      aria-label="瘦身与自启分组"
    >
      <button
        type="button"
        role="tab"
        :aria-selected="activeGroup === 'ads_telemetry'"
        class="rounded-md px-2 py-1 text-[11px] font-medium transition-colors"
        :class="activeGroup === 'ads_telemetry'
          ? 'bg-white/12 text-foreground shadow-sm'
          : 'text-muted-foreground hover:text-foreground/80'"
        @click="activeGroup = 'ads_telemetry'"
      >
        广告与遥测
        <span class="ml-0.5 text-[9px] tabular-nums opacity-65">{{ adsTelemetryCount }}</span>
      </button>
      <button
        type="button"
        role="tab"
        :aria-selected="activeGroup === 'ai_apps'"
        class="rounded-md px-2 py-1 text-[11px] font-medium transition-colors"
        :class="activeGroup === 'ai_apps'
          ? 'bg-white/12 text-foreground shadow-sm'
          : 'text-muted-foreground hover:text-foreground/80'"
        @click="activeGroup = 'ai_apps'"
      >
        AI 与预装组件
        <span class="ml-0.5 text-[9px] tabular-nums opacity-65">{{ aiAppsCount }}</span>
      </button>
      <button
        type="button"
        role="tab"
        :aria-selected="activeGroup === 'startup'"
        class="rounded-md px-2 py-1 text-[11px] font-medium transition-colors"
        :class="activeGroup === 'startup'
          ? 'bg-white/12 text-foreground shadow-sm'
          : 'text-muted-foreground hover:text-foreground/80'"
        @click="activeGroup = 'startup'"
      >
        自启与后台
      </button>
    </div>

    <!-- ═══ 分组 3：自启与后台（直接复用 StartupPanel.vue，完整保留原有开机启动管理） ═══ -->
    <div v-if="activeGroup === 'startup'" class="min-h-0 flex-1 overflow-hidden">
      <StartupPanel />
    </div>

    <!-- ═══ 分组 1 & 2：Win11 声明式瘦身规则列表 ═══ -->
    <div v-else class="scrollbar-none min-h-0 flex-1 space-y-4 overflow-y-auto pr-0.5">
      <div v-if="loading && rules.length === 0" class="flex h-32 items-center justify-center">
        <Loader2 class="h-4 w-4 animate-spin text-muted-foreground" />
      </div>

      <p v-else-if="loadFailed && rules.length === 0" class="py-4 text-center text-[11px] text-muted-foreground/70">
        瘦身规则加载失败，请点击右上角刷新重试
      </p>

      <template v-else>
        <!-- 分组 1：广告与遥测 -->
        <template v-if="activeGroup === 'ads_telemetry'">
          <section v-if="adsRules.length > 0" class="space-y-1.5">
            <h3 class="px-1 text-[10px] font-semibold tracking-wide text-muted-foreground/75">
              界面与推广广告（{{ adsRules.length }}）
            </h3>
            <div class="space-y-1">
              <div
                v-for="rule in adsRules"
                :key="rule.id"
                class="group flex items-start gap-2 rounded-md border border-transparent px-2 py-1.5 transition-colors hover:border-white/8 hover:bg-white/[0.03]"
                :class="rule.state === 'not_applicable' ? 'opacity-50' : ''"
              >
                <div class="min-w-0 flex-1 space-y-0.5">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="truncate text-[11px] font-medium text-foreground/90" :title="rule.description">
                      {{ rule.name }}
                    </span>
                    <span
                      class="rounded-full px-1.5 py-px text-[9px] font-semibold"
                      :class="rule.risk === 'safe'
                        ? 'bg-success/15 text-success'
                        : 'bg-warning/15 text-warning'"
                    >
                      {{ rule.risk === 'safe' ? 'Safe' : 'Confirm' }}
                    </span>
                    <span
                      v-if="rule.requires_admin"
                      class="inline-flex items-center text-warning/85"
                      title="需要管理员权限（执行时仅触发一次 UAC 授权）"
                    >
                      <ShieldAlert class="h-3 w-3" />
                    </span>
                    <span
                      v-if="driftMap[rule.id]"
                      class="rounded-full bg-warning/20 px-1.5 py-px text-[9px] font-medium text-warning"
                      :title="driftMap[rule.id].reason"
                    >已漂移</span>
                    <span
                      v-else-if="rule.state === 'partial'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? ''"
                    >部分生效</span>
                    <span
                      v-else-if="rule.state === 'not_applicable'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? '当前系统不适用'"
                    >不适用</span>
                  </div>
                  <p class="text-[10px] leading-relaxed text-muted-foreground/75">
                    {{ rule.impact_note }}
                  </p>
                </div>

                <div class="flex shrink-0 items-center gap-1.5 pt-0.5">
                  <button
                    v-if="canRestoreRule(rule)"
                    type="button"
                    class="flex h-5 w-5 items-center justify-center rounded text-muted-foreground/70 transition-colors hover:bg-white/10 hover:text-foreground disabled:opacity-40"
                    :disabled="busy"
                    title="还原此项至优化前状态"
                    :aria-label="`还原 ${rule.name}`"
                    @click="handleSingleRollback(rule)"
                  >
                    <RotateCcw class="h-3 w-3" />
                  </button>
                  <Switch
                    :checked="rule.applied"
                    :disabled="busy || rule.state === 'not_applicable'"
                    :title="rule.applied ? '关闭并还原此项' : '启用此瘦身规则'"
                    :aria-label="`${rule.applied ? '还原' : '应用'} ${rule.name}`"
                    @update:checked="(val) => handleRuleToggle(rule, val)"
                  />
                </div>
              </div>
            </div>
          </section>

          <section v-if="telemetryRules.length > 0" class="space-y-1.5">
            <h3 class="px-1 text-[10px] font-semibold tracking-wide text-muted-foreground/75">
              诊断与遥测（{{ telemetryRules.length }}）
            </h3>
            <div class="space-y-1">
              <div
                v-for="rule in telemetryRules"
                :key="rule.id"
                class="group flex items-start gap-2 rounded-md border border-transparent px-2 py-1.5 transition-colors hover:border-white/8 hover:bg-white/[0.03]"
                :class="rule.state === 'not_applicable' ? 'opacity-50' : ''"
              >
                <div class="min-w-0 flex-1 space-y-0.5">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="truncate text-[11px] font-medium text-foreground/90" :title="rule.description">
                      {{ rule.name }}
                    </span>
                    <span
                      class="rounded-full px-1.5 py-px text-[9px] font-semibold"
                      :class="rule.risk === 'safe'
                        ? 'bg-success/15 text-success'
                        : 'bg-warning/15 text-warning'"
                    >
                      {{ rule.risk === 'safe' ? 'Safe' : 'Confirm' }}
                    </span>
                    <span
                      v-if="rule.requires_admin"
                      class="inline-flex items-center text-warning/85"
                      title="需要管理员权限（执行时仅触发一次 UAC 授权）"
                    >
                      <ShieldAlert class="h-3 w-3" />
                    </span>
                    <span
                      v-if="driftMap[rule.id]"
                      class="rounded-full bg-warning/20 px-1.5 py-px text-[9px] font-medium text-warning"
                      :title="driftMap[rule.id].reason"
                    >已漂移</span>
                    <span
                      v-else-if="rule.state === 'partial'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? ''"
                    >部分生效</span>
                    <span
                      v-else-if="rule.state === 'not_applicable'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? '当前系统不适用'"
                    >不适用</span>
                  </div>
                  <p class="text-[10px] leading-relaxed text-muted-foreground/75">
                    {{ rule.impact_note }}
                  </p>
                </div>

                <div class="flex shrink-0 items-center gap-1.5 pt-0.5">
                  <button
                    v-if="canRestoreRule(rule)"
                    type="button"
                    class="flex h-5 w-5 items-center justify-center rounded text-muted-foreground/70 transition-colors hover:bg-white/10 hover:text-foreground disabled:opacity-40"
                    :disabled="busy"
                    title="还原此项至优化前状态"
                    :aria-label="`还原 ${rule.name}`"
                    @click="handleSingleRollback(rule)"
                  >
                    <RotateCcw class="h-3 w-3" />
                  </button>
                  <Switch
                    :checked="rule.applied"
                    :disabled="busy || rule.state === 'not_applicable'"
                    :title="rule.applied ? '关闭并还原此项' : '启用此瘦身规则'"
                    :aria-label="`${rule.applied ? '还原' : '应用'} ${rule.name}`"
                    @update:checked="(val) => handleRuleToggle(rule, val)"
                  />
                </div>
              </div>
            </div>
          </section>
        </template>

        <!-- 分组 2：AI 与预装组件 -->
        <template v-else-if="activeGroup === 'ai_apps'">
          <section v-if="aiRules.length > 0" class="space-y-1.5">
            <h3 class="px-1 text-[10px] font-semibold tracking-wide text-muted-foreground/75">
              AI 与后台覆盖层（{{ aiRules.length }}）
            </h3>
            <div class="space-y-1">
              <div
                v-for="rule in aiRules"
                :key="rule.id"
                class="group flex items-start gap-2 rounded-md border border-transparent px-2 py-1.5 transition-colors hover:border-white/8 hover:bg-white/[0.03]"
                :class="rule.state === 'not_applicable' ? 'opacity-50' : ''"
              >
                <div class="min-w-0 flex-1 space-y-0.5">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="truncate text-[11px] font-medium text-foreground/90" :title="rule.description">
                      {{ rule.name }}
                    </span>
                    <span
                      class="rounded-full px-1.5 py-px text-[9px] font-semibold"
                      :class="rule.risk === 'safe'
                        ? 'bg-success/15 text-success'
                        : 'bg-warning/15 text-warning'"
                    >
                      {{ rule.risk === 'safe' ? 'Safe' : 'Confirm' }}
                    </span>
                    <span
                      v-if="rule.requires_admin"
                      class="inline-flex items-center text-warning/85"
                      title="需要管理员权限（执行时仅触发一次 UAC 授权）"
                    >
                      <ShieldAlert class="h-3 w-3" />
                    </span>
                    <span
                      v-if="driftMap[rule.id]"
                      class="rounded-full bg-warning/20 px-1.5 py-px text-[9px] font-medium text-warning"
                      :title="driftMap[rule.id].reason"
                    >已漂移</span>
                    <span
                      v-else-if="rule.state === 'partial'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? ''"
                    >部分生效</span>
                    <span
                      v-else-if="rule.state === 'not_applicable'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? '当前系统不适用'"
                    >不适用</span>
                  </div>
                  <p class="text-[10px] leading-relaxed text-muted-foreground/75">
                    {{ rule.impact_note }}
                  </p>
                </div>

                <div class="flex shrink-0 items-center gap-1.5 pt-0.5">
                  <button
                    v-if="canRestoreRule(rule)"
                    type="button"
                    class="flex h-5 w-5 items-center justify-center rounded text-muted-foreground/70 transition-colors hover:bg-white/10 hover:text-foreground disabled:opacity-40"
                    :disabled="busy"
                    title="还原此项至优化前状态"
                    :aria-label="`还原 ${rule.name}`"
                    @click="handleSingleRollback(rule)"
                  >
                    <RotateCcw class="h-3 w-3" />
                  </button>
                  <Switch
                    :checked="rule.applied"
                    :disabled="busy || rule.state === 'not_applicable'"
                    :title="rule.applied ? '关闭并还原此项' : '启用此瘦身规则'"
                    :aria-label="`${rule.applied ? '还原' : '应用'} ${rule.name}`"
                    @update:checked="(val) => handleRuleToggle(rule, val)"
                  />
                </div>
              </div>
            </div>
          </section>

          <section v-if="preinstalledRules.length > 0" class="space-y-1.5">
            <h3 class="px-1 text-[10px] font-semibold tracking-wide text-muted-foreground/75">
              预装 UWP 应用（{{ preinstalledRules.length }}）
            </h3>
            <div class="space-y-1">
              <div
                v-for="rule in preinstalledRules"
                :key="rule.id"
                class="group flex items-start gap-2 rounded-md border border-transparent px-2 py-1.5 transition-colors hover:border-white/8 hover:bg-white/[0.03]"
                :class="rule.state === 'not_applicable' ? 'opacity-50' : ''"
              >
                <div class="min-w-0 flex-1 space-y-0.5">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="truncate text-[11px] font-medium text-foreground/90" :title="rule.description">
                      {{ rule.name }}
                    </span>
                    <span
                      class="rounded-full px-1.5 py-px text-[9px] font-semibold"
                      :class="rule.risk === 'safe'
                        ? 'bg-success/15 text-success'
                        : 'bg-warning/15 text-warning'"
                    >
                      {{ rule.risk === 'safe' ? 'Safe' : 'Confirm' }}
                    </span>
                    <span
                      v-if="rule.requires_admin"
                      class="inline-flex items-center text-warning/85"
                      title="需要管理员权限（执行时仅触发一次 UAC 授权）"
                    >
                      <ShieldAlert class="h-3 w-3" />
                    </span>
                    <span
                      v-if="driftMap[rule.id]"
                      class="rounded-full bg-warning/20 px-1.5 py-px text-[9px] font-medium text-warning"
                      :title="driftMap[rule.id].reason"
                    >已漂移</span>
                    <span
                      v-else-if="rule.state === 'not_applicable'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? '当前系统未安装或已卸载'"
                    >不适用</span>
                  </div>
                  <p class="text-[10px] leading-relaxed text-muted-foreground/75">
                    {{ rule.impact_note }}
                  </p>
                </div>

                <div class="flex shrink-0 items-center gap-1.5 pt-0.5">
                  <button
                    v-if="canRestoreRule(rule)"
                    type="button"
                    class="flex h-5 w-5 items-center justify-center rounded text-muted-foreground/70 transition-colors hover:bg-white/10 hover:text-foreground disabled:opacity-40"
                    :disabled="busy"
                    title="还原此项至优化前状态"
                    :aria-label="`还原 ${rule.name}`"
                    @click="handleSingleRollback(rule)"
                  >
                    <RotateCcw class="h-3 w-3" />
                  </button>
                  <Switch
                    :checked="rule.applied"
                    :disabled="busy || rule.state === 'not_applicable'"
                    :title="rule.applied ? '查看或尝试还原' : '卸载此预装应用'"
                    :aria-label="`${rule.applied ? '还原' : '卸载'} ${rule.name}`"
                    @update:checked="(val) => handleRuleToggle(rule, val)"
                  />
                </div>
              </div>
            </div>
          </section>
        </template>

        <!-- ═══ 历史操作快照折叠区 ═══ -->
        <section v-if="snapshots.length > 0" class="border-t border-white/8 pt-2">
          <button
            type="button"
            class="flex w-full items-center justify-between px-1 py-1 text-[10px] font-medium text-muted-foreground/80 transition-colors hover:text-foreground"
            @click="showSnapshotHistory = !showSnapshotHistory"
          >
            <span class="inline-flex items-center gap-1">
              <History class="h-3 w-3" />
              历史快照记录（{{ snapshots.length }}）
            </span>
            <ChevronDown v-if="showSnapshotHistory" class="h-3 w-3" />
            <ChevronRight v-else class="h-3 w-3" />
          </button>

          <div v-if="showSnapshotHistory" class="mt-1 space-y-1 pb-2">
            <div
              v-for="snap in snapshots.slice(0, 8)"
              :key="snap.id"
              class="flex items-center justify-between gap-2 rounded-md bg-white/[0.025] px-2 py-1.5 text-[10px]"
            >
              <div class="min-w-0 flex-1">
                <p class="truncate font-medium text-foreground/85">
                  {{ snap.label }}
                  <span
                    v-if="snap.rolled_back"
                    class="ml-1 rounded-full bg-white/10 px-1.5 py-px text-[9px] font-normal text-muted-foreground"
                  >已回滚</span>
                </p>
                <p class="text-[9px] text-muted-foreground/65 tabular-nums">
                  {{ formatSnapshotTime(snap.created_at) }} · {{ snap.rule_ids.length }} 项规则
                </p>
              </div>
              <Button
                v-if="!snap.rolled_back"
                size="sm"
                variant="ghost"
                class="h-6 px-2 text-[10px]"
                :disabled="busy"
                @click="requestRollbackSnapshot(snap)"
              >
                还原
              </Button>
            </div>
          </div>
        </section>
      </template>
    </div>

    <!-- ═══ Confirm 级规则 / 批量应用 / 快照回滚 确认弹窗 ═══ -->
    <Transition name="overlay">
      <div
        v-if="pendingConfirm"
        class="absolute inset-0 z-20 flex items-center justify-center bg-background/80 backdrop-blur-sm"
      >
        <div class="mx-4 w-full max-w-xs rounded-lg border bg-card p-4 shadow-lg">
          <h4 class="text-sm font-medium text-foreground">{{ pendingConfirm.title }}</h4>

          <!-- 批量/Confirm 应用规则清单 -->
          <div
            v-if="pendingConfirm.kind === 'apply' && pendingConfirm.rules"
            class="mt-2.5 max-h-36 space-y-1.5 overflow-y-auto pr-0.5"
          >
            <div
              v-for="r in pendingConfirm.rules"
              :key="r.id"
              class="rounded bg-white/[0.04] px-2 py-1 text-[10px]"
            >
              <div class="flex items-center gap-1.5">
                <span class="truncate font-medium text-foreground/90">{{ r.name }}</span>
                <span
                  class="shrink-0 rounded-full px-1.5 py-px text-[9px] font-semibold"
                  :class="r.risk === 'safe'
                    ? 'bg-success/15 text-success'
                    : 'bg-warning/15 text-warning'"
                >{{ r.risk === 'safe' ? 'Safe' : 'Confirm' }}</span>
              </div>
              <p class="mt-0.5 text-muted-foreground/75">{{ r.impact_note }}</p>
            </div>
          </div>

          <!-- 快照回滚详情 -->
          <p
            v-else-if="pendingConfirm.kind === 'rollback_snapshot' && pendingConfirm.snapshot"
            class="mt-2.5 text-[11px] leading-relaxed text-muted-foreground"
          >
            将把「<span class="font-medium text-foreground/90">{{ pendingConfirm.snapshot.label }}</span>」
            中的 <span class="font-medium text-foreground/90">{{ pendingConfirm.snapshot.rule_ids.length }}</span>
            项配置恢复到修改前的原始状态。
          </p>

          <!-- Confirm 风险提示 -->
          <div
            v-if="pendingHasConfirmRisk"
            class="mt-2.5 flex items-start gap-1.5 rounded bg-warning/10 px-2 py-1.5 text-[10px] text-warning"
          >
            <AlertCircle class="mt-0.5 h-3.5 w-3.5 shrink-0" />
            <span>包含 Confirm 进阶规则，将禁用部分系统功能或卸载预装组件（可还原或从商店重装）。</span>
          </div>

          <!-- UAC 提权提示 -->
          <div
            v-if="pendingRequiresAdmin"
            class="mt-2 flex items-start gap-1.5 rounded bg-primary/10 px-2 py-1.5 text-[10px] text-primary"
          >
            <ShieldAlert class="mt-0.5 h-3.5 w-3.5 shrink-0" />
            <span>包含需管理员权限的配置项，确认后仅会弹出一次系统 UAC 授权。</span>
          </div>

          <p
            v-if="pendingConfirm.kind === 'apply'"
            class="mt-2 text-[10px] text-muted-foreground/75"
          >
            修改前会自动保存原值快照，随时可一键撤销还原。
          </p>

          <div class="mt-4 flex justify-end gap-2">
            <Button variant="outline" size="sm" @click="cancelPendingConfirm">取消</Button>
            <Button
              :variant="pendingHasConfirmRisk ? 'default' : 'soft'"
              size="sm"
              @click="executePendingConfirm"
            >
              {{ pendingConfirm.confirmText }}
            </Button>
          </div>
        </div>
      </div>
    </Transition>

    <!-- ═══ 操作反馈 Toast ═══ -->
    <Toast
      :show="!!toastMsg"
      :message="toastMsg"
      :raw-error="toastVariant === 'error' ? rawError : ''"
      :variant="toastVariant"
      @close="clearToast"
    />
  </div>
</template>

<style scoped>
.overlay-enter-active,
.overlay-leave-active {
  transition: opacity 0.15s ease;
}
.overlay-enter-from,
.overlay-leave-to {
  opacity: 0;
}
</style>
