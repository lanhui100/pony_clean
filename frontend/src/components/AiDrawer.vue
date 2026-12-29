<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import {
  Loader2,
  Orbit,
  Send,
  Square,
  Trash2,
} from 'lucide-vue-next'
import AiActionPlanCard from './AiActionPlanCard.vue'
import { useAi } from '../composables/useAi'
import { useMonitor } from '../composables/useMonitor'

const emit = defineEmits<{
  (e: 'open-settings'): void
}>()

const { activeAlert, recentActivities, revertSentinelAction } = useMonitor()

const {
  profiles,
  activeProfileId,
  hasConfiguredProfile,
  sending,
  entries,
  setActiveProfile,
  sendPrompt,
  diagnoseAlert,
  cancelPrompt,
  approvePlan,
  rejectPlan,
  revertPlan,
  clearConversation,
} = useAi()

const promptInput = ref('')
const listRef = ref<HTMLElement | null>(null)
const revertFeedback = ref<Record<string, string>>({})

const QUICK_PROMPTS = [
  '电脑有点卡，帮我看看',
  '为什么内存这么高？',
  '帮我省点电降温',
  'C 盘空间怎么腾出来？',
]

const latestActivities = computed(() =>
  [...recentActivities.value].reverse().slice(0, 3),
)

// 事件驱动：当哨兵捕获新的未自动处理异常且用户已配置大模型时，在每日配额内自动唤醒 AI 诊断
watch(
  activeAlert,
  (alert) => {
    if (!alert || alert.auto_handled) return
    if (!hasConfiguredProfile.value || sending.value) return
    void diagnoseAlert(alert, true)
  },
)

async function handleRevertActivity(act: (typeof latestActivities.value)[number]) {
  try {
    const msg = await revertSentinelAction(act)
    revertFeedback.value = { ...revertFeedback.value, [act.id]: `✓ ${msg}` }
  } catch (e) {
    revertFeedback.value = { ...revertFeedback.value, [act.id]: `✗ ${e}` }
  }
}

const selectedProfileId = computed({
  get: () => activeProfileId.value ?? '',
  set: async (val: string) => {
    if (!val || val === activeProfileId.value) return
    try {
      await setActiveProfile(val)
    } catch {
      // 切换失败忽略
    }
  },
})

watch(
  () => entries.value.length,
  async () => {
    await nextTick()
    if (listRef.value) {
      listRef.value.scrollTop = listRef.value.scrollHeight
    }
  },
)

async function handleSend() {
  const text = promptInput.value.trim()
  if (!text || sending.value || !hasConfiguredProfile.value) return
  promptInput.value = ''
  await sendPrompt(text)
}

function handleQuickPrompt(text: string) {
  promptInput.value = text
  void handleSend()
}

function handleKeydown(e: KeyboardEvent) {
  if (e.key === 'Enter' && !e.shiftKey) {
    e.preventDefault()
    void handleSend()
  }
}
</script>

<template>
  <div class="flex h-full w-full flex-col overflow-hidden">
    <!-- 顶部栏：AI 管家标题 + 模型切换 + 清空 -->
    <header class="mb-2 flex items-center gap-2 px-0.5">
      <div class="flex shrink-0 items-center gap-1.5 text-xs font-semibold text-amber-200">
        <Orbit class="h-3.5 w-3.5" />
        <span>AI 管家</span>
      </div>

      <select
        v-if="profiles.length > 0"
        v-model="selectedProfileId"
        class="min-w-0 flex-1 truncate rounded-full bg-white/[0.06] px-2.5 py-1 text-[10px] text-foreground/90 transition-colors hover:bg-white/[0.09] focus:bg-white/[0.1] focus:outline-none"
        title="切换当前使用的模型"
      >
        <option
          v-for="p in profiles"
          :key="p.id"
          :value="p.id"
          class="bg-[hsl(28_12%_12%)] text-foreground"
        >
          {{ p.name }} · {{ p.model || '未填模型' }}
        </option>
      </select>
      <div v-else class="flex-1" />

      <button
        v-if="entries.length > 0"
        type="button"
        class="flex h-7 w-7 items-center justify-center rounded-xl text-muted-foreground/70 transition-colors hover:bg-white/[0.08] hover:text-foreground"
        title="清空对话"
        @click="clearConversation"
      >
        <Trash2 class="h-3.5 w-3.5" />
      </button>
    </header>

    <!-- 对话内容区 -->
    <div
      ref="listRef"
      data-drag-ignore
      class="scrollbar-none flex-1 space-y-3 overflow-y-auto px-0.5 py-1"
    >
      <!-- 近期管家护航动态（不依赖大模型也能展示本地哨兵护航记录） -->
      <div
        v-if="latestActivities.length > 0"
        class="space-y-1.5 rounded-2xl bg-white/[0.04] p-2.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
      >
        <div class="flex items-center justify-between text-[10px] font-medium text-muted-foreground/85">
          <span>近期管家动态</span>
          <span class="tabular-nums text-muted-foreground/60">{{ recentActivities.length }} 条</span>
        </div>
        <div
          v-for="act in latestActivities"
          :key="act.id"
          class="rounded-xl bg-white/[0.03] px-2.5 py-1.5"
        >
          <div class="flex items-center justify-between gap-2 text-[11px]">
            <span class="truncate font-medium text-foreground/90">{{ act.title }}</span>
            <div class="flex shrink-0 items-center gap-1">
              <button
                v-if="act.auto_handled && (act.action.type === 'enable_eco_mode' || act.action.type === 'switch_power_plan')"
                type="button"
                class="rounded-md bg-white/[0.08] px-1.5 py-px text-[9px] text-muted-foreground/90 transition-colors hover:bg-white/[0.15] hover:text-foreground"
                @click="handleRevertActivity(act)"
              >
                撤销
              </button>
              <button
                v-else-if="!act.auto_handled && hasConfiguredProfile"
                type="button"
                class="rounded-md bg-amber-400/20 px-1.5 py-px text-[9px] font-medium text-amber-200 transition-colors hover:bg-amber-400/30 disabled:opacity-50"
                :disabled="sending"
                @click="diagnoseAlert(act, false)"
              >
                AI 诊断
              </button>
              <span
                class="rounded-full px-1.5 py-px text-[9px] font-medium"
                :class="act.auto_handled ? 'bg-success/15 text-success' : 'bg-warning/15 text-warning'"
              >
                {{ act.auto_handled ? '已自动处理' : '提醒' }}
              </span>
            </div>
          </div>
          <p class="mt-0.5 text-[10px] leading-snug text-muted-foreground/75">
            {{ revertFeedback[act.id] || act.auto_result || act.message }}
          </p>
        </div>
      </div>

      <!-- 未配置模型极简引导状态 -->
      <div
        v-if="!hasConfiguredProfile"
        class="flex h-full flex-col items-center justify-center px-3 text-center"
      >
        <div
          class="w-full rounded-2xl bg-white/[0.045] px-5 py-6 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
        >
          <div
            class="mx-auto mb-3 flex h-10 w-10 items-center justify-center rounded-2xl bg-amber-400/15 text-amber-300 ring-1 ring-amber-300/20"
          >
            <Orbit class="h-5 w-5" />
          </div>
          <p class="text-xs font-semibold text-foreground/95">
            配置一个大模型即可启用 AI 管家
          </p>
          <p class="mt-1.5 text-[11px] leading-relaxed text-muted-foreground/80">
            支持 OpenAI、DeepSeek、Claude 或本地 Ollama，帮你排查卡顿、清理垃圾与系统净化，所有改动均需亲自确认。
          </p>
          <button
            type="button"
            class="mt-4 inline-flex h-8 items-center justify-center rounded-xl bg-amber-400/20 px-4 text-xs font-semibold text-amber-100 transition-colors hover:bg-amber-400/30 active:scale-[0.98]"
            @click="emit('open-settings')"
          >
            前往配置模型
          </button>
        </div>
      </div>

      <!-- 空态欢迎卡 + 快捷问题胶囊 -->
      <div v-else-if="entries.length === 0" class="space-y-3.5 pt-1">
        <div
          class="rounded-2xl bg-white/[0.045] p-3.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
        >
          <p class="text-xs font-semibold text-foreground/95">你好，有什么可以帮你？</p>
          <p class="mt-1 text-[11px] leading-relaxed text-muted-foreground/80">
            我可以帮你查卡顿、清垃圾、关广告。所有系统改动都会先给你确认，放心使用。
          </p>
        </div>

        <div class="space-y-2">
          <p class="px-1 text-[10px] text-muted-foreground/65">点一下就能问</p>
          <div class="flex flex-wrap gap-2">
            <button
              v-for="(q, idx) in QUICK_PROMPTS"
              :key="idx"
              type="button"
              class="rounded-full bg-white/[0.055] px-3 py-1.5 text-[11px] text-foreground/90 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] transition-all hover:bg-amber-400/15 hover:text-amber-100 active:scale-[0.98]"
              @click="handleQuickPrompt(q)"
            >
              {{ q }}
            </button>
          </div>
        </div>
      </div>

      <!-- 消息流 -->
      <div v-for="entry in entries" :key="entry.id" class="space-y-1">
        <div
          v-if="entry.role === 'user'"
          class="ml-8 rounded-2xl rounded-tr-sm bg-amber-400/15 px-3 py-2 text-[11px] leading-relaxed text-amber-100"
        >
          {{ entry.text }}
        </div>

        <div
          v-else
          class="mr-2 rounded-2xl rounded-tl-sm bg-white/[0.045] px-3 py-2.5 text-[11px] leading-relaxed text-foreground/90 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
        >
          <div class="mb-1 flex items-center justify-between text-[9px] text-muted-foreground/65">
            <span class="inline-flex items-center gap-1">
              <Orbit class="h-2.5 w-2.5 text-amber-300/80" />
              <span>AI 管家</span>
            </span>
            <div class="flex items-center gap-1.5">
              <span v-if="entry.l0CallsUsed" class="rounded-full bg-white/[0.07] px-1.5 py-0.5">
                已查看 {{ entry.l0CallsUsed }} 项状态
              </span>
              <span
                v-if="entry.degradedReadOnly"
                class="rounded-full bg-amber-400/15 px-1.5 py-0.5 text-amber-300"
              >
                仅提供建议
              </span>
            </div>
          </div>

          <p v-if="entry.text" class="whitespace-pre-wrap">{{ entry.text }}</p>
          <p v-if="entry.error && !entry.plan" class="text-[10px] text-destructive">
            {{ entry.error }}
          </p>

          <AiActionPlanCard
            v-if="entry.plan"
            :plan="entry.plan"
            :status="entry.planStatus"
            :execution-report="entry.executionReport"
            :revert-report="entry.revertReport"
            :error="entry.error"
            @approve="(ids) => approvePlan(entry.id, entry.plan!.plan_id, ids)"
            @reject="rejectPlan(entry.id, entry.plan!.plan_id)"
            @revert="revertPlan(entry.id, entry.plan!.plan_id)"
          />
        </div>
      </div>

      <!-- 请求中指示 -->
      <div
        v-if="sending"
        class="flex items-center gap-1.5 px-1 text-[11px] text-amber-300/85"
      >
        <Loader2 class="h-3.5 w-3.5 animate-spin" />
        <span>正在查看电脑状态…</span>
      </div>
    </div>

    <!-- 底部轻盈悬浮输入区 -->
    <footer class="pt-2.5">
      <div
        class="flex items-end gap-2 rounded-2xl bg-white/[0.055] p-1.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] transition-colors focus-within:bg-white/[0.08]"
      >
        <textarea
          v-model="promptInput"
          rows="2"
          :disabled="!hasConfiguredProfile || sending"
          placeholder="说说你想解决什么问题（Enter 发送）"
          class="min-w-0 flex-1 resize-none bg-transparent px-2 py-1 text-[11px] text-foreground placeholder:text-muted-foreground/50 focus:outline-none disabled:opacity-50"
          @keydown="handleKeydown"
        />
        <button
          v-if="sending"
          type="button"
          class="flex h-8 w-8 shrink-0 items-center justify-center rounded-xl bg-destructive/20 text-destructive transition-colors hover:bg-destructive/30"
          title="停止"
          @click="cancelPrompt"
        >
          <Square class="h-3.5 w-3.5" />
        </button>
        <button
          v-else
          type="button"
          class="flex h-8 w-8 shrink-0 items-center justify-center rounded-xl bg-amber-400/20 text-amber-100 transition-colors hover:bg-amber-400/30 disabled:opacity-35"
          :disabled="!hasConfiguredProfile || !promptInput.trim()"
          title="发送"
          @click="handleSend"
        >
          <Send class="h-3.5 w-3.5" />
        </button>
      </div>
    </footer>
  </div>
</template>
