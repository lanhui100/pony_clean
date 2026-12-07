<script setup lang="ts">
import { AlertCircle } from 'lucide-vue-next'
import { Button } from './ui/button'
import type { LargeFile } from '../types/ipc'
import { formatBytes, fileName } from '../lib/format'

export interface DialogBreakdownItem {
  category: string
  label: string
  color: string
  files: number
  totalBytes: number
}

defineProps<{
  showConfirmDialog: boolean
  dialogBreakdown: DialogBreakdownItem[]
  dialogHasConfirm: boolean
  dialogCount: number
  dialogBytes: number
  pendingLargeFiles: LargeFile[] | null
  dialogLargeConfirmCount: number
  dialogLargeCount: number
  dialogLargeBytes: number
  kindColors: Record<string, string>
  showRecycleDialog: boolean
}>()

const emit = defineEmits<{
  'cancel-clean': []
  'confirm-clean': []
  'cancel-large': []
  'confirm-large': []
  'cancel-recycle': []
  'confirm-recycle': []
}>()
</script>

<template>
  <!-- ═══ 清理确认弹窗（一键 / 高级共用） ═══ -->
  <Transition name="overlay">
    <div
      v-if="showConfirmDialog"
      class="absolute inset-0 z-20 flex items-center justify-center bg-background/80 backdrop-blur-sm"
    >
      <div class="mx-4 w-full max-w-xs rounded-lg border bg-card p-4 shadow-lg">
        <h4 class="text-sm font-medium">确认清理</h4>

        <div v-if="dialogBreakdown.length > 0" class="mt-3 space-y-1">
          <div
            v-for="group in dialogBreakdown"
            :key="group.category"
            class="flex items-center gap-2 text-[11px]"
          >
            <span :class="['h-2 w-2 rounded-full shrink-0', group.color]" />
            <span class="text-muted-foreground">{{ group.label }}</span>
            <span class="ml-auto text-foreground/80">{{ group.files }} 项</span>
            <span class="tabular-nums text-foreground/80">{{ formatBytes(group.totalBytes) }}</span>
          </div>
        </div>

        <div
          v-if="dialogHasConfirm"
          class="mt-3 flex items-center gap-1.5 rounded bg-warning/10 px-2 py-1.5 text-[11px] text-warning"
        >
          <AlertCircle class="h-3.5 w-3.5 shrink-0" />
          <span>包含需谨慎确认的项目（如旧下载文件）</span>
        </div>

        <p class="mt-3 text-[11px] text-muted-foreground">
          即将永久删除
          <span class="font-medium text-foreground/80">{{ dialogCount }}</span> 项
          (<span class="font-medium text-foreground/80">{{ formatBytes(dialogBytes) }}</span>)，
          此操作不可撤销。
        </p>

        <div class="mt-4 flex justify-end gap-2">
          <Button variant="outline" size="sm" @click="emit('cancel-clean')">取消</Button>
          <Button variant="destructive" size="sm" @click="emit('confirm-clean')">确认删除</Button>
        </div>
      </div>
    </div>
  </Transition>

  <!-- ═══ 大文件删除确认弹窗 ═══ -->
  <Transition name="overlay">
    <div
      v-if="pendingLargeFiles"
      class="absolute inset-0 z-20 flex items-center justify-center bg-background/80 backdrop-blur-sm"
    >
      <div class="mx-4 w-full max-w-xs rounded-lg border bg-card p-4 shadow-lg">
        <h4 class="text-sm font-medium">确认删除大文件</h4>

        <div class="mt-3 max-h-36 space-y-0.5 overflow-y-auto">
          <div
            v-for="f in pendingLargeFiles.slice(0, 5)"
            :key="f.path"
            class="flex items-center gap-2 text-[11px]"
          >
            <span :class="['h-2 w-2 rounded-full shrink-0', kindColors[f.kind] || 'bg-cat-gray']" />
            <span class="truncate text-foreground/90" :title="f.path">{{ fileName(f.path) }}</span>
            <span class="ml-auto shrink-0 tabular-nums text-muted-foreground">{{ formatBytes(f.size_bytes) }}</span>
          </div>
          <p v-if="pendingLargeFiles.length > 5" class="text-[10px] text-muted-foreground">
            等 {{ pendingLargeFiles.length - 5 }} 项
          </p>
        </div>

        <div
          v-if="dialogLargeConfirmCount > 0"
          class="mt-3 flex items-center gap-1.5 rounded bg-warning/10 px-2 py-1.5 text-[11px] text-warning"
        >
          <AlertCircle class="h-3.5 w-3.5 shrink-0" />
          <span>{{ dialogLargeConfirmCount }} 项为安装包/程序或应用数据，可能是正在使用的程序</span>
        </div>

        <p class="mt-3 text-[11px] text-muted-foreground">
          即将永久删除
          <span class="font-medium text-foreground/80">{{ dialogLargeCount }}</span> 个文件
          (<span class="font-medium text-foreground/80">{{ formatBytes(dialogLargeBytes) }}</span>)，
          此操作不可撤销。
        </p>

        <div class="mt-4 flex justify-end gap-2">
          <Button variant="outline" size="sm" @click="emit('cancel-large')">取消</Button>
          <Button variant="destructive" size="sm" @click="emit('confirm-large')">确认删除</Button>
        </div>
      </div>
    </div>
  </Transition>

  <!-- ═══ 清空回收站确认弹窗 ═══ -->
  <Transition name="overlay">
    <div
      v-if="showRecycleDialog"
      class="absolute inset-0 z-20 flex items-center justify-center bg-background/80 backdrop-blur-sm"
    >
      <div class="mx-4 w-full max-w-xs rounded-lg border bg-card p-4 shadow-lg">
        <h4 class="text-sm font-medium">清空回收站</h4>
        <p class="mt-3 text-[11px] text-muted-foreground">
          回收站中所有文件将被永久删除，此操作不可撤销。
        </p>
        <div class="mt-4 flex justify-end gap-2">
          <Button variant="outline" size="sm" @click="emit('cancel-recycle')">取消</Button>
          <Button variant="destructive" size="sm" @click="emit('confirm-recycle')">确认清空</Button>
        </div>
      </div>
    </div>
  </Transition>
</template>
