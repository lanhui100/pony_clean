<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import {
  AlertTriangle,
  CheckCircle2,
  Loader2,
  RotateCcw,
  ShieldAlert,
  ShieldCheck,
  XCircle,
} from 'lucide-vue-next'
import { Button } from './ui/button'
import type {
  ActionPlan,
  PlanExecutionReport,
  PlanRevertReport,
} from '../types/ipc'

const props = defineProps<{
  plan: ActionPlan
  status?: 'pending' | 'executing' | 'executed' | 'rejected' | 'reverted'
  executionReport?: PlanExecutionReport | null
  revertReport?: PlanRevertReport | null
  error?: string | null
}>()

const emit = defineEmits<{
  (e: 'approve', selectedStepIds: string[]): void
  (e: 'reject'): void
  (e: 'revert'): void
}>()

const selectedIds = ref<string[]>(props.plan.steps.map((s) => s.step_id))
const nowMs = ref(Date.now())
const reverting = ref(false)
let ticker: ReturnType<typeof setInterval> | null = null

watch(
  () => props.plan.plan_id,
  () => {
    selectedIds.value = props.plan.steps.map((s) => s.step_id)
  },
)

const isPending = computed(() => !props.status || props.status === 'pending')
const isExecuting = computed(() => props.status === 'executing')
const isExecuted = computed(() => props.status === 'executed')
const isRejected = computed(() => props.status === 'rejected')
const isReverted = computed(() => props.status === 'reverted')

const remainingSecs = computed(() =>
  Math.max(0, Math.ceil((props.plan.expires_at_ms - nowMs.value) / 1000)),
)
const isExpired = computed(() => isPending.value && remainingSecs.value <= 0)

const blockedNotices = computed(() => props.plan.blocked_notices ?? [])
const hasExecutableSteps = computed(() => props.plan.steps.length > 0)
const selectedRequiresUac = computed(() =>
  props.plan.steps.some((s) => selectedIds.value.includes(s.step_id) && s.requires_uac),
)

function toggleStep(stepId: string) {
  if (!isPending.value) return
  if (selectedIds.value.includes(stepId)) {
    selectedIds.value = selectedIds.value.filter((id) => id !== stepId)
  } else {
    selectedIds.value = [...selectedIds.value, stepId]
  }
}

function handleApprove() {
  if (!isPending.value || isExpired.value || selectedIds.value.length === 0) return
  emit('approve', [...selectedIds.value])
}

async function handleRevert() {
  if (reverting.value || !isExecuted.value || !props.executionReport?.reversible) return
  reverting.value = true
  emit('revert')
  setTimeout(() => {
    reverting.value = false
  }, 600)
}

onMounted(() => {
  ticker = setInterval(() => {
    nowMs.value = Date.now()
  }, 1000)
})

onUnmounted(() => {
  if (ticker) clearInterval(ticker)
})
</script>

<template>
  <div class="mt-2 rounded-lg border border-white/10 bg-black/25 p-2.5 text-[11px]">
    <!-- 顶部状态条 -->
    <div class="mb-2 flex items-center justify-between gap-2">
      <div class="flex items-center gap-1.5 font-medium text-foreground/90">
        <ShieldCheck class="h-3.5 w-3.5 text-amber-300" />
        <span>行动计划</span>
        <span
          v-if="selectedRequiresUac && isPending"
          class="rounded bg-amber-400/15 px-1.5 py-0.5 text-[9px] text-amber-300"
        >
          含 UAC 提权
        </span>
      </div>
      <span
        v-if="isPending && hasExecutableSteps"
        class="tabular-nums text-[10px]"
        :class="isExpired ? 'text-destructive' : 'text-muted-foreground/70'"
      >
        {{ isExpired ? '已过期，请重新生成' : `${remainingSecs}s 后失效` }}
      </span>
      <span v-else-if="isExecuting" class="flex items-center gap-1 text-[10px] text-amber-300">
        <Loader2 class="h-3 w-3 animate-spin" />
        执行中…
      </span>
      <span v-else-if="isExecuted" class="text-[10px] text-success">已执行</span>
      <span v-else-if="isReverted" class="text-[10px] text-amber-300">已撤销</span>
      <span v-else-if="isRejected" class="text-[10px] text-muted-foreground/60">已拒绝</span>
    </div>

    <!-- L3 硬拦截透明提示（绝不提供任何绕过按钮） -->
    <div
      v-if="blockedNotices.length > 0"
      class="mb-2 rounded-md border border-destructive/30 bg-destructive/10 p-2 text-[10px] text-destructive"
    >
      <div class="flex items-center gap-1 font-medium">
        <ShieldAlert class="h-3.5 w-3.5 shrink-0" />
        <span>已拦截 {{ blockedNotices.length }} 项受保护系统操作（L3 红线不可绕过）</span>
      </div>
      <ul class="mt-1 space-y-0.5 pl-4 text-destructive/90">
        <li v-for="(notice, idx) in blockedNotices" :key="idx" class="list-disc">
          {{ notice.message }}
        </li>
      </ul>
    </div>

    <!-- 待确认步骤列表（每步独立复选框） -->
    <div v-if="hasExecutableSteps" class="space-y-1.5">
      <label
        v-for="step in plan.steps"
        :key="step.step_id"
        class="flex cursor-pointer items-start gap-2 rounded-md border border-white/6 bg-white/[0.03] px-2 py-1.5 transition-colors"
        :class="isPending ? 'hover:bg-white/[0.06]' : 'cursor-default opacity-85'"
      >
        <input
          type="checkbox"
          class="mt-0.5 h-3.5 w-3.5 shrink-0 accent-amber-400"
          :checked="selectedIds.includes(step.step_id)"
          :disabled="!isPending || isExpired"
          @change="toggleStep(step.step_id)"
        />
        <div class="min-w-0 flex-1">
          <div class="flex flex-wrap items-center gap-1">
            <span class="font-medium text-foreground/95">{{ step.title }}</span>
            <!-- 风险徽章 -->
            <span
              v-if="step.tier === 'l1_safe_write'"
              class="rounded bg-emerald-500/15 px-1 py-0.5 text-[9px] text-emerald-300"
            >
              🟢 安全
            </span>
            <span
              v-else
              class="rounded bg-amber-400/15 px-1 py-0.5 text-[9px] text-amber-300"
            >
              🟡 需确认
            </span>
            <!-- UAC 标记 -->
            <span
              v-if="step.requires_uac"
              class="rounded bg-orange-500/15 px-1 py-0.5 text-[9px] text-orange-300"
            >
              UAC
            </span>
            <!-- 可撤销标记 -->
            <span
              class="rounded px-1 py-0.5 text-[9px]"
              :class="
                step.reversible
                  ? 'bg-sky-500/15 text-sky-300'
                  : 'bg-white/8 text-muted-foreground/70'
              "
            >
              {{ step.reversible ? '可撤销' : '不可撤销' }}
            </span>
          </div>
          <p class="mt-0.5 text-[10px] leading-relaxed text-muted-foreground/80">
            {{ step.description }}
          </p>
        </div>
      </label>
    </div>

    <!-- 错误提示 -->
    <div
      v-if="error"
      class="mt-2 flex items-start gap-1.5 rounded-md bg-destructive/15 px-2 py-1.5 text-[10px] text-destructive"
    >
      <XCircle class="mt-0.5 h-3 w-3 shrink-0" />
      <span>{{ error }}</span>
    </div>

    <!-- 执行结果与 TOCTOU 跳过提示 -->
    <div v-if="executionReport" class="mt-2 space-y-1 border-t border-white/8 pt-2">
      <div
        v-for="res in executionReport.step_results"
        :key="res.step_id"
        class="flex items-start gap-1.5 text-[10px]"
        :class="res.success ? 'text-emerald-300/90' : 'text-destructive'"
      >
        <CheckCircle2 v-if="res.success" class="mt-0.5 h-3 w-3 shrink-0" />
        <XCircle v-else class="mt-0.5 h-3 w-3 shrink-0" />
        <div class="min-w-0 flex-1">
          <span>{{ res.message }}</span>
          <span
            v-if="res.snapshot_id"
            class="ml-1 text-[9px] text-muted-foreground/70"
          >
            (快照 {{ res.snapshot_id }})
          </span>
        </div>
      </div>

      <div
        v-for="skip in executionReport.skipped_toctou ?? []"
        :key="skip.step_id"
        class="flex items-start gap-1.5 text-[10px] text-amber-300/90"
      >
        <AlertTriangle class="mt-0.5 h-3 w-3 shrink-0" />
        <span>{{ skip.reason }}</span>
      </div>
    </div>

    <!-- 撤销结果 -->
    <div v-if="revertReport" class="mt-2 space-y-0.5 border-t border-white/8 pt-2 text-[10px] text-sky-300/90">
      <p v-for="(msg, i) in revertReport.messages" :key="i">✓ {{ msg }}</p>
    </div>

    <!-- 操作按钮区 -->
    <div
      v-if="isPending && hasExecutableSteps"
      class="mt-2.5 flex items-center justify-end gap-1.5 border-t border-white/8 pt-2"
    >
      <Button size="sm" variant="ghost" class="h-6 px-2 text-[10px]" @click="emit('reject')">
        取消
      </Button>
      <Button
        size="sm"
        class="h-6 bg-amber-400/20 px-2.5 text-[10px] text-amber-200 hover:bg-amber-400/30"
        :disabled="isExpired || selectedIds.length === 0"
        @click="handleApprove"
      >
        确认执行 ({{ selectedIds.length }})
      </Button>
    </div>

    <!-- 执行完成后的「撤销本次优化」按钮 -->
    <div
      v-else-if="isExecuted && executionReport?.reversible"
      class="mt-2 flex items-center justify-end border-t border-white/8 pt-2"
    >
      <Button
        size="sm"
        variant="ghost"
        class="h-6 gap-1 px-2 text-[10px] text-sky-300 hover:bg-sky-500/15"
        :disabled="reverting"
        @click="handleRevert"
      >
        <RotateCcw class="h-3 w-3" />
        <span>撤销本次优化</span>
      </Button>
    </div>
  </div>
</template>
