<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core'
import { emitTo } from '@tauri-apps/api/event'
import {
  Activity,
  ChevronUp,
  HardDrive,
  Orbit,
  Pin,
  PinOff,
  Rocket,
  Settings,
  X,
} from 'lucide-vue-next'
import { updateBadgeVisible, updateVersion } from '@/composables/useUpdater'

const props = defineProps<{
  activeTab: string
  searchQuery: string
  pinned?: boolean
  driftCount?: number
}>()

const emit = defineEmits<{
  (e: 'update:activeTab', value: string): void
  (e: 'update:searchQuery', value: string): void
  (e: 'update:pinned', value: boolean): void
}>()

const navItems = [
  { value: 'ai', icon: Orbit, label: 'AI 管家' },
  { value: 'monitor', icon: Activity, label: '状态' },
  { value: 'cleaner', icon: HardDrive, label: '清理' },
  { value: 'startup', icon: Rocket, label: '净化' },
  { value: 'settings', icon: Settings, label: '设置' },
]

function itemTooltip(item: { value: string; label: string }): string {
  if (item.value === 'settings' && updateBadgeVisible.value) {
    return `${item.label}（有可用更新 ${updateVersion.value}）`
  }
  if (item.value === 'startup' && (props.driftCount ?? 0) > 0) {
    return `${item.label}（检测到 ${props.driftCount} 项配置漂移）`
  }
  return item.label
}

function togglePinned() {
  emit('update:pinned', !props.pinned)
}

async function handleClose() {
  await invoke('quit_app')
}

/** 收起控制中心（扫描等后台任务不中断） */
function collapseToCapsule() {
  emitTo('capsule', 'island-collapse-request').catch(() => {})
}
</script>

<template>
  <!-- Left icon rail for 460×560 Fluent 2 Control Center -->
  <div class="sidebar relative flex w-[48px] shrink-0 flex-col items-center gap-1.5 py-3">
    <!-- 极淡自然右侧分隔线 -->
    <div
      class="pointer-events-none absolute inset-y-3 right-0 w-px bg-white/[0.04]"
      aria-hidden="true"
    />

    <!-- 顶部图钉锁定按钮（失焦不自动收起） -->
    <button
      type="button"
      class="mb-1 flex h-7 w-7 items-center justify-center rounded-lg border transition-all duration-200"
      :class="
        pinned
          ? 'border-amber-300/35 bg-amber-400/15 text-amber-300 shadow-[0_0_12px_rgba(214,178,122,0.18)]'
          : 'border-transparent text-muted-foreground/60 hover:bg-white/6 hover:text-foreground/85'
      "
      :title="pinned ? '取消固定（失焦自动收起）' : '固定置顶（失焦不收起）'"
      :aria-label="pinned ? '取消固定' : '固定置顶'"
      :aria-pressed="Boolean(pinned)"
      @click="togglePinned"
    >
      <Pin v-if="pinned" :size="14" />
      <PinOff v-else :size="14" />
    </button>

    <div class="mb-1 h-px w-5 bg-white/[0.04]" />

    <!-- Nav icons -->
    <button
      v-for="item in navItems"
      :key="item.value"
      type="button"
      class="relative flex h-8 w-8 items-center justify-center rounded-lg transition-all duration-200"
      :class="
        activeTab === item.value
          ? 'bg-amber-400/15 text-amber-200 ring-1 ring-amber-300/25'
          : 'text-muted-foreground/65 hover:bg-white/6 hover:text-foreground/85'
      "
      :title="itemTooltip(item)"
      :aria-label="itemTooltip(item)"
      :aria-current="activeTab === item.value ? 'page' : undefined"
      @click="emit('update:activeTab', item.value)"
    >
      <component :is="item.icon" :size="16" />
      <!-- 净化漂移角标 -->
      <span
        v-if="item.value === 'startup' && (driftCount ?? 0) > 0"
        class="absolute right-[3px] top-[3px] flex h-3.5 min-w-[14px] items-center justify-center rounded-full bg-amber-400 px-1 text-[8px] font-bold leading-none text-black ring-1 ring-background"
        aria-hidden="true"
      >
        {{ (driftCount ?? 0) > 9 ? '9+' : driftCount }}
      </span>
      <!-- 更新角标 -->
      <span
        v-if="item.value === 'settings' && updateBadgeVisible"
        class="absolute right-[4px] top-[4px] h-1.5 w-1.5 rounded-full bg-destructive ring-2 ring-background"
        aria-hidden="true"
      />
    </button>

    <div class="flex-1" />

    <!-- 收起到灵动岛 -->
    <button
      type="button"
      class="mb-1 flex h-7 w-7 items-center justify-center rounded-lg text-muted-foreground/60 transition-all duration-200 hover:bg-white/6 hover:text-foreground/85"
      title="收起到灵动岛（Esc）"
      aria-label="收起到灵动岛"
      @click="collapseToCapsule"
    >
      <ChevronUp :size="15" />
    </button>

    <!-- 退出应用 -->
    <button
      type="button"
      class="flex h-7 w-7 items-center justify-center rounded-lg text-muted-foreground/60 transition-all duration-200 hover:bg-destructive/20 hover:text-destructive"
      title="退出"
      aria-label="退出"
      @click="handleClose"
    >
      <X :size="14" />
    </button>
  </div>
</template>

<style scoped>
.sidebar {
  background: transparent;
}
</style>