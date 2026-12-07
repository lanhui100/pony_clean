import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { computed, ref } from 'vue'
import { humanizeInvokeError } from '../lib/humanizeError'

/** 瘦身规则风险等级（与后端 DebloatRisk serde 对齐） */
export type DebloatRisk = 'safe' | 'confirm' | 'forbidden'

/** 瘦身规则分类（与后端 DebloatCategory serde 对齐） */
export type DebloatCategory =
  | 'ads_and_suggestions'
  | 'telemetry'
  | 'ai_and_background'
  | 'preinstalled_apps'

/** 规则所需权限作用域 */
export type PrivilegeScope = 'user_scope' | 'admin_scope'

/** 规则在当前系统上的检测状态 */
export type RuleApplyState = 'applied' | 'not_applied' | 'partial' | 'not_applicable' | 'error'

/** 规则定义 + 实时检测状态聚合视图（与后端 DebloatRuleItem 对齐） */
export interface DebloatRuleItem {
  id: string
  name: string
  description: string
  impact_note: string
  category: DebloatCategory
  risk: DebloatRisk
  scope: PrivilegeScope
  requires_admin: boolean
  min_os_build?: number | null
  max_os_build?: number | null
  applied: boolean
  state: RuleApplyState
  detail?: string | null
}

/** 单条规则执行结果 */
export interface RuleExecutionOutcome {
  rule_id: string
  success: boolean
  skipped: boolean
  message: string
}

/** 批量应用报告 */
export interface ApplyReport {
  snapshot_id?: string | null
  snapshot_ids?: string[]
  applied_count: number
  skipped_count: number
  failed_count: number
  outcomes: RuleExecutionOutcome[]
}

/** 快照/单条回滚报告 */
export interface RollbackReport {
  snapshot_id?: string | null
  restored_count: number
  skipped_count: number
  failed_count: number
  outcomes: RuleExecutionOutcome[]
}

/** 单条规则的操作前快照条目 */
export interface SnapshotEntry {
  rule_id: string
  rule_name: string
  captured_at: string
  targets: unknown[]
}

/** 一次批量瘦身操作的持久化快照记录 */
export interface DebloatSnapshot {
  id: string
  created_at: string
  label: string
  rule_ids: string[]
  entries: SnapshotEntry[]
  rolled_back: boolean
  rolled_back_at?: string | null
}

/** 漂移检测发现的被系统更新或外部修改重置的规则项 */
export interface DriftItem {
  rule_id: string
  rule_name: string
  category: DebloatCategory
  risk: DebloatRisk
  requires_admin: boolean
  expected_applied: boolean
  current_state: RuleApplyState
  reason: string
}

const DESIRED_STORAGE_KEY = 'ponyclean.debloat.desired_rule_ids'

function loadDesiredRuleIds(): string[] {
  try {
    const raw = localStorage.getItem(DESIRED_STORAGE_KEY)
    if (!raw) return []
    const parsed = JSON.parse(raw)
    return Array.isArray(parsed) ? parsed.filter((x): x is string => typeof x === 'string') : []
  } catch {
    return []
  }
}

function saveDesiredRuleIds(ids: string[]) {
  try {
    localStorage.setItem(DESIRED_STORAGE_KEY, JSON.stringify(ids))
  } catch {
    // 忽略受限环境下的存储异常
  }
}

function errText(e: unknown): string {
  return typeof e === 'string' ? e : e instanceof Error ? e.message : String(e ?? '')
}

/* ═══════════ 模块级单例状态（切 Tab 不丢失状态与监听） ═══════════ */
const rules = ref<DebloatRuleItem[]>([])
const snapshots = ref<DebloatSnapshot[]>([])
const driftItems = ref<DriftItem[]>([])
const desiredRuleIds = ref<string[]>(loadDesiredRuleIds())

const loading = ref(false)
const loadFailed = ref(false)
const busy = ref(false)
const busyRuleId = ref<string | null>(null)

const toastMsg = ref('')
const toastVariant = ref<'success' | 'error'>('success')
const rawError = ref('')

let driftListenerRegistered = false

function ensureDriftListener() {
  if (driftListenerRegistered) return
  driftListenerRegistered = true
  void listen<DriftItem[]>('debloat-drift-detected', (event) => {
    if (Array.isArray(event.payload)) {
      driftItems.value = event.payload
    }
  }).catch(() => {
    driftListenerRegistered = false
  })
}

function showSuccess(message: string) {
  toastVariant.value = 'success'
  rawError.value = ''
  toastMsg.value = `✓ ${message}`
}

function showError(message: string, raw: string) {
  toastVariant.value = 'error'
  rawError.value = raw
  toastMsg.value = `✗ ${message}`
}

function clearToast() {
  toastMsg.value = ''
  rawError.value = ''
}

function addDesiredRules(ids: string[]) {
  const next = new Set(desiredRuleIds.value)
  for (const id of ids) next.add(id)
  desiredRuleIds.value = Array.from(next)
  saveDesiredRuleIds(desiredRuleIds.value)
}

function removeDesiredRules(ids: string[]) {
  const toRemove = new Set(ids)
  desiredRuleIds.value = desiredRuleIds.value.filter((id) => !toRemove.has(id))
  saveDesiredRuleIds(desiredRuleIds.value)
}

export function useDebloat() {
  ensureDriftListener()

  const appliedCount = computed(() => rules.value.filter((r) => r.applied).length)
  const driftCount = computed(() => driftItems.value.length)

  const driftMap = computed<Record<string, DriftItem>>(() => {
    const map: Record<string, DriftItem> = {}
    for (const item of driftItems.value) {
      map[item.rule_id] = item
    }
    return map
  })

  /** 尚未生效且当前系统适用的 Safe 级规则（用于「一键去广告」） */
  const safePendingRules = computed(() =>
    rules.value.filter(
      (r) => r.risk === 'safe' && !r.applied && r.state !== 'not_applicable',
    ),
  )

  /** 最近一次未回滚的批次快照（用于「撤销上次优化」） */
  const latestActiveSnapshot = computed<DebloatSnapshot | null>(
    () => snapshots.value.find((s) => !s.rolled_back) ?? null,
  )

  /** 拥有未回滚快照记录的规则 ID 集合（用于展示单条还原能力） */
  const restorableRuleIds = computed<Set<string>>(() => {
    const set = new Set<string>()
    for (const snap of snapshots.value) {
      if (snap.rolled_back) continue
      for (const entry of snap.entries) {
        set.add(entry.rule_id)
      }
    }
    return set
  })

  /** 分组 1：广告与遥测 */
  const adsRules = computed(() =>
    rules.value.filter((r) => r.category === 'ads_and_suggestions'),
  )
  const telemetryRules = computed(() =>
    rules.value.filter((r) => r.category === 'telemetry'),
  )

  /** 分组 2：AI 与预装组件 */
  const aiRules = computed(() =>
    rules.value.filter((r) => r.category === 'ai_and_background'),
  )
  const preinstalledRules = computed(() =>
    rules.value.filter((r) => r.category === 'preinstalled_apps'),
  )

  async function refreshDrift() {
    if (desiredRuleIds.value.length === 0) {
      driftItems.value = []
      return
    }
    try {
      driftItems.value = await invoke<DriftItem[]>('check_debloat_drift', {
        desiredRuleIds: desiredRuleIds.value,
      })
    } catch {
      // 漂移检测失败不阻断主列表展示
    }
  }

  async function loadAll() {
    loading.value = true
    loadFailed.value = false
    try {
      const [ruleList, snapList] = await Promise.all([
        invoke<DebloatRuleItem[]>('list_debloat_rules'),
        invoke<DebloatSnapshot[]>('list_debloat_snapshots'),
      ])
      rules.value = ruleList
      snapshots.value = snapList

      // 首次初始化时若本地尚未记录期望规则，但存在未回滚快照，则自动同步期望集合
      if (desiredRuleIds.value.length === 0 && snapList.length > 0) {
        const activeIds: string[] = []
        for (const s of snapList) {
          if (!s.rolled_back) {
            activeIds.push(...s.rule_ids)
          }
        }
        if (activeIds.length > 0) {
          addDesiredRules(activeIds)
        }
      }

      await refreshDrift()
    } catch (e) {
      const raw = errText(e)
      loadFailed.value = true
      showError(`加载瘦身规则失败：${humanizeInvokeError(raw)}`, raw)
    } finally {
      loading.value = false
    }
  }

  async function applyRules(ruleIds: string[], label?: string): Promise<ApplyReport | null> {
    if (busy.value || ruleIds.length === 0) return null
    busy.value = true
    busyRuleId.value = ruleIds.length === 1 ? ruleIds[0] : null
    clearToast()

    try {
      const report = await invoke<ApplyReport>('apply_debloat_rules', {
        ruleIds,
        label: label ?? null,
      })

      const succeededIds = report.outcomes
        .filter((o) => o.success)
        .map((o) => o.rule_id)
      if (succeededIds.length > 0) {
        addDesiredRules(succeededIds)
      }

      await loadAll()

      if (report.failed_count > 0) {
        const firstErr =
          report.outcomes.find((o) => !o.success)?.message ?? '部分规则执行失败'
        showError(
          `已生效 ${report.applied_count} 项，失败 ${report.failed_count} 项：${humanizeInvokeError(firstErr)}`,
          firstErr,
        )
      } else if (report.applied_count > 0) {
        showSuccess(`已生效 ${report.applied_count} 项瘦身优化（已保存还原快照）`)
      } else {
        showSuccess('所选规则均已生效或当前系统不适用，无需重复修改')
      }

      return report
    } catch (e) {
      const raw = errText(e)
      showError(humanizeInvokeError(raw), raw)
      return null
    } finally {
      busy.value = false
      busyRuleId.value = null
    }
  }

  async function rollbackRule(ruleId: string): Promise<RollbackReport | null> {
    if (busy.value) return null
    busy.value = true
    busyRuleId.value = ruleId
    clearToast()

    try {
      const report = await invoke<RollbackReport>('rollback_debloat_rule', { ruleId })
      if (report.failed_count === 0) {
        removeDesiredRules([ruleId])
      }

      await loadAll()

      if (report.failed_count > 0) {
        const firstErr = report.outcomes.find((o) => !o.success)?.message ?? '还原失败'
        showError(`还原失败：${humanizeInvokeError(firstErr)}`, firstErr)
      } else {
        showSuccess('已将该规则还原至优化前状态')
      }

      return report
    } catch (e) {
      const raw = errText(e)
      showError(humanizeInvokeError(raw), raw)
      return null
    } finally {
      busy.value = false
      busyRuleId.value = null
    }
  }

  async function rollbackSnapshot(snapshotId: string): Promise<RollbackReport | null> {
    if (busy.value) return null
    busy.value = true
    busyRuleId.value = null
    clearToast()

    try {
      const targetSnap = snapshots.value.find((s) => s.id === snapshotId)
      const report = await invoke<RollbackReport>('rollback_debloat_snapshot', {
        snapshotId,
      })

      if (report.failed_count === 0 && targetSnap) {
        removeDesiredRules(targetSnap.rule_ids)
      }

      await loadAll()

      if (report.failed_count > 0) {
        const firstErr = report.outcomes.find((o) => !o.success)?.message ?? '部分项还原失败'
        showError(
          `已还原 ${report.restored_count} 项，失败 ${report.failed_count} 项：${humanizeInvokeError(firstErr)}`,
          firstErr,
        )
      } else {
        showSuccess(`已撤销批次优化，成功还原 ${report.restored_count} 项配置`)
      }

      return report
    } catch (e) {
      const raw = errText(e)
      showError(humanizeInvokeError(raw), raw)
      return null
    } finally {
      busy.value = false
      busyRuleId.value = null
    }
  }

  async function undoLastOptimization(): Promise<RollbackReport | null> {
    const snap = latestActiveSnapshot.value
    if (!snap) return null
    return rollbackSnapshot(snap.id)
  }

  async function reapplyDrifted(): Promise<ApplyReport | null> {
    const ids = driftItems.value.map((d) => d.rule_id)
    if (ids.length === 0) return null
    return applyRules(ids, '漂移项一键重新应用')
  }

  return {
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
    refreshDrift,
    applyRules,
    rollbackRule,
    rollbackSnapshot,
    undoLastOptimization,
    reapplyDrifted,
    clearToast,
  }
}
