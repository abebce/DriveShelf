<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { CheckCircle2, Layers, ShieldCheck, Sparkles, X } from 'lucide-vue-next'
import type { ComicVolumeGroupApplyEntry, ComicVolumeGroupProposal } from '../types'

const props = defineProps<{
  loadPreview: () => Promise<ComicVolumeGroupProposal[]>
  applyEntries: (entries: ComicVolumeGroupApplyEntry[]) => Promise<number>
}>()

const emit = defineEmits<{
  close: []
}>()

interface EditableGroup {
  proposal: ComicVolumeGroupProposal
  checked: boolean
  title: string
}

const loading = ref(true)
const applying = ref(false)
const error = ref<string | null>(null)
const rows = ref<EditableGroup[]>([])

const selectedRows = computed(() => rows.value.filter((r) => r.checked))
const appendCount = computed(
  () => rows.value.filter((r) => r.proposal.existing_collection_id).length,
)
const newCount = computed(
  () => rows.value.filter((r) => !r.proposal.existing_collection_id).length,
)

function selectAll() {
  rows.value.forEach((r) => {
    r.checked = true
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
    const entries: ComicVolumeGroupApplyEntry[] = selectedRows.value.map((r) => {
      const targetIds = r.proposal.existing_collection_id
        ? r.proposal.members.filter((m) => !m.already_in_collection).map((m) => m.item_id)
        : r.proposal.members.map((m) => m.item_id)
      return {
        existing_collection_id: r.proposal.existing_collection_id,
        title: r.title.trim() || r.proposal.suggested_title,
        item_ids: targetIds,
        author_tag: r.proposal.author_tag,
      }
    })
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
      title: p.suggested_title,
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
      <header class="px-6 py-4 border-b border-ds-hairline flex items-center justify-between gap-4 bg-ds-sidebar/60">
        <div class="flex items-center gap-3 min-w-0">
          <div class="w-9 h-9 rounded-lg bg-sky-500/15 text-sky-400 flex items-center justify-center shrink-0">
            <Layers class="w-4 h-4" />
          </div>
          <div class="min-w-0">
            <h2 class="text-sm font-semibold text-ds-primary">自动识别并合并同系列漫画分卷</h2>
            <p class="text-xs text-ds-secondary mt-0.5 flex items-center gap-1.5">
              <ShieldCheck class="w-3.5 h-3.5 text-emerald-500 shrink-0" />
              <span>无需建文件夹或改名，仅在书架合并为合集卡片，绝不移动硬盘上的压缩包</span>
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

      <div
        v-if="!loading && rows.length > 0"
        class="px-6 py-2.5 border-b border-ds-hairline bg-ds-inset/60 flex flex-wrap items-center justify-between gap-2 text-xs"
      >
        <div class="flex flex-wrap items-center gap-3 text-ds-secondary">
          <span>
            共识别出 <strong class="font-mono text-ds-primary">{{ rows.length }}</strong> 组可合并漫画
          </span>
          <span v-if="appendCount > 0" class="text-emerald-600 dark:text-emerald-400">
            追加到已有合集 {{ appendCount }} 组
          </span>
          <span v-if="newCount > 0" class="text-sky-600 dark:text-sky-400">
            新建合集 {{ newCount }} 组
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
            type="button"
            class="px-2 py-1 rounded border border-ds-subtle text-[11px] text-ds-secondary hover:text-ds-primary hover:bg-ds-hover transition"
            @click="selectNone"
          >
            全不选
          </button>
        </div>
      </div>

      <div class="flex-1 overflow-y-auto p-5">
        <div v-if="loading" class="py-16 text-center text-xs text-ds-muted">
          正在分析同系列漫画分卷...
        </div>

        <div v-else-if="error" class="py-12 text-center text-xs text-rose-500">
          {{ error }}
        </div>

        <div v-else-if="rows.length === 0" class="py-16 flex flex-col items-center gap-2 text-ds-secondary">
          <CheckCircle2 class="w-10 h-10 text-emerald-500 opacity-80" />
          <div class="text-sm font-medium text-ds-primary">没有检测到需要合并的同系列分卷</div>
          <div class="text-xs text-ds-muted">以后新下载多卷压缩包直接丢进漫画目录并点「刷新」，再打开这里即可一键归组</div>
        </div>

        <div v-else class="space-y-3">
          <div
            v-for="row in rows"
            :key="`${row.proposal.existing_collection_id ?? 'new'}:${row.proposal.group_key}`"
            class="rounded-xl border p-4 transition"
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
              <div class="flex-1 min-w-0 space-y-2.5">
                <div class="flex flex-wrap items-center gap-2">
                  <span
                    class="text-[11px] font-medium px-2 py-0.5 rounded-full border shrink-0"
                    :class="
                      row.proposal.existing_collection_id
                        ? 'border-emerald-500/35 bg-emerald-500/12 text-emerald-600 dark:text-emerald-300'
                        : 'border-sky-500/35 bg-sky-500/12 text-sky-600 dark:text-sky-300'
                    "
                  >
                    {{ row.proposal.existing_collection_id ? '追加到已有合集' : '新建合集' }}
                  </span>

                  <input
                    v-if="!row.proposal.existing_collection_id"
                    v-model="row.title"
                    class="flex-1 min-w-[200px] px-2.5 py-1 rounded-md border border-ds-hairline bg-ds-surface text-xs font-semibold text-ds-primary focus:outline-none focus:border-ds-accent"
                  />
                  <span v-else class="text-xs font-semibold text-ds-primary truncate">
                    {{ row.proposal.existing_collection_title }}
                  </span>

                  <span
                    v-if="row.proposal.author_tag"
                    class="inline-flex items-center gap-1 text-[11px] px-2 py-0.5 rounded-full bg-sky-500/10 text-sky-600 dark:text-sky-300 border border-sky-500/20"
                  >
                    <Sparkles class="w-3 h-3" />
                    {{ row.proposal.author_tag }}
                  </span>
                </div>

                <ul class="space-y-1 pl-1">
                  <li
                    v-for="(m, idx) in row.proposal.members"
                    :key="m.item_id"
                    class="text-xs flex items-center gap-2"
                    :class="m.already_in_collection ? 'text-ds-muted' : 'text-ds-secondary'"
                  >
                    <span class="w-11 shrink-0 font-mono text-[11px] text-ds-muted">第{{ idx + 1 }}卷</span>
                    <span class="truncate">{{ m.title }}</span>
                    <span
                      v-if="m.already_in_collection"
                      class="shrink-0 text-[10px] px-1.5 py-0.5 rounded bg-ds-surface border border-ds-hairline text-ds-muted"
                    >
                      已在合集
                    </span>
                    <span
                      v-else-if="row.proposal.existing_collection_id"
                      class="shrink-0 text-[10px] px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-500"
                    >
                      新追加
                    </span>
                  </li>
                </ul>
              </div>
            </div>
          </div>
        </div>
      </div>

      <footer class="px-6 py-3.5 border-t border-ds-hairline bg-ds-sidebar/60 flex items-center justify-between">
        <span class="text-xs text-ds-muted">
          已勾选 <strong class="font-mono text-ds-primary">{{ selectedRows.length }}</strong> / {{ rows.length }} 组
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
            {{ applying ? '合并中...' : `确认合并 (${selectedRows.length} 组)` }}
          </button>
        </div>
      </footer>
    </div>
  </div>
</template>
