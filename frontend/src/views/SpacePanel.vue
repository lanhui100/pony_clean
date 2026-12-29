<script setup lang="ts">
import SpaceConfirmDialogs from '../components/SpaceConfirmDialogs.vue'
import { formatBytes, fmtDate, fileName, truncatePath } from '../lib/format'
import { ref, computed, watch, onMounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import {
  ScanSearch, RefreshCw, X, Check, ChevronRight, Loader2, Trash2, TriangleAlert, Zap,
} from 'lucide-vue-next'
import { Button } from '../components/ui/button'
import { Checkbox } from '../components/ui/checkbox'
import { ScrollArea } from '../components/ui/scroll-area'
import { Toast } from '../components/ui/toast'
import {
  Collapsible, CollapsibleTrigger, CollapsibleContent,
} from '../components/ui/collapsible'
import { useCleaner, type CleanItem } from '../composables/useCleaner'
import { useDisk, type LargeFile } from '../composables/useDisk'
import { useMonitor } from '../composables/useMonitor'
import { humanizeErrors } from '../lib/humanizeError'
import type { SystemFootprintSummary } from '../types/ipc'

const emit = defineEmits<{
  (e: 'scan-start'): void
  (e: 'scan-end'): void
}>()

/* ═══════════ 磁盘概况 ═══════════ */

const { summary, diskVolumes } = useMonitor()

/* ── C 盘系统大块头只读透视（hiberfil / pagefile / WinSxS / Windows.old） ── */
const footprint = ref<SystemFootprintSummary | null>(null)
const footprintLoading = ref(false)
const footprintOpen = ref(false)

async function loadSystemFootprint() {
  if (footprintLoading.value) return
  footprintLoading.value = true
  try {
    footprint.value = await invoke<SystemFootprintSummary>('get_system_footprint')
  } catch {
    // 非关键透视，失败静默
  }
  footprintLoading.value = false
}

onMounted(() => {
  loadSystemFootprint()
})

function diskThreshold(pct: number) {
  if (pct < 65) return 'low'
  if (pct < 85) return 'mid'
  return 'high'
}
function diskColor(v: number) {
  const t = diskThreshold(v)
  if (t === 'low') return 'bg-success'
  if (t === 'mid') return 'bg-warning'
  return 'bg-destructive'
}
function diskTextColor(v: number) {
  const t = diskThreshold(v)
  if (t === 'low') return 'text-success'
  if (t === 'mid') return 'text-warning'
  return 'text-destructive'
}
const diskPct = computed(() => {
  const s = summary.value
  if (!s || s.disk_total_gb <= 0) return 0
  return (s.disk_used_gb / s.disk_total_gb) * 100
})

/* ═══════════ 垃圾清理（useCleaner） ═══════════ */

const {
  state: garbageState,
  scanned,
  currentFile,
  items,
  skippedSmall,
  deleteProgress,
  deleteResult,
  errorMessage,
  lastCleanBytes,
  justCleaned,
  enumWarningTargets,
  startScan,
  cancelScan,
  executeClean,
  emptyRecycleBin,
} = useCleaner()

const categoryColors: Record<string, string> = {
  temp: 'bg-cat-temp',
  cache: 'bg-cat-cache',
  browser_cache: 'bg-cat-browser',
  system_cache: 'bg-cat-system',
  logs: 'bg-cat-logs',
  prefetch: 'bg-cat-prefetch',
  recycle_bin: 'bg-cat-recycle',
  old_install: 'bg-cat-old',
  app_cache: 'bg-cat-app',
  dev_cache: 'bg-cat-dev',
}

const categoryLabels: Record<string, string> = {
  temp: '临时文件',
  cache: '浏览器缓存',
  browser_cache: '浏览器缓存',
  system_cache: '系统缓存',
  logs: '日志与报告',
  prefetch: '预读取缓存',
  recycle_bin: '回收站',
  old_install: '旧系统残留',
  app_cache: '应用缓存',
  dev_cache: '开发工具缓存',
}

interface CategoryGroup {
  category: string
  label: string
  color: string
  items: CleanItem[]
  totalBytes: number
}

function groupItems(list: CleanItem[]): CategoryGroup[] {
  const groups: Record<string, CleanItem[]> = {}
  for (const item of list) {
    if (!groups[item.category]) groups[item.category] = []
    groups[item.category].push(item)
  }
  return Object.entries(groups).map(([cat, catItems]) => ({
    category: cat,
    label: categoryLabels[cat] || cat,
    color: categoryColors[cat] || 'bg-cat-gray',
    items: catItems,
    totalBytes: catItems.reduce((sum, i) => sum + i.size_bytes, 0),
  }))
}

/* ── 安全可清理项：分类行 + 一键清理 ── */

const safeGroups = computed(() =>
  groupItems(items.value.filter((i) => i.level !== 'confirm')),
)

const selectedCategories = ref<Set<string>>(new Set())
let categoriesInitialized = false

watch(garbageState, (s) => {
  if (s === 'done' && !categoriesInitialized && safeGroups.value.length > 0) {
    selectedCategories.value = new Set(
      safeGroups.value.map((g) => g.category).filter((c) => c !== 'dev_cache'),
    )
    categoriesInitialized = true
  }
}, { immediate: true })

function toggleCategory(category: string) {
  const next = new Set(selectedCategories.value)
  if (next.has(category)) next.delete(category)
  else next.add(category)
  selectedCategories.value = next
}

function toggleAllCategories() {
  const all = safeGroups.value.map((g) => g.category)
  const allChecked = all.length > 0 && all.every((c) => selectedCategories.value.has(c))
  selectedCategories.value = allChecked ? new Set() : new Set(all)
}

const allSafeSelected = computed(() =>
  safeGroups.value.length > 0
  && safeGroups.value.every((g) => selectedCategories.value.has(g.category)),
)

const oneClickPaths = computed(() =>
  items.value
    .filter((i) => i.level !== 'confirm' && selectedCategories.value.has(i.category))
    .map((i) => i.path),
)

const safeTotalBytes = computed(() =>
  items.value
    .filter((i) => i.level !== 'confirm' && selectedCategories.value.has(i.category))
    .reduce((sum, i) => sum + i.size_bytes, 0),
)

/* ── 需手动确认的清理项（折叠区） ── */

interface ConfirmGroup {
  key: string
  label: string
  category: string
  color: string
  items: CleanItem[]
  totalBytes: number
}

function groupConfirmItems(list: CleanItem[]): ConfirmGroup[] {
  const groups: Record<string, CleanItem[]> = {}
  for (const item of list) {
    const key = item.label || item.category
    if (!groups[key]) groups[key] = []
    groups[key].push(item)
  }
  return Object.entries(groups).map(([key, grouped]) => ({
    key,
    label: key,
    category: grouped[0].category,
    color: categoryColors[grouped[0].category] || 'bg-cat-gray',
    items: grouped,
    totalBytes: grouped.reduce((sum, i) => sum + i.size_bytes, 0),
  }))
}

const confirmGroups = computed(() =>
  groupConfirmItems(items.value.filter((i) => i.level === 'confirm')),
)

const selectedConfirmPaths = ref(new Set<string>())
const advancedOpen = ref(false)

function toggleConfirmItem(path: string) {
  const next = new Set(selectedConfirmPaths.value)
  if (next.has(path)) next.delete(path)
  else next.add(path)
  selectedConfirmPaths.value = next
}

function toggleConfirmGroup(key: string) {
  const grouped = confirmGroups.value.find((g) => g.key === key)?.items ?? []
  const allSelected = grouped.length > 0 && grouped.every((i) => selectedConfirmPaths.value.has(i.path))
  const next = new Set(selectedConfirmPaths.value)
  for (const item of grouped) {
    if (allSelected) next.delete(item.path)
    else next.add(item.path)
  }
  selectedConfirmPaths.value = next
}

const expandedConfirmGroups = ref(new Set<string>())

function toggleConfirmGroupExpanded(key: string) {
  const next = new Set(expandedConfirmGroups.value)
  if (next.has(key)) next.delete(key)
  else next.add(key)
  expandedConfirmGroups.value = next
}

const selectedConfirmCount = computed(() => selectedConfirmPaths.value.size)

const confirmTotalCount = computed(() =>
  confirmGroups.value.reduce((n, g) => n + g.items.length, 0),
)

/* ── 清理确认弹窗 ── */

const showConfirmDialog = ref(false)
const pendingClean = ref<Set<string> | null>(null)

const dialogCount = computed(() => pendingClean.value?.size ?? 0)
const dialogBytes = computed(() => {
  let total = 0
  for (const item of items.value) {
    if (pendingClean.value?.has(item.path)) total += item.size_bytes
  }
  return total
})
const dialogBreakdown = computed(() => {
  const list = items.value.filter((i) => pendingClean.value?.has(i.path))
  return groupItems(list).map((g) => ({ ...g, files: g.items.length }))
})
const dialogHasConfirm = computed(() =>
  items.value.some((i) => pendingClean.value?.has(i.path) && i.level === 'confirm'),
)

function handleOneClickClean() {
  if (garbageState.value === 'deleting') return
  if (oneClickPaths.value.length === 0) return
  pendingClean.value = new Set(oneClickPaths.value)
  showConfirmDialog.value = true
}

function handleAdvancedClean() {
  if (garbageState.value === 'deleting') return
  if (selectedConfirmPaths.value.size === 0) return
  pendingClean.value = new Set(selectedConfirmPaths.value)
  showConfirmDialog.value = true
}

function cancelConfirm() {
  showConfirmDialog.value = false
  pendingClean.value = null
}

async function confirmClean() {
  showConfirmDialog.value = false
  const paths = pendingClean.value ? Array.from(pendingClean.value) : []
  pendingClean.value = null
  if (paths.length === 0) return
  await executeClean(paths)
  selectedConfirmPaths.value = new Set()
  if (items.value.length === 0) {
    selectedCategories.value = new Set()
    categoriesInitialized = true
  }
}

/* ── 清空回收站 ── */

const showRecycleDialog = ref(false)
const recycleMsg = ref('')
const rawRecycleError = ref('')

async function confirmRecycleBin() {
  showRecycleDialog.value = false
  const err = await emptyRecycleBin()
  recycleMsg.value = err === null ? '✓ 回收站已清空' : `✗ ${err.message}`
  rawRecycleError.value = err === null ? '' : err.raw
}

/* ═══════════ 空间分析（useDisk：大文件 + 目录占用） ═══════════ */

const {
  state: diskState,
  scanned: diskScanned,
  current: diskCurrent,
  largeFiles,
  dirUsage,
  errorMessage: diskError,
  startScan: startUserScan,
  cancel: cancelDisk,
  deleteFiles,
} = useDisk()

const analysisOpen = ref(false)

const KIND_COLORS: Record<string, string> = {
  video: 'bg-cat-old',
  archive: 'bg-cat-recycle',
  installer: 'bg-cat-temp',
  image: 'bg-cat-prefetch',
  document: 'bg-cat-cache',
  other: 'bg-cat-gray',
}

const KIND_LABELS: Record<string, string> = {
  video: '视频',
  archive: '压缩包',
  installer: '安装包',
  image: '图片',
  document: '文档',
  other: '其他',
}

const largeSelected = ref(new Set<string>())
const deletingLarge = ref(false)
const deleteMsg = ref('')
const rawDeleteError = ref('')

function toggleLargeSelect(path: string) {
  const next = new Set(largeSelected.value)
  if (next.has(path)) next.delete(path)
  else next.add(path)
  largeSelected.value = next
}

function toggleLargeAll() {
  const safe = largeFiles.value.filter((f) => f.level !== 'confirm')
  const allSelected = safe.length > 0 && safe.every((f) => largeSelected.value.has(f.path))
  largeSelected.value = allSelected ? new Set() : new Set(safe.map((f) => f.path))
}

const largeAllSelected = computed(() => {
  const safe = largeFiles.value.filter((f) => f.level !== 'confirm')
  return safe.length > 0 && safe.every((f) => largeSelected.value.has(f.path))
})

const pendingLargeFiles = ref<LargeFile[] | null>(null)

const dialogLargeCount = computed(() => pendingLargeFiles.value?.length ?? 0)
const dialogLargeBytes = computed(() =>
  (pendingLargeFiles.value ?? []).reduce((sum, f) => sum + f.size_bytes, 0),
)
const dialogLargeConfirmCount = computed(() =>
  (pendingLargeFiles.value ?? []).filter((f) => f.level === 'confirm').length,
)

function requestDeleteLarge(files: LargeFile[]) {
  if (files.length === 0) return
  pendingLargeFiles.value = files
}

async function confirmDeleteLarge() {
  const files = pendingLargeFiles.value ?? []
  pendingLargeFiles.value = null
  if (files.length === 0) return
  deletingLarge.value = true
  const result = await deleteFiles(files.map((f) => f.path))
  deletingLarge.value = false
  if (result.failed > 0) {
    const reasons = humanizeErrors(result.errors, 1)
    deleteMsg.value = `✗ 成功 ${result.success} / 失败 ${result.failed}${reasons.length > 0 ? ` · ${reasons[0]}` : ''}`
    rawDeleteError.value = result.errors.join('\n')
  } else {
    deleteMsg.value = `✓ 已删除 ${result.success} 个文件`
    rawDeleteError.value = ''
  }
  largeSelected.value = new Set()
}

function handleDeleteLargeSelected() {
  requestDeleteLarge(largeFiles.value.filter((f) => largeSelected.value.has(f.path)))
}

const maxDirSize = computed(() => {
  const top = dirUsage.value[0]
  return top ? top.size_bytes : 1
})

const largeSummary = computed(() => {
  if (diskState.value !== 'done' || largeFiles.value.length === 0) return ''
  const total = largeFiles.value.reduce((s, f) => s + f.size_bytes, 0)
  return `${largeFiles.value.length} 个大文件 · ${formatBytes(total)}`
})

/* ═══════════ 统一扫描编排 ═══════════ */

function startAllScan() {
  selectedCategories.value = new Set()
  categoriesInitialized = false
  selectedConfirmPaths.value = new Set()
  largeSelected.value = new Set()
  pendingClean.value = null
  pendingLargeFiles.value = null
  startScan()
  startUserScan()
}

function cancelAll() {
  cancelScan()
  cancelDisk()
}

const isBusy = computed(() =>
  garbageState.value === 'scanning'
  || garbageState.value === 'deleting'
  || diskState.value === 'scanning',
)

const anyScanning = computed(() =>
  garbageState.value === 'scanning'
  || diskState.value === 'scanning',
)

const hasAnyResult = computed(() =>
  garbageState.value === 'done' || garbageState.value === 'error' || garbageState.value === 'cancelled'
  || diskState.value === 'done' || diskState.value === 'error',
)

watch(isBusy, (val, prev) => {
  if (val && !prev) emit('scan-start')
  if (!val && prev) emit('scan-end')
})

function statusDot(state: string) {
  if (state === 'done' || state === 'deleting') return 'bg-success'
  if (state === 'scanning') return 'bg-primary animate-pulse'
  if (state === 'error') return 'bg-destructive'
  return 'bg-white/20'
}

const cleanToastMsg = computed(() => {
  const r = deleteResult.value
  if (!r) return ''
  let s = r.failed > 0 ? '✗ 清理完成' : '✓ 清理完成'
  s += ` ${r.success} 项成功`
  if (lastCleanBytes.value > 0) s += `，释放约 ${formatBytes(lastCleanBytes.value)}`
  if (r.failed > 0) s += `，${r.failed} 项失败`
  return s
})
</script>

<template>
  <div class="relative flex h-full flex-col gap-2.5 overflow-hidden px-1 py-1.5">
    <!-- ═══ 顶部：磁盘概况主卡 + 清晰主操作「开始扫描」 ═══ -->
    <div
      class="shrink-0 rounded-2xl bg-white/[0.045] p-3.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
    >
      <div class="flex items-center gap-3">
        <div class="min-w-0 flex-1">
          <div class="flex items-baseline gap-1.5">
            <span class="text-xl font-bold tabular-nums leading-none" :class="diskTextColor(diskPct)">
              {{ diskPct.toFixed(0) }}%
            </span>
            <span class="text-[11px] text-muted-foreground/80">系统盘已用</span>
            <span class="ml-auto text-[10px] tabular-nums text-muted-foreground/75">
              {{ summary?.disk_used_gb.toFixed(0) }}G / {{ summary?.disk_total_gb.toFixed(0) }}G
            </span>
          </div>
          <div class="mt-2 h-1.5 overflow-hidden rounded-full bg-white/10">
            <span
              class="block h-full rounded-full transition-all duration-300"
              :class="diskColor(diskPct)"
              :style="{ width: Math.min(diskPct, 100) + '%' }"
            />
          </div>
          <div class="mt-2 flex items-center gap-3 text-[10px] text-muted-foreground/80">
            <span class="inline-flex items-center gap-1.5">
              <span class="h-1.5 w-1.5 rounded-full" :class="statusDot(garbageState)" />
              垃圾清理
            </span>
            <span class="inline-flex items-center gap-1.5">
              <span class="h-1.5 w-1.5 rounded-full" :class="statusDot(diskState)" />
              大文件分析
            </span>
          </div>
        </div>

        <!-- 主操作按钮：开始扫描 / 重新扫描 / 取消 -->
        <button
          v-if="anyScanning"
          type="button"
          class="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-xl bg-white/[0.08] px-3 text-xs font-medium text-foreground/90 transition-colors hover:bg-white/[0.14]"
          @click="cancelAll"
        >
          <X class="h-3.5 w-3.5" />
          <span>取消</span>
        </button>
        <button
          v-else-if="garbageState === 'deleting'"
          type="button"
          disabled
          class="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-xl bg-primary/20 px-3 text-xs font-medium text-primary opacity-75"
        >
          <Loader2 class="h-3.5 w-3.5 animate-spin" />
          <span>清理中</span>
        </button>
        <button
          v-else
          type="button"
          class="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-xl px-3.5 text-xs font-semibold shadow-sm transition-all active:scale-[0.98]"
          :class="hasAnyResult
            ? 'bg-white/[0.08] text-foreground hover:bg-white/[0.14]'
            : 'bg-primary text-primary-foreground hover:bg-primary/90'"
          @click="startAllScan"
        >
          <RefreshCw v-if="hasAnyResult" class="h-3.5 w-3.5" />
          <ScanSearch v-else class="h-3.5 w-3.5" />
          <span>{{ hasAnyResult ? '重新扫描' : '开始扫描' }}</span>
        </button>
      </div>

      <!-- 多分区总览（检测到多个本地磁盘分区时展示 C:/D:/E: 等容量与介质类型） -->
      <div
        v-if="diskVolumes.length > 1"
        class="mt-2.5 grid grid-cols-2 gap-1.5 border-t border-white/[0.06] pt-2.5"
      >
        <div
          v-for="vol in diskVolumes.slice(0, 6)"
          :key="vol.mount_point"
          class="rounded-xl bg-white/[0.03] px-2 py-1.5"
          :title="`${vol.mount_point} (${vol.file_system || vol.kind}) · 可用 ${vol.available_gb.toFixed(1)} GB`"
        >
          <div class="flex items-center justify-between gap-1 text-[10px]">
            <span class="truncate font-semibold text-foreground/90">
              {{ vol.mount_point }}
              <span v-if="vol.kind && vol.kind !== 'Unknown'" class="ml-0.5 font-normal text-muted-foreground/65">
                {{ vol.kind }}
              </span>
            </span>
            <span class="shrink-0 tabular-nums text-muted-foreground/80">
              {{ vol.used_gb.toFixed(0) }}/{{ vol.total_gb.toFixed(0) }}G
            </span>
          </div>
          <div class="mt-1 h-1 overflow-hidden rounded-full bg-white/10">
            <span
              class="block h-full rounded-full transition-all duration-300"
              :class="diskColor(vol.total_gb > 0 ? (vol.used_gb / vol.total_gb) * 100 : 0)"
              :style="{ width: Math.min(vol.total_gb > 0 ? (vol.used_gb / vol.total_gb) * 100 : 0, 100) + '%' }"
            />
          </div>
        </div>
      </div>
    </div>

    <!-- ═══ 主内容滚动区：柔和毛玻璃卡片分组 ═══ -->
    <ScrollArea class="scrollbar-none flex-1">
      <div class="space-y-2.5 pb-2">
        <!-- ─── 系统级大块头只读透视（hiberfil / pagefile / WinSxS / Windows.old） ─── -->
        <section
          v-if="footprint && footprint.items.length > 0"
          class="rounded-2xl bg-white/[0.045] p-3 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
        >
          <Collapsible v-model:open="footprintOpen">
            <div class="flex items-center justify-between gap-2">
              <CollapsibleTrigger
                class="flex min-w-0 flex-1 items-center gap-1.5 text-left text-xs font-semibold text-foreground/95"
              >
                <ChevronRight
                  class="h-3.5 w-3.5 shrink-0 text-muted-foreground transition-transform"
                  :class="{ 'rotate-90': footprintOpen }"
                />
                <span class="truncate">系统大块头透视（C 盘）</span>
                <span class="shrink-0 rounded-md bg-white/[0.07] px-1.5 py-0.5 text-[10px] font-medium tabular-nums text-warning/90">
                  约 {{ formatBytes(footprint.total_bytes) }}
                </span>
              </CollapsibleTrigger>
              <button
                type="button"
                class="rounded-md p-1 text-muted-foreground/75 transition-colors hover:bg-white/[0.08] hover:text-foreground disabled:opacity-50"
                :disabled="footprintLoading"
                title="重新统计系统大块头占用"
                @click="loadSystemFootprint"
              >
                <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': footprintLoading }" />
              </button>
            </div>
            <CollapsibleContent class="mt-2 space-y-1.5 border-t border-white/[0.06] pt-2">
              <div
                v-for="item in footprint.items"
                :key="item.id"
                class="rounded-xl bg-white/[0.03] px-2.5 py-1.5"
                :title="item.path"
              >
                <div class="flex items-center justify-between gap-2 text-[11px]">
                  <span class="truncate font-medium text-foreground/90">{{ item.label }}</span>
                  <span class="shrink-0 font-semibold tabular-nums text-foreground/90">
                    {{ item.estimated ? '≥ ' : '' }}{{ formatBytes(item.size_bytes) }}
                  </span>
                </div>
                <p class="mt-0.5 text-[10px] leading-snug text-muted-foreground/75">
                  {{ item.advice }}
                </p>
              </div>
            </CollapsibleContent>
          </Collapsible>
        </section>

        <!-- ─── 卡片 1：垃圾清理 ─── -->
        <section
          class="rounded-2xl bg-white/[0.045] p-3.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
        >
          <div class="flex items-center justify-between">
            <h3 class="text-xs font-semibold text-foreground/95">可清理垃圾</h3>
            <button
              v-if="garbageState === 'done' && safeGroups.length > 0"
              type="button"
              class="text-[11px] font-medium text-primary/90 transition-colors hover:text-primary"
              @click="toggleAllCategories"
            >
              {{ allSafeSelected ? '取消全选' : '全选' }}
            </button>
          </div>

          <!-- 扫描中 -->
          <div v-if="garbageState === 'scanning'" class="mt-2.5 flex items-center gap-2 py-1">
            <Loader2 class="h-3.5 w-3.5 shrink-0 animate-spin text-primary" />
            <span class="text-[11px] text-muted-foreground">
              正在扫描垃圾文件（<span class="tabular-nums">{{ scanned }}</span>）
            </span>
            <span class="min-w-0 flex-1 truncate text-right text-[10px] text-muted-foreground/55">
              {{ currentFile }}
            </span>
          </div>

          <!-- 清理中 -->
          <div v-else-if="garbageState === 'deleting'" class="mt-2.5 flex items-center gap-2 py-1">
            <span class="text-[11px] text-muted-foreground">
              正在清理 {{ deleteProgress.done }} / {{ deleteProgress.total || '…' }}
            </span>
          </div>

          <!-- 错误 -->
          <p v-else-if="garbageState === 'error'" class="mt-2 py-1 text-[11px] text-muted-foreground">
            扫描失败，请点击上方重新扫描
          </p>

          <!-- 已取消 -->
          <p v-else-if="garbageState === 'cancelled'" class="mt-2 py-1 text-[11px] text-muted-foreground">
            扫描已取消
          </p>

          <!-- 完成（空） -->
          <div
            v-else-if="garbageState === 'done' && items.length === 0"
            class="mt-2.5 flex items-center gap-1.5 py-1 text-[11px] text-muted-foreground"
          >
            <Check class="h-3.5 w-3.5 text-success" />
            <span>{{ justCleaned ? '已清理完毕，空间清爽如新' : '很干净，暂未发现可清理垃圾' }}</span>
          </div>

          <!-- 完成（有结果） -->
          <template v-else-if="garbageState === 'done' && items.length > 0">
            <template v-if="safeGroups.length > 0">
              <div class="mt-2.5 flex items-baseline gap-2">
                <span class="text-[11px] text-muted-foreground/80">可安全释放</span>
                <span class="text-lg font-bold leading-none tabular-nums text-foreground">
                  {{ formatBytes(safeTotalBytes) }}
                </span>
                <span v-if="skippedSmall > 0" class="ml-auto text-[10px] text-muted-foreground/55">
                  已忽略 {{ skippedSmall }} 个极小文件
                </span>
              </div>

              <div
                v-if="enumWarningTargets.size > 0"
                class="mt-2 rounded-xl bg-warning/12 px-2.5 py-1.5 text-[10px] text-warning"
                :title="`部分受限目录：${[...enumWarningTargets].join('、')}`"
              >
                有 {{ enumWarningTargets.size }} 个系统目录权限受限，已自动跳过
              </div>

              <!-- 分类明细 -->
              <div class="mt-2.5 space-y-0.5">
                <div
                  v-for="group in safeGroups"
                  :key="group.category"
                  class="flex cursor-pointer items-center gap-2 rounded-xl px-2 py-1.5 text-[11px] transition-colors hover:bg-white/[0.06]"
                  @click="toggleCategory(group.category)"
                >
                  <Checkbox
                    :checked="selectedCategories.has(group.category)"
                    @click.stop="toggleCategory(group.category)"
                  />
                  <span :class="['h-2 w-2 shrink-0 rounded-full', group.color]" />
                  <span
                    class="flex-1 text-foreground/90"
                    :title="group.category === 'dev_cache' ? '清理后需重新下载依赖，默认不勾选' : undefined"
                  >
                    {{ group.label }}
                  </span>
                  <span class="tabular-nums text-muted-foreground/85">{{ formatBytes(group.totalBytes) }}</span>
                </div>
              </div>
            </template>

            <div v-else class="mt-2.5 flex items-center gap-1.5 py-1 text-[11px] text-muted-foreground">
              <Check class="h-3.5 w-3.5 text-success" />
              <span>常规安全项已全部清理</span>
            </div>

            <!-- 需手动确认的项目（柔和折叠区） -->
            <Collapsible
              v-if="confirmGroups.length > 0"
              v-slot="{ open }"
              :open="advancedOpen"
              @update:open="(v) => { advancedOpen = v }"
              class="mt-2.5"
            >
              <div class="overflow-hidden rounded-xl bg-white/[0.035]">
                <CollapsibleTrigger
                  class="flex w-full items-center gap-1.5 px-2.5 py-2 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-white/[0.05] hover:text-foreground/90"
                >
                  <ChevronRight
                    class="h-3.5 w-3.5 shrink-0 transition-transform duration-200"
                    :class="open ? 'rotate-90' : ''"
                  />
                  <TriangleAlert class="h-3 w-3 shrink-0 text-warning" />
                  <span class="flex-1 text-left">需手动确认的清理项</span>
                  <span v-if="selectedConfirmCount > 0" class="tabular-nums text-warning">
                    已选 {{ selectedConfirmCount }}
                  </span>
                  <span v-else class="tabular-nums text-muted-foreground/75">
                    {{ confirmTotalCount }} 项
                  </span>
                </CollapsibleTrigger>
                <CollapsibleContent>
                  <div class="space-y-1 px-2.5 pb-2.5">
                    <p class="py-0.5 text-[10px] text-muted-foreground/65">
                      默认不自动清理；点击名称可查看明细，勾选后再单独清理
                    </p>
                    <div v-for="group in confirmGroups" :key="group.key" class="py-px">
                      <div
                        class="flex cursor-pointer items-center gap-1.5 rounded-lg px-1.5 py-1.5 text-[11px] transition-colors hover:bg-white/[0.06]"
                        @click="toggleConfirmGroupExpanded(group.key)"
                      >
                        <ChevronRight
                          class="h-3 w-3 shrink-0 text-muted-foreground transition-transform duration-200"
                          :class="expandedConfirmGroups.has(group.key) ? 'rotate-90' : ''"
                        />
                        <Checkbox
                          :checked="group.items.every(i => selectedConfirmPaths.has(i.path))"
                          :class="group.items.some(i => selectedConfirmPaths.has(i.path)) && !group.items.every(i => selectedConfirmPaths.has(i.path)) ? 'opacity-60' : ''"
                          title="全选或取消全选该组"
                          @click.stop="toggleConfirmGroup(group.key)"
                        />
                        <span :class="['h-1.5 w-1.5 shrink-0 rounded-full', group.color]" />
                        <span class="min-w-0 flex-1 truncate text-foreground/90" :title="group.label">
                          {{ group.label }}
                        </span>
                        <span class="shrink-0 text-[10px] tabular-nums text-muted-foreground/65">
                          {{ group.items.length }} 项
                        </span>
                        <span class="shrink-0 tabular-nums text-muted-foreground/85">
                          {{ formatBytes(group.totalBytes) }}
                        </span>
                      </div>
                      <template v-if="expandedConfirmGroups.has(group.key)">
                        <div
                          v-for="item in group.items"
                          :key="item.path"
                          class="flex cursor-pointer items-center gap-1.5 rounded-lg py-1 pl-7 pr-2 text-[10px] transition-colors hover:bg-white/[0.05]"
                          @click="toggleConfirmItem(item.path)"
                        >
                          <Checkbox
                            :checked="selectedConfirmPaths.has(item.path)"
                            @click.stop="toggleConfirmItem(item.path)"
                          />
                          <span class="flex-1 truncate text-muted-foreground">{{ truncatePath(item.path, 30) }}</span>
                          <span class="shrink-0 tabular-nums text-foreground/75">{{ formatBytes(item.size_bytes) }}</span>
                        </div>
                      </template>
                    </div>
                    <div class="flex justify-end pt-1.5">
                      <Button
                        size="sm"
                        variant="destructive-ghost"
                        class="h-7 rounded-lg px-2.5 text-[11px]"
                        :disabled="selectedConfirmCount === 0"
                        @click="handleAdvancedClean"
                      >
                        <Trash2 class="h-3 w-3" />
                        <span class="ml-1">清理所选（{{ selectedConfirmCount }}）</span>
                      </Button>
                    </div>
                  </div>
                </CollapsibleContent>
              </div>
            </Collapsible>
          </template>

          <!-- 空闲占位 -->
          <p v-else class="mt-2 py-1 text-[11px] text-muted-foreground/75">
            点击上方「开始扫描」，快速查找系统缓存与临时垃圾
          </p>

          <!-- 主操作行：一键清理 + 清空回收站 -->
          <div class="mt-3 flex items-stretch gap-2">
            <button
              type="button"
              class="inline-flex h-8 flex-1 items-center justify-center gap-1.5 rounded-xl bg-primary px-3 text-xs font-semibold text-primary-foreground shadow-sm transition-all hover:bg-primary/90 active:scale-[0.98] disabled:opacity-40"
              :disabled="garbageState === 'deleting' || oneClickPaths.length === 0"
              @click="handleOneClickClean"
            >
              <Zap class="h-3.5 w-3.5" />
              <span>一键清理</span>
            </button>
            <button
              type="button"
              class="inline-flex h-8 shrink-0 items-center justify-center gap-1.5 rounded-xl bg-white/[0.06] px-3 text-[11px] font-medium text-foreground/85 transition-colors hover:bg-white/[0.11] disabled:opacity-40"
              :disabled="garbageState === 'scanning' || garbageState === 'deleting'"
              title="清空系统回收站"
              @click="showRecycleDialog = true"
            >
              <Trash2 class="h-3.5 w-3.5" />
              <span>清空回收站</span>
            </button>
          </div>
        </section>

        <!-- ─── 卡片 2：大文件与目录占用 ─── -->
        <section
          class="rounded-2xl bg-white/[0.045] p-3.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
        >
          <Collapsible v-slot="{ open }" :open="analysisOpen" @update:open="(v) => { analysisOpen = v }">
            <CollapsibleTrigger class="flex w-full items-center gap-1.5">
              <ChevronRight
                class="h-3.5 w-3.5 shrink-0 text-muted-foreground transition-transform duration-200"
                :class="open ? 'rotate-90' : ''"
              />
              <h3 class="text-xs font-semibold text-foreground/95">大文件与目录占用</h3>
              <span v-if="diskState === 'scanning'" class="ml-auto flex items-center gap-1 text-[10px] text-primary">
                <Loader2 class="h-3 w-3 animate-spin" />
                分析中
              </span>
              <span v-else-if="largeSummary" class="ml-auto truncate text-right text-[10px] text-muted-foreground/75">
                {{ largeSummary }}
              </span>
              <span v-else class="ml-auto text-[10px] text-muted-foreground/60">
                点击展开
              </span>
            </CollapsibleTrigger>

            <CollapsibleContent>
              <div class="mt-2.5 space-y-2">
                <!-- 扫描中 -->
                <div v-if="diskState === 'scanning'" class="flex items-center gap-1.5 py-1">
                  <span class="text-[11px] text-muted-foreground">
                    已扫描 <span class="tabular-nums">{{ diskScanned }}</span> 个文件
                  </span>
                  <span class="min-w-0 flex-1 truncate text-right text-[10px] text-muted-foreground/55">
                    {{ diskCurrent }}
                  </span>
                </div>

                <!-- 错误 -->
                <p v-else-if="diskState === 'error'" class="py-1 text-[11px] text-muted-foreground">
                  分析失败，请重新扫描
                </p>

                <!-- 大文件 -->
                <template v-if="diskState === 'done' && largeFiles.length > 0">
                  <div class="flex items-center justify-between">
                    <span class="text-[11px] text-muted-foreground">
                      共 {{ largeFiles.length }} 个大文件
                      <span v-if="largeSelected.size > 0" class="text-foreground/85">· 已选 {{ largeSelected.size }}</span>
                    </span>
                    <button
                      type="button"
                      class="text-[11px] font-medium text-primary/90 hover:text-primary"
                      @click="toggleLargeAll"
                    >
                      {{ largeAllSelected ? '取消全选' : '全选' }}
                    </button>
                  </div>

                  <div class="space-y-0.5">
                    <div
                      v-for="f in largeFiles.slice(0, 20)"
                      :key="f.path"
                      class="group flex cursor-pointer items-center gap-2 rounded-xl px-2 py-1.5 transition-colors hover:bg-white/[0.06]"
                      @click="toggleLargeSelect(f.path)"
                    >
                      <span
                        class="h-2 w-2 shrink-0 rounded-full"
                        :class="largeSelected.has(f.path) ? 'bg-primary' : KIND_COLORS[f.kind] || 'bg-cat-gray'"
                        :title="KIND_LABELS[f.kind] || f.kind"
                      />
                      <div class="min-w-0 flex-1">
                        <p class="truncate text-[11px] text-foreground/90" :title="f.path">{{ fileName(f.path) }}</p>
                        <p class="truncate text-[10px] text-muted-foreground/60">
                          {{ truncatePath(f.path, 28) }} · {{ fmtDate(f.modified_secs) }}
                        </p>
                      </div>
                      <span class="shrink-0 tabular-nums text-[11px] text-foreground/80">
                        {{ formatBytes(f.size_bytes) }}
                      </span>
                      <TriangleAlert
                        v-if="f.level === 'confirm'"
                        class="h-3 w-3 shrink-0 text-warning"
                        title="安装包或应用数据，删除前请确认"
                      />
                      <button
                        type="button"
                        class="flex h-5 w-5 shrink-0 items-center justify-center rounded-md text-muted-foreground/65 opacity-0 transition-all hover:bg-destructive/20 hover:text-destructive group-hover:opacity-100"
                        title="删除此文件"
                        @click.stop="requestDeleteLarge([f])"
                      >
                        <Trash2 class="h-3 w-3" />
                      </button>
                    </div>
                    <p v-if="largeFiles.length > 20" class="px-2 text-[10px] text-muted-foreground/55">
                      仅展示体积最大的前 20 个文件
                    </p>
                  </div>

                  <div class="flex items-center justify-between pt-1">
                    <span v-if="deletingLarge" class="flex items-center gap-1 text-[11px] text-muted-foreground">
                      <Loader2 class="h-3 w-3 animate-spin" /> 删除中…
                    </span>
                    <span v-else class="text-[10px] text-muted-foreground/60">
                      点击文件可勾选后批量删除
                    </span>
                    <Button
                      size="sm"
                      variant="destructive-ghost"
                      class="h-7 rounded-lg px-2.5 text-[11px]"
                      :disabled="largeSelected.size === 0 || deletingLarge"
                      @click="handleDeleteLargeSelected"
                    >
                      <Trash2 class="h-3 w-3" />
                      <span class="ml-1">删除所选</span>
                    </Button>
                  </div>
                </template>
                <p v-else-if="diskState === 'done' && largeFiles.length === 0" class="py-1 text-[11px] text-muted-foreground">
                  未发现占用较大的单个文件
                </p>

                <!-- 目录占用 -->
                <div v-if="diskState === 'done' && dirUsage.length > 0" class="space-y-1.5 pt-2">
                  <p class="text-[10px] font-medium text-muted-foreground/75">占用最多的文件夹</p>
                  <div v-for="(d, i) in dirUsage.slice(0, 10)" :key="d.path" class="space-y-1">
                    <div class="flex items-center justify-between gap-2 text-[11px]">
                      <span class="truncate text-foreground/90" :title="d.path">{{ truncatePath(d.path, 28) }}</span>
                      <span class="shrink-0 tabular-nums text-foreground/75">{{ formatBytes(d.size_bytes) }}</span>
                    </div>
                    <div class="h-1 overflow-hidden rounded-full bg-white/10">
                      <div
                        class="h-full rounded-full transition-all"
                        :class="i === 0 ? 'bg-destructive' : i < 3 ? 'bg-warning' : 'bg-primary/65'"
                        :style="{ width: Math.max((d.size_bytes / maxDirSize) * 100, 2) + '%' }"
                      />
                    </div>
                  </div>
                </div>

                <!-- 空闲 -->
                <p v-if="diskState === 'idle'" class="py-1 text-[11px] text-muted-foreground/70">
                  点击上方「开始扫描」时，会同步查找占用空间较大的文件与文件夹
                </p>
              </div>
            </CollapsibleContent>
          </Collapsible>
        </section>
      </div>
    </ScrollArea>

    <SpaceConfirmDialogs
      :show-confirm-dialog="showConfirmDialog"
      :dialog-breakdown="dialogBreakdown"
      :dialog-has-confirm="dialogHasConfirm"
      :dialog-count="dialogCount"
      :dialog-bytes="dialogBytes"
      :pending-large-files="pendingLargeFiles"
      :dialog-large-confirm-count="dialogLargeConfirmCount"
      :dialog-large-count="dialogLargeCount"
      :dialog-large-bytes="dialogLargeBytes"
      :kind-colors="KIND_COLORS"
      :show-recycle-dialog="showRecycleDialog"
      @cancel-clean="cancelConfirm"
      @confirm-clean="confirmClean"
      @cancel-large="pendingLargeFiles = null"
      @confirm-large="confirmDeleteLarge"
      @cancel-recycle="showRecycleDialog = false"
      @confirm-recycle="confirmRecycleBin"
    />

    <!-- 清空回收站结果 toast -->
    <Toast
      :show="!!recycleMsg"
      :message="recycleMsg"
      :raw-error="rawRecycleError"
      :variant="recycleMsg.startsWith('✓') ? 'success' : 'error'"
      @close="recycleMsg = ''"
    />

    <!-- 删除大文件结果 toast -->
    <Toast
      :show="!!deleteMsg"
      :message="deleteMsg"
      :raw-error="rawDeleteError"
      :variant="deleteMsg.startsWith('✓') ? 'success' : 'error'"
      @close="deleteMsg = ''"
    />

    <!-- 扫描失败 toast -->
    <Toast
      :show="garbageState === 'error' && !!errorMessage"
      :message="errorMessage || '扫描失败'"
      :raw-error="errorMessage"
      variant="error"
      @close="errorMessage = ''"
    />

    <!-- 空间分析失败 toast -->
    <Toast
      :show="diskState === 'error' && !!diskError"
      :message="diskError || '分析失败'"
      :raw-error="diskError"
      variant="error"
      @close="diskError = ''"
    />

    <!-- 垃圾清理结果 toast -->
    <Toast
      :show="!!deleteResult"
      :message="cleanToastMsg"
      :raw-error="deleteResult && deleteResult.failed > 0 ? deleteResult.errors.join('\n') : ''"
      :variant="deleteResult && deleteResult.failed > 0 ? 'error' : 'success'"
      @close="deleteResult = null"
    >
      <template v-if="deleteResult && deleteResult.failed > 0 && deleteResult.errors.length > 0">
        <div class="space-y-0.5">
          <p
            v-for="(err, ei) in humanizeErrors(deleteResult.errors)"
            :key="ei"
            class="truncate text-[11px] text-white/80"
            :title="err"
          >
            {{ err }}
          </p>
        </div>
      </template>
    </Toast>
  </div>
</template>

<style scoped>
.overlay-enter-active,
.overlay-leave-active {
  transition: opacity 0.2s ease;
}
.overlay-enter-from,
.overlay-leave-to {
  opacity: 0;
}
</style>
