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
import { Button } from './ui/button'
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
  '电脑最近有点卡顿发烫，帮我查一下高占用进程和可释放空间',
  '帮我整理闲置内存并清理安全垃圾缓存',
  '检查当前可关闭的 Win11 广告与遥测优化项',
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
      class="absolute inset-y-0 right-0 left-[48px] z-40 flex flex-col border-l border-white/10 bg-[hsl(28_12%_10%/0.96)] backdrop-blur-xl"
    >
      <!-- 顶部栏：标题 + 快速切换 Provider/Model Profile -->
      <header class="flex items-center gap-2 border-b border-white/10 px-3 py-2.5">
        <div class="flex items-center gap-1.5 text-xs font-semibold text-amber-200">
          <Sparkles class="h-3.5 w-3.5" />
          <span>AI 副驾</span>
        </div>

        <select
          v-if="profiles.length > 0"
          v-model="selectedProfileId"
          class="min-w-0 flex-1 truncate rounded-md border border-white/10 bg-white/5 px-2 py-1 text-[10px] text-foreground/90 focus:border-amber-300/40 focus:outline-none"
          title="快速切换 AI 模型配置档"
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
          class="flex h-6 w-6 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-white/8 hover:text-foreground"
          title="清空对话"
          @click="clearConversation"
        >
          <Trash2 class="h-3 w-3" />
        </button>

        <button
          type="button"
          class="flex h-6 w-6 items-center justify-center rounded text-muted-foreground/60 transition-colors hover:bg-white/8 hover:text-foreground"
          title="关闭 AI 副驾"
          @click="closeDrawer"
        >
          <X class="h-3.5 w-3.5" />
        </button>
      </header>

      <!-- 对话内容区 -->
      <div
        ref="listRef"
        class="scrollbar-none flex-1 space-y-3 overflow-y-auto px-3 py-3"
      >
        <!-- 未配置 Profile 引导 -->
        <div
          v-if="!activeProfile"
          class="rounded-lg border border-amber-300/20 bg-amber-400/8 p-3 text-center text-[11px]"
        >
          <Bot class="mx-auto mb-1.5 h-5 w-5 text-amber-300/80" />
          <p class="text-foreground/90">尚未配置激活的 AI 模型</p>
          <p class="mt-1 text-[10px] text-muted-foreground/75">
            请先在「设置 → AI 模型接入」中添加 OpenAI / DeepSeek / Ollama 等模型配置档
          </p>
          <Button
            size="sm"
            variant="ghost"
            class="mt-2 h-6 bg-amber-400/15 px-2.5 text-[10px] text-amber-200 hover:bg-amber-400/25"
            @click="emit('open-settings')"
          >
            前往配置
          </Button>
        </div>

        <!-- 空态快捷提问 -->
        <div v-else-if="entries.length === 0" class="space-y-2.5 pt-2">
          <div class="rounded-lg border border-white/8 bg-white/[0.03] p-2.5 text-[11px] text-muted-foreground/85">
            <p class="font-medium text-foreground/90">受控执行模式已就绪</p>
            <p class="mt-1 text-[10px] leading-relaxed">
              我可先用只读探针排查 CPU/内存/磁盘与 Win11 优化状态；所有写操作都会先生成行动计划卡片，经你勾选确认后才会执行。
            </p>
          </div>
          <div class="space-y-1.5">
            <p class="text-[10px] text-muted-foreground/60">试试这样问：</p>
            <button
              v-for="(q, idx) in QUICK_PROMPTS"
              :key="idx"
              type="button"
              class="block w-full rounded-md border border-white/8 bg-white/[0.03] px-2.5 py-1.5 text-left text-[11px] text-foreground/85 transition-colors hover:border-amber-300/30 hover:bg-amber-400/8"
              @click="handleQuickPrompt(q)"
            >
              {{ q }}
            </button>
          </div>
        </div>

        <!-- 消息流 -->
        <div v-for="entry in entries" :key="entry.id" class="space-y-1">
          <div
            v-if="entry.role === 'user'"
            class="ml-8 rounded-lg bg-amber-400/15 px-2.5 py-1.5 text-[11px] leading-relaxed text-amber-100"
          >
            {{ entry.text }}
          </div>

          <div
            v-else
            class="mr-3 rounded-lg border border-white/8 bg-white/[0.04] px-2.5 py-2 text-[11px] leading-relaxed text-foreground/90"
          >
            <div class="mb-1 flex items-center justify-between text-[9px] text-muted-foreground/65">
              <span>AI 副驾</span>
              <div class="flex items-center gap-1.5">
                <span v-if="entry.l0CallsUsed" class="rounded bg-white/8 px-1 py-0.5">
                  已排查 {{ entry.l0CallsUsed }} 项只读指标
                </span>
                <span
                  v-if="entry.degradedReadOnly"
                  class="rounded bg-amber-400/15 px-1 py-0.5 text-amber-300"
                >
                  只读建议模式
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
          class="flex items-center gap-1.5 px-1 text-[10px] text-amber-300/85"
        >
          <Loader2 class="h-3 w-3 animate-spin" />
          <span>正在排查系统状态并生成建议…</span>
        </div>
      </div>

      <!-- 底部输入栏 -->
      <footer class="border-t border-white/10 p-2.5">
        <div class="flex items-end gap-1.5">
          <textarea
            v-model="promptInput"
            rows="2"
            :disabled="!activeProfile || sending"
            placeholder="输入诊断或优化需求（Enter 发送，Shift+Enter 换行）"
            class="min-w-0 flex-1 resize-none rounded-md border border-white/10 bg-white/5 px-2 py-1.5 text-[11px] text-foreground placeholder:text-muted-foreground/50 focus:border-amber-300/40 focus:outline-none disabled:opacity-50"
            @keydown="handleKeydown"
          />
          <Button
            v-if="sending"
            size="icon-sm"
            variant="ghost"
            class="h-8 w-8 shrink-0 bg-destructive/20 text-destructive hover:bg-destructive/30"
            title="取消当前请求"
            @click="cancelPrompt"
          >
            <Square class="h-3.5 w-3.5" />
          </Button>
          <Button
            v-else
            size="icon-sm"
            variant="ghost"
            class="h-8 w-8 shrink-0 bg-amber-400/20 text-amber-200 hover:bg-amber-400/30 disabled:opacity-40"
            :disabled="!activeProfile || !promptInput.trim()"
            title="发送"
            @click="handleSend"
          >
            <Send class="h-3.5 w-3.5" />
          </Button>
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
