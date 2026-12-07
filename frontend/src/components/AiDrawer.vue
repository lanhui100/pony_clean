<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import {
  Bot,
  Loader2,
  Send,
  Sparkles,
  Square,
  Trash2,
  X,
} from 'lucide-vue-next'
import AiActionPlanCard from './AiActionPlanCard.vue'
import { useAi } from '../composables/useAi'

const emit = defineEmits<{
  (e: 'open-settings'): void
}>()

const {
  profiles,
  activeProfileId,
  activeProfile,
  drawerOpen,
  sending,
  entries,
  setActiveProfile,
  sendPrompt,
  cancelPrompt,
  approvePlan,
  rejectPlan,
  revertPlan,
  clearConversation,
  closeDrawer,
} = useAi()

const promptInput = ref('')
const listRef = ref<HTMLElement | null>(null)

const QUICK_PROMPTS = [
  '电脑有点卡，帮我看看',
  '清理安全垃圾',
  '关掉 Win11 广告',
]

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
  if (!text || sending.value || !activeProfile.value) return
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
  <Transition name="drawer">
    <div
      v-if="drawerOpen"
      data-drag-ignore
      class="absolute inset-y-0 right-0 left-[48px] z-40 flex flex-col bg-[hsl(28_12%_10%/0.95)] shadow-[-12px_0_32px_rgba(0,0,0,0.45)] backdrop-blur-2xl"
    >
      <!-- 顶部栏：轻盈无硬线框 -->
      <header class="flex items-center gap-2 px-3.5 py-3">
        <div class="flex shrink-0 items-center gap-1.5 text-xs font-semibold text-amber-200">
          <Sparkles class="h-3.5 w-3.5" />
          <span>AI 助手</span>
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

        <button
          type="button"
          class="flex h-7 w-7 items-center justify-center rounded-xl text-muted-foreground/70 transition-colors hover:bg-white/[0.08] hover:text-foreground"
          title="关闭 AI 助手"
          @click="closeDrawer"
        >
          <X class="h-4 w-4" />
        </button>
      </header>

      <!-- 对话内容区 -->
      <div
        ref="listRef"
        class="scrollbar-none flex-1 space-y-3 overflow-y-auto px-3.5 py-1"
      >
        <!-- 未配置引导卡片 -->
        <div
          v-if="!activeProfile"
          class="rounded-2xl bg-amber-400/10 p-4 text-center shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
        >
          <Bot class="mx-auto mb-2 h-6 w-6 text-amber-300/85" />
          <p class="text-xs font-medium text-foreground/95">先完成一次简单配置</p>
          <p class="mt-1 text-[11px] leading-relaxed text-muted-foreground/80">
            在「设置 → AI 智能助手」中选择服务商并填入密钥，即可随时对话优化电脑
          </p>
          <button
            type="button"
            class="mt-3 inline-flex h-8 items-center justify-center rounded-xl bg-amber-400/20 px-4 text-xs font-semibold text-amber-100 transition-colors hover:bg-amber-400/30"
            @click="emit('open-settings')"
          >
            前往设置
          </button>
        </div>

        <!-- 空态欢迎卡 + 傻瓜式快捷问题胶囊 -->
        <div v-else-if="entries.length === 0" class="space-y-3.5 pt-2">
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
            class="mr-3 rounded-2xl rounded-tl-sm bg-white/[0.045] px-3 py-2.5 text-[11px] leading-relaxed text-foreground/90 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
          >
            <div class="mb-1 flex items-center justify-between text-[9px] text-muted-foreground/65">
              <span>AI 助手</span>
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
      <footer class="p-3">
        <div
          class="flex items-end gap-2 rounded-2xl bg-white/[0.055] p-1.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] transition-colors focus-within:bg-white/[0.08]"
        >
          <textarea
            v-model="promptInput"
            rows="2"
            :disabled="!activeProfile || sending"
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
            :disabled="!activeProfile || !promptInput.trim()"
            title="发送"
            @click="handleSend"
          >
            <Send class="h-3.5 w-3.5" />
          </button>
        </div>
      </footer>
    </div>
  </Transition>
</template>

<style scoped>
.drawer-enter-active,
.drawer-leave-active {
  transition: opacity 0.16s ease, transform 0.18s ease;
}
.drawer-enter-from,
.drawer-leave-to {
  opacity: 0;
  transform: translateX(18px);
}
</style>
