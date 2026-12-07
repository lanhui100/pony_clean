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
  Shield,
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
        title: `确认关闭「${rule.name}」`,
        confirmText: '确认执行',
        label: `关闭：${rule.name}`,
        rules: [rule],
      }
      return
    }
    void applyRules([rule.id], `关闭：${rule.name}`)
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
    title: '一键关闭系统广告',
    confirmText: `确认关闭 (${safePendingRules.value.length} 项)`,
    label: '一键关闭系统广告',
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
    title: '重新关闭系统推荐项',
    confirmText: `一键关闭 (${targetRules.length} 项)`,
    label: '重新关闭被系统重开的推荐项',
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
    title: '还原改动',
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
  <div class="relative flex h-full flex-col gap-2.5 overflow-hidden px-1 py-1.5">
    <!-- ═══ 顶部主卡：一键关闭系统广告 + 还原上次改动 ═══ -->
    <div
      class="shrink-0 space-y-2.5 rounded-2xl bg-white/[0.045] p-3.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
    >
      <div class="flex items-center justify-between gap-2">
        <div class="min-w-0">
          <p class="text-xs font-semibold text-foreground/95">
            已净化
            <span class="mx-0.5 text-sm font-bold tabular-nums text-success">{{ appliedCount }}</span>
            项系统设置
          </p>
          <p class="mt-0.5 text-[10px] text-muted-foreground/75">
            {{ safePendingRules.length > 0 ? `还有 ${safePendingRules.length} 项安全推荐可一键关闭` : '所有安全推荐项均已关闭' }}
          </p>
        </div>

        <button
          type="button"
          class="flex h-7 w-7 shrink-0 items-center justify-center rounded-xl text-muted-foreground/75 transition-colors hover:bg-white/[0.08] hover:text-foreground disabled:opacity-50"
          title="重新检查当前状态"
          aria-label="重新检查当前状态"
          :disabled="loading || busy"
          @click="loadAll"
        >
          <RefreshCw class="h-3.5 w-3.5" :class="loading ? 'animate-spin' : ''" />
        </button>
      </div>

      <!-- 系统更新重开提醒（取代工程化的「漂移 Y 项」） -->
      <button
        v-if="driftCount > 0"
        type="button"
        class="flex w-full items-center gap-2 rounded-xl bg-warning/15 px-3 py-2 text-left text-[11px] font-medium text-warning transition-colors hover:bg-warning/20 disabled:opacity-50"
        :disabled="busy"
        @click="requestReapplyDrifted"
      >
        <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
        <span class="min-w-0 flex-1">
          系统更新重新打开了 {{ driftCount }} 项推荐，点此一键关闭
        </span>
      </button>

      <!-- 核心操作按钮行 -->
      <div class="flex items-center gap-2">
        <button
          type="button"
          class="inline-flex h-8 flex-1 items-center justify-center gap-1.5 rounded-xl bg-primary px-3.5 text-xs font-semibold text-primary-foreground shadow-sm transition-all hover:bg-primary/90 active:scale-[0.98] disabled:opacity-45"
          :disabled="busy || loading || safePendingRules.length === 0"
          @click="requestOneClickSafeAds"
        >
          <Loader2 v-if="busy && !busyRuleId" class="h-3.5 w-3.5 animate-spin" />
          <Sparkles v-else class="h-3.5 w-3.5" />
          <span>一键关闭系统广告</span>
          <span
            v-if="safePendingRules.length > 0"
            class="rounded-full bg-primary-foreground/15 px-1.5 py-px text-[10px] font-semibold tabular-nums"
          >
            {{ safePendingRules.length }}
          </span>
        </button>

        <button
          type="button"
          class="inline-flex h-8 shrink-0 items-center justify-center gap-1 rounded-xl bg-white/[0.06] px-3 text-[11px] font-medium text-foreground/80 transition-colors hover:bg-white/[0.1] hover:text-foreground disabled:opacity-40"
          :disabled="busy || loading || !latestActiveSnapshot"
          :title="latestActiveSnapshot
            ? `还原「${latestActiveSnapshot.label}」（${formatSnapshotTime(latestActiveSnapshot.created_at)}）`
            : '暂无可还原的改动记录'"
          @click="requestUndoLastSnapshot"
        >
          <Undo2 class="h-3 w-3" />
          <span>还原上次改动</span>
        </button>
      </div>
    </div>

    <!-- ═══ 三大分组切换条：广告与打扰 / AI 与预装软件 / 开机自启 ═══ -->
    <div
      class="grid shrink-0 grid-cols-3 gap-1 rounded-xl bg-white/[0.045] p-1 shadow-[inset_0_1px_0_rgba(255,255,255,0.05)]"
      role="tablist"
      aria-label="系统净化分组"
    >
      <button
        type="button"
        role="tab"
        :aria-selected="activeGroup === 'ads_telemetry'"
        class="rounded-lg px-2 py-1.5 text-[11px] font-medium transition-all"
        :class="activeGroup === 'ads_telemetry'
          ? 'bg-white/[0.12] text-foreground shadow-[inset_0_1px_0_rgba(255,255,255,0.08)]'
          : 'text-muted-foreground hover:text-foreground/85'"
        @click="activeGroup = 'ads_telemetry'"
      >
        广告与打扰
        <span class="ml-0.5 text-[9px] tabular-nums opacity-65">{{ adsTelemetryCount }}</span>
      </button>
      <button
        type="button"
        role="tab"
        :aria-selected="activeGroup === 'ai_apps'"
        class="rounded-lg px-2 py-1.5 text-[11px] font-medium transition-all"
        :class="activeGroup === 'ai_apps'
          ? 'bg-white/[0.12] text-foreground shadow-[inset_0_1px_0_rgba(255,255,255,0.08)]'
          : 'text-muted-foreground hover:text-foreground/85'"
        @click="activeGroup = 'ai_apps'"
      >
        AI 与预装软件
        <span class="ml-0.5 text-[9px] tabular-nums opacity-65">{{ aiAppsCount }}</span>
      </button>
      <button
        type="button"
        role="tab"
        :aria-selected="activeGroup === 'startup'"
        class="rounded-lg px-2 py-1.5 text-[11px] font-medium transition-all"
        :class="activeGroup === 'startup'
          ? 'bg-white/[0.12] text-foreground shadow-[inset_0_1px_0_rgba(255,255,255,0.08)]'
          : 'text-muted-foreground hover:text-foreground/85'"
        @click="activeGroup = 'startup'"
      >
        开机自启
      </button>
    </div>

    <!-- ═══ 分组 3：开机自启（复用 StartupPanel.vue） ═══ -->
    <div v-if="activeGroup === 'startup'" class="min-h-0 flex-1 overflow-hidden">
      <StartupPanel />
    </div>

    <!-- ═══ 分组 1 & 2：柔和无边框规则卡片列表 ═══ -->
    <div v-else class="scrollbar-none min-h-0 flex-1 space-y-4 overflow-y-auto pr-0.5">
      <div v-if="loading && rules.length === 0" class="flex h-32 items-center justify-center">
        <Loader2 class="h-4 w-4 animate-spin text-muted-foreground" />
      </div>

      <p v-else-if="loadFailed && rules.length === 0" class="py-6 text-center text-xs text-muted-foreground/75">
        加载失败，请点击右上角刷新重试
      </p>

      <template v-else>
        <!-- 分组 1：广告与打扰 -->
        <template v-if="activeGroup === 'ads_telemetry'">
          <section v-if="adsRules.length > 0" class="space-y-1.5">
            <h3 class="px-1 text-[11px] font-medium text-muted-foreground/80">
              系统广告与推广
            </h3>
            <div class="space-y-1.5">
              <div
                v-for="rule in adsRules"
                :key="rule.id"
                class="group flex items-start gap-2.5 rounded-xl bg-white/[0.045] px-3 py-2.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] transition-colors hover:bg-white/[0.075]"
                :class="rule.state === 'not_applicable' ? 'opacity-50' : ''"
              >
                <div class="min-w-0 flex-1 space-y-1">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="truncate text-xs font-medium text-foreground/95" :title="rule.description">
                      {{ rule.name }}
                    </span>
                    <span
                      v-if="rule.requires_admin"
                      class="inline-flex items-center gap-0.5 rounded-full bg-white/[0.07] px-1.5 py-px text-[9px] text-muted-foreground/90"
                      title="修改此项时会弹出一次系统授权确认"
                    >
                      <Shield class="h-2.5 w-2.5" />
                      需系统授权
                    </span>
                    <span
                      v-if="driftMap[rule.id]"
                      class="rounded-full bg-warning/20 px-1.5 py-px text-[9px] font-medium text-warning"
                      :title="driftMap[rule.id].reason"
                    >
                      已被系统重开
                    </span>
                    <span
                      v-else-if="rule.state === 'partial'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? ''"
                    >
                      部分生效
                    </span>
                    <span
                      v-else-if="rule.state === 'not_applicable'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? '当前系统不适用'"
                    >
                      当前系统不适用
                    </span>
                  </div>
                  <p class="text-[11px] leading-relaxed text-muted-foreground/75">
                    {{ rule.impact_note }}
                  </p>
                </div>

                <div class="flex shrink-0 items-center gap-1.5 pt-0.5">
                  <button
                    v-if="canRestoreRule(rule)"
                    type="button"
                    class="flex h-5 w-5 items-center justify-center rounded-md text-muted-foreground/70 opacity-0 transition-all hover:bg-white/10 hover:text-foreground group-hover:opacity-100 disabled:opacity-40"
                    :disabled="busy"
                    title="还原此项"
                    :aria-label="`还原 ${rule.name}`"
                    @click="handleSingleRollback(rule)"
                  >
                    <RotateCcw class="h-3 w-3" />
                  </button>
                  <Switch
                    :checked="rule.applied"
                    :disabled="busy || rule.state === 'not_applicable'"
                    :title="rule.applied ? '点击恢复默认' : '点击关闭此打扰'"
                    :aria-label="`${rule.applied ? '还原' : '关闭'} ${rule.name}`"
                    @update:checked="(val) => handleRuleToggle(rule, val)"
                  />
                </div>
              </div>
            </div>
          </section>

          <section v-if="telemetryRules.length > 0" class="space-y-1.5">
            <h3 class="px-1 text-[11px] font-medium text-muted-foreground/80">
              数据收集与体验推荐
            </h3>
            <div class="space-y-1.5">
              <div
                v-for="rule in telemetryRules"
                :key="rule.id"
                class="group flex items-start gap-2.5 rounded-xl bg-white/[0.045] px-3 py-2.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] transition-colors hover:bg-white/[0.075]"
                :class="rule.state === 'not_applicable' ? 'opacity-50' : ''"
              >
                <div class="min-w-0 flex-1 space-y-1">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="truncate text-xs font-medium text-foreground/95" :title="rule.description">
                      {{ rule.name }}
                    </span>
                    <span
                      v-if="rule.requires_admin"
                      class="inline-flex items-center gap-0.5 rounded-full bg-white/[0.07] px-1.5 py-px text-[9px] text-muted-foreground/90"
                      title="修改此项时会弹出一次系统授权确认"
                    >
                      <Shield class="h-2.5 w-2.5" />
                      需系统授权
                    </span>
                    <span
                      v-if="driftMap[rule.id]"
                      class="rounded-full bg-warning/20 px-1.5 py-px text-[9px] font-medium text-warning"
                      :title="driftMap[rule.id].reason"
                    >
                      已被系统重开
                    </span>
                    <span
                      v-else-if="rule.state === 'partial'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? ''"
                    >
                      部分生效
                    </span>
                    <span
                      v-else-if="rule.state === 'not_applicable'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? '当前系统不适用'"
                    >
                      当前系统不适用
                    </span>
                  </div>
                  <p class="text-[11px] leading-relaxed text-muted-foreground/75">
                    {{ rule.impact_note }}
                  </p>
                </div>

                <div class="flex shrink-0 items-center gap-1.5 pt-0.5">
                  <button
                    v-if="canRestoreRule(rule)"
                    type="button"
                    class="flex h-5 w-5 items-center justify-center rounded-md text-muted-foreground/70 opacity-0 transition-all hover:bg-white/10 hover:text-foreground group-hover:opacity-100 disabled:opacity-40"
                    :disabled="busy"
                    title="还原此项"
                    :aria-label="`还原 ${rule.name}`"
                    @click="handleSingleRollback(rule)"
                  >
                    <RotateCcw class="h-3 w-3" />
                  </button>
                  <Switch
                    :checked="rule.applied"
                    :disabled="busy || rule.state === 'not_applicable'"
                    :title="rule.applied ? '点击恢复默认' : '点击关闭此项'"
                    :aria-label="`${rule.applied ? '还原' : '关闭'} ${rule.name}`"
                    @update:checked="(val) => handleRuleToggle(rule, val)"
                  />
                </div>
              </div>
            </div>
          </section>
        </template>

        <!-- 分组 2：AI 与预装软件 -->
        <template v-else-if="activeGroup === 'ai_apps'">
          <section v-if="aiRules.length > 0" class="space-y-1.5">
            <h3 class="px-1 text-[11px] font-medium text-muted-foreground/80">
              系统 AI 与后台功能
            </h3>
            <div class="space-y-1.5">
              <div
                v-for="rule in aiRules"
                :key="rule.id"
                class="group flex items-start gap-2.5 rounded-xl bg-white/[0.045] px-3 py-2.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] transition-colors hover:bg-white/[0.075]"
                :class="rule.state === 'not_applicable' ? 'opacity-50' : ''"
              >
                <div class="min-w-0 flex-1 space-y-1">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="truncate text-xs font-medium text-foreground/95" :title="rule.description">
                      {{ rule.name }}
                    </span>
                    <span
                      v-if="rule.requires_admin"
                      class="inline-flex items-center gap-0.5 rounded-full bg-white/[0.07] px-1.5 py-px text-[9px] text-muted-foreground/90"
                      title="修改此项时会弹出一次系统授权确认"
                    >
                      <Shield class="h-2.5 w-2.5" />
                      需系统授权
                    </span>
                    <span
                      v-if="driftMap[rule.id]"
                      class="rounded-full bg-warning/20 px-1.5 py-px text-[9px] font-medium text-warning"
                      :title="driftMap[rule.id].reason"
                    >
                      已被系统重开
                    </span>
                    <span
                      v-else-if="rule.state === 'partial'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? ''"
                    >
                      部分生效
                    </span>
                    <span
                      v-else-if="rule.state === 'not_applicable'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? '当前系统不适用'"
                    >
                      当前系统不适用
                    </span>
                  </div>
                  <p class="text-[11px] leading-relaxed text-muted-foreground/75">
                    {{ rule.impact_note }}
                  </p>
                </div>

                <div class="flex shrink-0 items-center gap-1.5 pt-0.5">
                  <button
                    v-if="canRestoreRule(rule)"
                    type="button"
                    class="flex h-5 w-5 items-center justify-center rounded-md text-muted-foreground/70 opacity-0 transition-all hover:bg-white/10 hover:text-foreground group-hover:opacity-100 disabled:opacity-40"
                    :disabled="busy"
                    title="还原此项"
                    :aria-label="`还原 ${rule.name}`"
                    @click="handleSingleRollback(rule)"
                  >
                    <RotateCcw class="h-3 w-3" />
                  </button>
                  <Switch
                    :checked="rule.applied"
                    :disabled="busy || rule.state === 'not_applicable'"
                    :title="rule.applied ? '点击恢复默认' : '点击关闭此项'"
                    :aria-label="`${rule.applied ? '还原' : '关闭'} ${rule.name}`"
                    @update:checked="(val) => handleRuleToggle(rule, val)"
                  />
                </div>
              </div>
            </div>
          </section>

          <section v-if="preinstalledRules.length > 0" class="space-y-1.5">
            <h3 class="px-1 text-[11px] font-medium text-muted-foreground/80">
              系统预装软件
            </h3>
            <div class="space-y-1.5">
              <div
                v-for="rule in preinstalledRules"
                :key="rule.id"
                class="group flex items-start gap-2.5 rounded-xl bg-white/[0.045] px-3 py-2.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] transition-colors hover:bg-white/[0.075]"
                :class="rule.state === 'not_applicable' ? 'opacity-50' : ''"
              >
                <div class="min-w-0 flex-1 space-y-1">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="truncate text-xs font-medium text-foreground/95" :title="rule.description">
                      {{ rule.name }}
                    </span>
                    <span
                      v-if="rule.requires_admin"
                      class="inline-flex items-center gap-0.5 rounded-full bg-white/[0.07] px-1.5 py-px text-[9px] text-muted-foreground/90"
                      title="修改此项时会弹出一次系统授权确认"
                    >
                      <Shield class="h-2.5 w-2.5" />
                      需系统授权
                    </span>
                    <span
                      v-if="driftMap[rule.id]"
                      class="rounded-full bg-warning/20 px-1.5 py-px text-[9px] font-medium text-warning"
                      :title="driftMap[rule.id].reason"
                    >
                      已被系统重开
                    </span>
                    <span
                      v-else-if="rule.state === 'not_applicable'"
                      class="rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                      :title="rule.detail ?? '当前系统未安装或已移除'"
                    >
                      未安装
                    </span>
                  </div>
                  <p class="text-[11px] leading-relaxed text-muted-foreground/75">
                    {{ rule.impact_note }}
                  </p>
                </div>

                <div class="flex shrink-0 items-center gap-1.5 pt-0.5">
                  <button
                    v-if="canRestoreRule(rule)"
                    type="button"
                    class="flex h-5 w-5 items-center justify-center rounded-md text-muted-foreground/70 opacity-0 transition-all hover:bg-white/10 hover:text-foreground group-hover:opacity-100 disabled:opacity-40"
                    :disabled="busy"
                    title="还原此项"
                    :aria-label="`还原 ${rule.name}`"
                    @click="handleSingleRollback(rule)"
                  >
                    <RotateCcw class="h-3 w-3" />
                  </button>
                  <Switch
                    :checked="rule.applied"
                    :disabled="busy || rule.state === 'not_applicable'"
                    :title="rule.applied ? '点击还原' : '点击移除此预装软件'"
                    :aria-label="`${rule.applied ? '还原' : '移除'} ${rule.name}`"
                    @update:checked="(val) => handleRuleToggle(rule, val)"
                  />
                </div>
              </div>
            </div>
          </section>
        </template>

        <!-- ═══ 底部可折叠：查看还原记录 ═══ -->
        <section
          v-if="snapshots.length > 0"
          class="rounded-2xl bg-white/[0.035] px-3 py-2 shadow-[inset_0_1px_0_rgba(255,255,255,0.05)]"
        >
          <button
            type="button"
            class="flex w-full items-center justify-between py-0.5 text-[11px] font-medium text-muted-foreground/85 transition-colors hover:text-foreground"
            @click="showSnapshotHistory = !showSnapshotHistory"
          >
            <span class="inline-flex items-center gap-1.5">
              <History class="h-3.5 w-3.5" />
              查看还原记录（{{ snapshots.length }}）
            </span>
            <ChevronDown v-if="showSnapshotHistory" class="h-3.5 w-3.5" />
            <ChevronRight v-else class="h-3.5 w-3.5" />
          </button>

          <div v-if="showSnapshotHistory" class="mt-2 space-y-1.5 pb-1">
            <div
              v-for="snap in snapshots.slice(0, 8)"
              :key="snap.id"
              class="flex items-center justify-between gap-2 rounded-xl bg-white/[0.045] px-2.5 py-2 text-[11px]"
            >
              <div class="min-w-0 flex-1">
                <p class="truncate font-medium text-foreground/90">
                  {{ snap.label }}
                  <span
                    v-if="snap.rolled_back"
                    class="ml-1.5 rounded-full bg-white/10 px-1.5 py-px text-[9px] font-normal text-muted-foreground"
                  >
                    已还原
                  </span>
                </p>
                <p class="mt-0.5 text-[10px] tabular-nums text-muted-foreground/65">
                  {{ formatSnapshotTime(snap.created_at) }} · {{ snap.rule_ids.length }} 项设置
                </p>
              </div>
              <Button
                v-if="!snap.rolled_back"
                size="sm"
                variant="ghost"
                class="h-6 rounded-lg bg-white/[0.06] px-2.5 text-[10px] hover:bg-white/[0.12]"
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

    <!-- ═══ 柔和确认弹窗 ═══ -->
    <Transition name="overlay">
      <div
        v-if="pendingConfirm"
        class="absolute inset-0 z-20 flex items-center justify-center bg-background/80 backdrop-blur-md"
      >
        <div
          class="mx-4 w-full max-w-xs rounded-2xl bg-[hsl(30_11%_13%/0.96)] p-4 shadow-2xl shadow-black/50 ring-1 ring-white/[0.08]"
        >
          <h4 class="text-sm font-semibold text-foreground">{{ pendingConfirm.title }}</h4>

          <!-- 待应用设置清单 -->
          <div
            v-if="pendingConfirm.kind === 'apply' && pendingConfirm.rules"
            class="scrollbar-none mt-3 max-h-36 space-y-1.5 overflow-y-auto pr-0.5"
          >
            <div
              v-for="r in pendingConfirm.rules"
              :key="r.id"
              class="rounded-xl bg-white/[0.05] px-2.5 py-1.5 text-[11px]"
            >
              <div class="flex items-center gap-1.5">
                <span class="truncate font-medium text-foreground/95">{{ r.name }}</span>
                <span
                  v-if="r.requires_admin"
                  class="shrink-0 inline-flex items-center gap-0.5 rounded-full bg-white/[0.08] px-1.5 py-px text-[9px] text-muted-foreground"
                >
                  <Shield class="h-2.5 w-2.5" />
                  需授权
                </span>
              </div>
              <p class="mt-0.5 text-[10px] text-muted-foreground/75">{{ r.impact_note }}</p>
            </div>
          </div>

          <!-- 还原记录详情 -->
          <p
            v-else-if="pendingConfirm.kind === 'rollback_snapshot' && pendingConfirm.snapshot"
            class="mt-3 text-xs leading-relaxed text-muted-foreground"
          >
            将把「<span class="font-medium text-foreground/95">{{ pendingConfirm.snapshot.label }}</span>」
            中的 <span class="font-medium text-foreground/95">{{ pendingConfirm.snapshot.rule_ids.length }}</span>
            项设置恢复到修改前的状态。
          </p>

          <!-- 进阶项提示 -->
          <div
            v-if="pendingHasConfirmRisk"
            class="mt-2.5 flex items-start gap-1.5 rounded-xl bg-warning/12 px-2.5 py-2 text-[10px] text-warning"
          >
            <AlertCircle class="mt-0.5 h-3.5 w-3.5 shrink-0" />
            <span>此操作会关闭部分系统功能或移除预装软件，后续随时可还原或从应用商店重新安装。</span>
          </div>

          <!-- 系统授权提示 -->
          <div
            v-if="pendingRequiresAdmin"
            class="mt-2 flex items-start gap-1.5 rounded-xl bg-primary/10 px-2.5 py-2 text-[10px] text-primary"
          >
            <Shield class="mt-0.5 h-3.5 w-3.5 shrink-0" />
            <span>部分选项需要系统管理员授权，确认后仅会弹出一次系统确认窗口。</span>
          </div>

          <p
            v-if="pendingConfirm.kind === 'apply'"
            class="mt-2.5 text-[10px] text-muted-foreground/75"
          >
            改动前会自动备份原设置，随时可一键还原。
          </p>

          <div class="mt-4 flex justify-end gap-2">
            <Button variant="ghost" size="sm" class="h-8 rounded-xl bg-white/[0.06] px-3 text-xs" @click="cancelPendingConfirm">
              取消
            </Button>
            <Button
              variant="default"
              size="sm"
              class="h-8 rounded-xl px-3.5 text-xs"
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
