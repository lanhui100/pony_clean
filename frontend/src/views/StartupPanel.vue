<script setup lang="ts">
import { computed, ref, onMounted, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { AppWindow, Loader2, RefreshCw } from 'lucide-vue-next'
import { Button } from '../components/ui/button'
import { Switch } from '../components/ui/switch'
import { Toast } from '../components/ui/toast'
import { humanizeInvokeError } from '../lib/humanizeError'
import { useMonitor } from '../composables/useMonitor'

import type { StartupItem } from '../types/ipc'

const SOURCE_LABELS: Record<StartupItem['source'], string> = {
  registry_user: '用户注册表',
  registry_machine: '系统注册表',
  folder_user: '启动文件夹',
  folder_machine: '公共启动文件夹',
}

const { processes } = useMonitor()

const items = ref<StartupItem[]>([])
const loading = ref(true)
const errorMsg = ref('')
/** 加载失败标志（toast 关闭后列表区域仍显示失败占位，避免误显示空状态） */
const loadFailed = ref(false)
const busyKey = ref('')
const msg = ref('')
/** 原始错误信息（复制按钮使用）；成功提示或首次操作前为空 */
const rawError = ref('')

/** 按小写进程名实时汇总当前运行进程的总内存占用（MB） */
const residentMemByExe = computed<Map<string, number>>(() => {
  const map = new Map<string, number>()
  for (const p of processes.value) {
    const k = p.name.toLowerCase()
    map.set(k, (map.get(k) ?? 0) + p.mem_mb)
  }
  return map
})

function startupItemMemMb(item: StartupItem): number {
  const exe = (item.exe_path || '').trim()
  if (exe) {
    const base = exe.split(/[\\/]/).pop()?.toLowerCase() ?? ''
    if (base) {
      const m = residentMemByExe.value.get(base)
      if (m && m > 0) return m
    }
  }
  const fallback = `${item.name.trim().toLowerCase()}.exe`
  return residentMemByExe.value.get(fallback) ?? 0
}

function formatMemMb(mb: number): string {
  return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${Math.round(mb)} MB`
}

const totalEnabledResidentMb = computed(() => {
  let sum = 0
  const seen = new Set<string>()
  for (const item of items.value) {
    if (!item.enabled) continue
    const exeKey = (item.exe_path || item.name).split(/[\\/]/).pop()?.toLowerCase() ?? item.name.toLowerCase()
    if (seen.has(exeKey)) continue
    seen.add(exeKey)
    sum += startupItemMemMb(item)
  }
  return sum
})

function keyOf(item: StartupItem) {
  return `${item.source}:${item.name}`
}

function errText(e: unknown): string {
  return typeof e === 'string' ? e : e instanceof Error ? e.message : String(e ?? '')
}

async function load() {
  loading.value = true
  errorMsg.value = ''
  loadFailed.value = false
  try {
    items.value = await invoke<StartupItem[]>('list_startup_items')
  } catch (e) {
    const raw = errText(e)
    rawError.value = raw
    errorMsg.value = `加载失败：${humanizeInvokeError(raw)}`
    loadFailed.value = true
  }
  loading.value = false
}

async function toggle(item: StartupItem) {
  if (busyKey.value) return
  busyKey.value = keyOf(item)
  msg.value = ''
  const enabling = !item.enabled
  try {
    await invoke(enabling ? 'enable_startup_item' : 'disable_startup_item', { item })
    // 本地翻转状态：关闭的项保留在列表中，随时可再打开
    item.enabled = enabling
    msg.value = enabling
      ? `✓ 已重新打开「${item.name}」的开机自启动`
      : `✓ 已关闭「${item.name}」的开机自启动`
    rawError.value = ''
  } catch (e) {
    const raw = errText(e)
    rawError.value = raw
    msg.value = `✗ ${humanizeInvokeError(raw)}`
  }
  busyKey.value = ''
}

onMounted(load)
onUnmounted(() => {})
</script>

<template>
  <div class="scrollbar-none relative flex h-full flex-col gap-6 overflow-y-auto px-1 py-1">
    <div v-if="loading" class="flex flex-1 items-center justify-center">
      <Loader2 class="h-4 w-4 animate-spin text-muted-foreground" />
    </div>

    <template v-else>
      <!-- ═══ 第三方启动项：边距分区，无背景块（与设置页同风格） ═══ -->
      <section class="space-y-2.5">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <h3 class="text-[11px] font-semibold text-foreground/85">第三方启动项</h3>
            <span
              v-if="totalEnabledResidentMb >= 10"
              class="rounded-md bg-warning/15 px-1.5 py-0.5 text-[10px] font-medium tabular-nums text-warning"
              title="已启用的第三方自启软件当前在后台占用的总物理内存"
            >
              常驻共 {{ formatMemMb(totalEnabledResidentMb) }}
            </span>
          </div>
          <Button
            size="icon-sm"
            variant="ghost"
            title="刷新"
            aria-label="刷新"
            @click="load"
          >
            <RefreshCw class="h-3.5 w-3.5" />
          </Button>
        </div>
        <p class="text-[10px] text-muted-foreground/70">
          开机时自动启动的非 Windows 应用，可在此关闭或重新打开（系统启动项已自动过滤）
        </p>

        <!-- 加载失败占位（错误详情在 toast 展示） -->
        <p v-if="loadFailed" class="py-1.5 text-[10px] text-muted-foreground/70">
          加载失败，请点击右上角刷新重试
        </p>

        <!-- 空状态 -->
        <p v-else-if="items.length === 0" class="py-1.5 text-[10px] text-muted-foreground/70">
          没有发现第三方开机自启动项
        </p>

        <!-- 列表 -->
        <div v-else class="space-y-0.5 pt-0.5">
          <div
            v-for="item in items"
            :key="keyOf(item)"
            class="group flex items-center gap-2 rounded px-1 py-1 transition-colors hover:bg-muted/20"
          >
            <!-- 应用微缩图标 -->
            <img
              v-if="item.icon"
              :src="item.icon"
              alt=""
              draggable="false"
              class="h-4 w-4 shrink-0 rounded-[3px]"
              :class="item.enabled ? '' : 'opacity-50'"
            />
            <AppWindow
              v-else
              class="h-4 w-4 shrink-0 text-muted-foreground/50"
              :class="item.enabled ? '' : 'opacity-50'"
            />

            <div class="min-w-0 flex-1">
              <p class="flex items-center gap-1.5 truncate text-[11px] text-foreground/90" :title="item.command || item.exe_path">
                <span class="truncate">{{ item.name }}</span>
                <span
                  v-if="startupItemMemMb(item) >= 10"
                  class="shrink-0 rounded bg-white/[0.08] px-1 py-px text-[9px] tabular-nums text-warning/90"
                  :title="`该应用当前在后台常驻占用约 ${formatMemMb(startupItemMemMb(item))} 物理内存`"
                >
                  常驻 {{ formatMemMb(startupItemMemMb(item)) }}
                </span>
                <span
                  v-if="!item.enabled"
                  class="shrink-0 rounded-full bg-white/10 px-1.5 py-px text-[9px] text-muted-foreground"
                >已关闭</span>
              </p>
              <p class="truncate text-[10px]" :class="item.enabled ? 'text-muted-foreground/60' : 'text-muted-foreground/40'">
                {{ item.exe_path || '—' }}
                <span class="text-muted-foreground/40">·</span>
                {{ SOURCE_LABELS[item.source] }}
                <span v-if="item.requires_admin" class="text-warning/80">· 需管理员</span>
              </p>
            </div>
            <Switch
              :checked="item.enabled"
              :disabled="busyKey !== ''"
              :title="item.enabled
                ? (item.requires_admin ? '关闭（系统级，需管理员权限）' : '关闭开机自启动')
                : '重新打开开机自启动'"
              :aria-label="`${item.enabled ? '关闭' : '打开'} ${item.name} 的开机自启动`"
              @update:checked="toggle(item)"
            />
          </div>
        </div>
      </section>

      <!-- 操作反馈 toast：fixed 悬浮于窗口底部，滚动时始终可见。
           成功提示自动消失；错误提示提供「复制错误信息」与「关闭」，保持到用户处理完 -->
      <Toast
        :show="!!msg"
        :message="msg"
        :raw-error="msg.startsWith('✓') ? '' : rawError"
        :variant="msg.startsWith('✓') ? 'success' : 'error'"
        @close="msg = ''"
      />

      <!-- 加载失败 toast：错误详情 + 复制原始错误 -->
      <Toast
        :show="!!errorMsg"
        :message="errorMsg"
        :raw-error="rawError"
        variant="error"
        @close="errorMsg = ''"
      />
    </template>
  </div>
</template>
