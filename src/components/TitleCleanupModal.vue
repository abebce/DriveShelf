<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { ArrowRight, CheckCircle2, ShieldCheck, Sparkles, X } from 'lucide-vue-next'
import type { CleanupApplyEntry, CleanupProposal } from '../types'

const props = defineProps<{
  mediaType?: 'game' | 'comic'
  loadPreview: () => Promise<CleanupProposal[]>
  applyEntries: (entries: CleanupApplyEntry[]) => Promise<number>
}>()

const isComic = computed(() => props.mediaType === 'comic')

const emit = defineEmits<{
  close: []
}>()

interface EditableRow {
  proposal: CleanupProposal
  checked: boolean
  newTitle: string
  newReview: string
  addCircle: boolean
}

const loading = ref(true)
const applying = ref(false)
const error = ref<string | null>(null)
const rows = ref<EditableRow[]>([])

const selectedRows = computed(() => rows.value.filter((r) => r.checked))
const reviewSplitCount = computed(() => rows.value.filter((r) => r.proposal.proposed_review).length)
const missingCircleCount = computed(
  () => rows.value.filter((r) => r.proposal.proposed_circle_tag).length,
)

function selectAll() {
  rows.value.forEach((r) => {
    r.checked = true
  })
}

function selectOnlyImportant() {
  rows.value.forEach((r) => {
    r.checked = Boolean(r.proposal.proposed_review || r.proposal.proposed_circle_tag)
  })
}

function selectNone() {
  rows.value.forEach((r) => {
    r.checked = false
  })
}

async function handleApply() {
  if (selectedRows.value.length === 0) return
  applying.value = true
  try {
    const entries: CleanupApplyEntry[] = selectedRows.value.map((r) => ({
      item_id: r.proposal.item_id,
      new_title: r.newTitle.trim() || r.proposal.current_title,
      new_summary: r.newReview.trim() || null,
      add_circle_tag: r.addCircle ? r.proposal.proposed_circle_tag : null,
    }))
    await props.applyEntries(entries)
    emit('close')
  } catch (e) {
    error.value = String(e)
  } finally {
    applying.value = false
  }
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && !applying.value) emit('close')
}

onMounted(async () => {
  window.addEventListener('keydown', onKeydown)
  try {
    const proposals = await props.loadPreview()
    rows.value = proposals.map((p) => ({
      proposal: p,
      checked: true,
      newTitle: p.proposed_title,
      newReview: p.proposed_review ?? '',
      addCircle: Boolean(p.proposed_circle_tag),
    }))
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onKeydown)
})
</script>

<template>
  <div
    class="fixed inset-0 z-50 bg-black/70 backdrop-blur-sm flex items-center justify-center p-4 sm:p-6"
    @click.self="!applying && emit('close')"
  >
    <div
      class="w-full max-w-4xl max-h-[86vh] rounded-2xl border border-ds-subtle bg-ds-surface shadow-2xl flex flex-col overflow-hidden"
    >
      <!-- Header -->
      <header class="px-6 py-4 border-b border-ds-hairline flex items-center justify-between gap-4 bg-ds-sidebar/60">
        <div class="flex items-center gap-3 min-w-0">
          <div class="w-9 h-9 rounded-lg bg-[var(--accent-soft)] text-ds-accent flex items-center justify-center shrink-0">
            <Sparkles class="w-4 h-4" />
          </div>
          <div class="min-w-0">
            <h2 class="text-sm font-semibold text-ds-primary">
              {{ isComic ? '一键整理漫画标题与作者 Tag' : '一键整理标题中的评价与缺失社团 Tag' }}
            </h2>
            <p class="text-xs text-ds-secondary mt-0.5 flex items-center gap-1.5">
              <ShieldCheck class="w-3.5 h-3.5 text-emerald-500 shrink-0" />
              <span>仅更新数据库与侧边记录，绝不修改或重命名硬盘上的任何原文件/压缩包</span>
            </p>
          </div>
        </div>
        <button
          type="button"
          class="p-1.5 rounded-lg hover:bg-ds-hover text-ds-muted hover:text-ds-primary transition"
          :disabled="applying"
          @click="emit('close')"
        >
          <X class="w-4 h-4" />
        </button>
      </header>

      <!-- Summary Bar -->
      <div
        v-if="!loading && rows.length > 0"
        class="px-6 py-2.5 border-b border-ds-hairline bg-ds-inset/60 flex flex-wrap items-center justify-between gap-2 text-xs"
      >
        <div class="flex flex-wrap items-center gap-3 text-ds-secondary">
          <span>
            共发现 <strong class="font-mono text-ds-primary">{{ rows.length }}</strong> 条可整理项
          </span>
          <span v-if="reviewSplitCount > 0" class="text-amber-600 dark:text-amber-400">
            含评语拆分 {{ reviewSplitCount }} 项
          </span>
          <span v-if="missingCircleCount > 0" class="text-sky-600 dark:text-sky-400">
            {{ isComic ? `补全作者 Tag ${missingCircleCount} 项` : `缺失社团 Tag ${missingCircleCount} 项` }}
          </span>
        </div>

        <div class="flex items-center gap-1.5">
          <button
            type="button"
            class="px-2 py-1 rounded border border-ds-subtle text-[11px] text-ds-secondary hover:text-ds-primary hover:bg-ds-hover transition"
            @click="selectAll"
          >
            全选
          </button>
          <button
            v-if="!isComic"
            type="button"
            class="px-2 py-1 rounded border border-ds-subtle text-[11px] text-ds-secondary hover:text-ds-primary hover:bg-ds-hover transition"
            @click="selectOnlyImportant"
          >
            仅选含评语与缺社团
          </button>
          <button
            type="button"
            class="px-2 py-1 rounded border border-ds-subtle text-[11px] text-ds-secondary hover:text-ds-primary hover:bg-ds-hover transition"
            @click="selectNone"
          >
            全不选
          </button>
        </div>
      </div>

      <!-- Body -->
      <div class="flex-1 overflow-y-auto p-5">
        <div v-if="loading" class="py-16 text-center text-xs text-ds-muted">
          {{ isComic ? '正在分析漫画库标题与作者标签...' : '正在分析游戏库标题与社团标签...' }}
        </div>

        <div v-else-if="error" class="py-12 text-center text-xs text-rose-500">
          {{ error }}
        </div>

        <div v-else-if="rows.length === 0" class="py-16 flex flex-col items-center gap-2 text-ds-secondary">
          <CheckCircle2 class="w-10 h-10 text-emerald-500 opacity-80" />
          <div class="text-sm font-medium text-ds-primary">
            {{ isComic ? '所有漫画标题与作者标签已很整洁' : '所有游戏标题与社团标签已很整洁' }}
          </div>
          <div class="text-xs text-ds-muted">无需额外整理</div>
        </div>

        <div v-else class="space-y-2.5">
          <div
            v-for="row in rows"
            :key="row.proposal.item_id"
            class="rounded-xl border p-3.5 transition"
            :class="
              row.checked
                ? 'border-ds-subtle bg-ds-inset/70'
                : 'border-ds-hairline bg-ds-surface opacity-55'
            "
          >
            <div class="flex items-start gap-3">
              <input
                v-model="row.checked"
                type="checkbox"
                class="mt-1 rounded border-ds-subtle accent-[var(--accent)] cursor-pointer"
              />
              <div class="flex-1 min-w-0 space-y-2">
                <!-- Original -> Clean Title -->
                <div class="flex flex-wrap items-center gap-2 text-xs">
                  <template v-if="row.newTitle.trim() !== row.proposal.current_title">
                    <span class="text-ds-muted line-through truncate max-w-full select-text">
                      {{ row.proposal.current_title }}
                    </span>
                    <ArrowRight class="w-3.5 h-3.5 text-ds-muted shrink-0" />
                  </template>
                  <span
                    v-else
                    class="shrink-0 text-[11px] px-1.5 py-0.5 rounded bg-ds-surface text-ds-muted border border-ds-hairline"
                  >
                    标题不变
                  </span>
                  <input
                    v-model="row.newTitle"
                    class="flex-1 min-w-[180px] px-2.5 py-1 rounded-md border border-ds-hairline bg-ds-surface text-xs font-semibold text-ds-primary focus:outline-none focus:border-ds-accent select-text"
                  />
                </div>

                <!-- Extracted Review -->
                <div v-if="row.proposal.proposed_review || row.newReview" class="flex items-center gap-2 text-xs">
                  <span class="shrink-0 text-[11px] px-1.5 py-0.5 rounded bg-amber-500/12 text-amber-700 dark:text-amber-300 border border-amber-500/20">
                    移入「我的评价」
                  </span>
                  <input
                    v-model="row.newReview"
                    class="flex-1 min-w-0 px-2.5 py-1 rounded-md border border-ds-hairline bg-ds-surface text-xs text-ds-secondary focus:outline-none focus:border-ds-accent select-text"
                  />
                </div>

                <!-- Missing Circle Tag -->
                <div v-if="row.proposal.proposed_circle_tag" class="flex items-center gap-2 text-xs">
                  <label class="inline-flex items-center gap-1.5 cursor-pointer">
                    <input
                      v-model="row.addCircle"
                      type="checkbox"
                      class="rounded border-ds-subtle accent-[var(--accent)]"
                    />
                    <span class="text-[11px] px-2 py-0.5 rounded-full bg-sky-500/12 text-sky-700 dark:text-sky-300 border border-sky-500/20">
                      + 补全社团/作者 Tag：{{ row.proposal.proposed_circle_tag }}
                    </span>
                  </label>
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>

      <!-- Footer -->
      <footer class="px-6 py-3.5 border-t border-ds-hairline bg-ds-sidebar/60 flex items-center justify-between">
        <span class="text-xs text-ds-muted">
          已勾选 <strong class="font-mono text-ds-primary">{{ selectedRows.length }}</strong> / {{ rows.length }} 项
        </span>
        <div class="flex items-center gap-2">
          <button
            type="button"
            class="px-3.5 py-2 rounded-lg text-xs text-ds-secondary hover:bg-ds-hover transition"
            :disabled="applying"
            @click="emit('close')"
          >
            取消
          </button>
          <button
            type="button"
            class="px-4 py-2 rounded-lg text-xs font-semibold bg-ds-accent hover:bg-ds-accent-hover text-white disabled:opacity-40 transition"
            :disabled="applying || selectedRows.length === 0"
            @click="handleApply"
          >
            {{ applying ? '正在写入...' : `确认整理 (${selectedRows.length})` }}
          </button>
        </div>
      </footer>
    </div>
  </div>
</template>
