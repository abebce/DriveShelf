<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import {
  ChevronRight,
  ChevronsDownUp,
  ChevronsUpDown,
  GitMerge,
  GripVertical,
  Pencil,
  Plus,
  Search,
  Tag as TagIcon,
  Trash2,
  X,
} from 'lucide-vue-next'
import type { Tag, TagNamespace } from '../types'
import {
  formatTag,
  normalizeNamespace,
  TAG_CATEGORIES,
  tagDotClass,
} from '../utils/format'

const props = defineProps<{
  groupedTags: Record<TagNamespace, Tag[]>
  allTags: Tag[]
  selectedFilters: string[]
}>()

const emit = defineEmits<{
  toggleFilter: [rawTag: string]
  createTag: [rawTag: string]
  renameTag: [tagId: number, newRaw: string, oldRawLabel: string]
  mergeTags: [sourceId: number, targetId: number, sourceRawLabel: string]
  deleteTag: [tagId: number, tagLabel: string]
  reorderTags: [namespace: TagNamespace, orderedTagIds: number[]]
  collapse: []
}>()

const COLLAPSED_GROUPS_STORAGE_KEY = 'driveshelf_collapsed_tag_groups'

function loadCollapsedGroups(): Record<TagNamespace, boolean> {
  try {
    const raw = localStorage.getItem(COLLAPSED_GROUPS_STORAGE_KEY)
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<Record<TagNamespace, boolean>>
      return {
        circle: Boolean(parsed.circle),
        series: Boolean(parsed.series),
        tag: Boolean(parsed.tag),
      }
    }
  } catch {
    // ignore corrupted localStorage value
  }
  return { circle: false, series: false, tag: false }
}

function persistCollapsedGroups(next: Record<TagNamespace, boolean>) {
  try {
    localStorage.setItem(COLLAPSED_GROUPS_STORAGE_KEY, JSON.stringify(next))
  } catch {
    // ignore storage quota errors
  }
}

const collapsedGroups = ref<Record<TagNamespace, boolean>>(loadCollapsedGroups())

const allGroupsCollapsed = computed(() =>
  TAG_CATEGORIES.every((cat) => collapsedGroups.value[cat.key]),
)

function toggleGroup(ns: TagNamespace) {
  const next = {
    ...collapsedGroups.value,
    [ns]: !collapsedGroups.value[ns],
  }
  collapsedGroups.value = next
  persistCollapsedGroups(next)
}

function toggleAllGroups() {
  const nextVal = !allGroupsCollapsed.value
  const next: Record<TagNamespace, boolean> = {
    circle: nextVal,
    series: nextVal,
    tag: nextVal,
  }
  collapsedGroups.value = next
  persistCollapsedGroups(next)
}

function selectedCountInGroup(ns: TagNamespace): number {
  const list = props.groupedTags[ns] ?? []
  return list.filter((t) => isSelected(t)).length
}

const newTagName = ref('')
const newTagNs = ref<TagNamespace>('tag')
const showCreator = ref(false)
const newTagInputEl = ref<HTMLInputElement | null>(null)

function toggleCreator() {
  showCreator.value = !showCreator.value
  if (showCreator.value) {
    nextTick(() => {
      newTagInputEl.value?.focus()
    })
  }
}

// Pointer-based within-category drag reorder state
interface DragState {
  tagId: number
  namespace: TagNamespace
  name: string
  clientX: number
  clientY: number
  active: boolean
}

const dragState = ref<DragState | null>(null)
const dropIndicator = ref<{ tagId: number; position: 'before' | 'after' } | null>(null)
const containerEl = ref<HTMLElement | null>(null)

// Rename modal state
const renameModal = ref<{
  tag: Tag
  name: string
  namespace: TagNamespace
} | null>(null)

// Merge modal state
const mergeModal = ref<{
  source: Tag
  targetId: number | null
  search: string
} | null>(null)

// Delete confirmation modal state
const deleteModal = ref<Tag | null>(null)

const totalTagCount = computed(() => props.allTags.length)

const mergeCandidates = computed(() => {
  if (!mergeModal.value) return []
  const srcId = mergeModal.value.source.id
  const srcNs = normalizeNamespace(mergeModal.value.source.namespace)
  const kw = mergeModal.value.search.trim().toLowerCase()
  return props.allTags
    .filter((t) => t.id !== srcId)
    .filter((t) => !kw || t.name.toLowerCase().includes(kw))
    .sort((a, b) => {
      const aSame = normalizeNamespace(a.namespace) === srcNs ? 0 : 1
      const bSame = normalizeNamespace(b.namespace) === srcNs ? 0 : 1
      if (aSame !== bSame) return aSame - bSame
      return a.sort_order - b.sort_order || a.id - b.id
    })
})

function handleCreate() {
  const clean = newTagName.value.trim()
  if (!clean) return
  const raw =
    newTagNs.value === 'tag'
      ? clean.includes(':')
        ? `tag:${clean}`
        : clean
      : `${newTagNs.value}:${clean}`
  if (collapsedGroups.value[newTagNs.value]) {
    const next = { ...collapsedGroups.value, [newTagNs.value]: false }
    collapsedGroups.value = next
    persistCollapsedGroups(next)
  }
  emit('createTag', raw)
  newTagName.value = ''
  showCreator.value = false
}

function isSelected(t: Tag): boolean {
  return props.selectedFilters.includes(formatTag(t))
}

// --- Drag Reorder (strictly within same namespace) ---
let startY = 0

function onDragHandlePointerDown(e: PointerEvent, tag: Tag, ns: TagNamespace) {
  if (e.button !== 0) return
  e.preventDefault()
  e.stopPropagation()
  startY = e.clientY
  dragState.value = {
    tagId: tag.id,
    namespace: ns,
    name: tag.name,
    clientX: e.clientX,
    clientY: e.clientY,
    active: false,
  }
  dropIndicator.value = null
  window.addEventListener('pointermove', onWindowPointerMove)
  window.addEventListener('pointerup', onWindowPointerUp)
  window.addEventListener('pointercancel', cleanupDrag)
}

function onWindowPointerMove(e: PointerEvent) {
  const st = dragState.value
  if (!st) return
  if (!st.active && Math.abs(e.clientY - startY) < 4) return
  st.active = true
  st.clientX = e.clientX
  st.clientY = e.clientY

  // 严格限定仅查找同分类（data-tag-ns）内的节点，绝不允许跨分类落位
  const root = containerEl.value
  if (!root) return
  const groupEl = root.querySelector<HTMLElement>(`[data-tag-group="${st.namespace}"]`)
  if (!groupEl) return
  const groupRect = groupEl.getBoundingClientRect()
  if (e.clientY < groupRect.top - 16 || e.clientY > groupRect.bottom + 16) {
    dropIndicator.value = null
    return
  }

  const rows = Array.from(
    groupEl.querySelectorAll<HTMLElement>(`[data-tag-ns="${st.namespace}"][data-tag-id]`),
  )
  let found: { tagId: number; position: 'before' | 'after' } | null = null
  for (const row of rows) {
    const id = Number(row.dataset.tagId)
    const rect = row.getBoundingClientRect()
    if (e.clientY >= rect.top && e.clientY <= rect.bottom) {
      const mid = rect.top + rect.height / 2
      found = { tagId: id, position: e.clientY < mid ? 'before' : 'after' }
      break
    }
  }
  if (!found && rows.length > 0) {
    const firstRect = rows[0].getBoundingClientRect()
    const lastRect = rows[rows.length - 1].getBoundingClientRect()
    if (e.clientY < firstRect.top) {
      found = { tagId: Number(rows[0].dataset.tagId), position: 'before' }
    } else if (e.clientY > lastRect.bottom) {
      found = { tagId: Number(rows[rows.length - 1].dataset.tagId), position: 'after' }
    }
  }
  dropIndicator.value = found
}

function onWindowPointerUp() {
  const st = dragState.value
  const ind = dropIndicator.value
  cleanupDrag()

  if (!st || !st.active || !ind || ind.tagId === st.tagId) return
  const list = props.groupedTags[st.namespace] ?? []
  const ids = list.map((t) => t.id)
  const fromIdx = ids.indexOf(st.tagId)
  if (fromIdx < 0) return

  const without = ids.filter((id) => id !== st.tagId)
  const targetIdx = without.indexOf(ind.tagId)
  if (targetIdx < 0) return

  const insertAt = ind.position === 'before' ? targetIdx : targetIdx + 1
  without.splice(insertAt, 0, st.tagId)

  // 若顺序实际有变化才提交持久化
  const changed = without.some((id, idx) => id !== ids[idx])
  if (changed) {
    emit('reorderTags', st.namespace, without)
  }
}

function cleanupDrag() {
  dragState.value = null
  dropIndicator.value = null
  window.removeEventListener('pointermove', onWindowPointerMove)
  window.removeEventListener('pointerup', onWindowPointerUp)
  window.removeEventListener('pointercancel', cleanupDrag)
}

function onKeydown(e: KeyboardEvent) {
  if (e.key !== 'Escape') return
  if (deleteModal.value) {
    deleteModal.value = null
  } else if (mergeModal.value) {
    mergeModal.value = null
  } else if (renameModal.value) {
    renameModal.value = null
  }
}

onMounted(() => window.addEventListener('keydown', onKeydown))
onBeforeUnmount(() => {
  cleanupDrag()
  window.removeEventListener('keydown', onKeydown)
})

// --- Tag Manage Modals ---
function openRename(tag: Tag) {
  renameModal.value = {
    tag,
    name: tag.name,
    namespace: normalizeNamespace(tag.namespace),
  }
}

function submitRename() {
  const m = renameModal.value
  if (!m) return
  const clean = m.name.trim()
  if (!clean) return
  const raw =
    m.namespace === 'tag'
      ? clean.includes(':')
        ? `tag:${clean}`
        : clean
      : `${m.namespace}:${clean}`
  if (collapsedGroups.value[m.namespace]) {
    const next = { ...collapsedGroups.value, [m.namespace]: false }
    collapsedGroups.value = next
    persistCollapsedGroups(next)
  }
  emit('renameTag', m.tag.id, raw, formatTag(m.tag))
  renameModal.value = null
}

function openMerge(tag: Tag) {
  mergeModal.value = {
    source: tag,
    targetId: null,
    search: '',
  }
}

function submitMerge() {
  const m = mergeModal.value
  if (!m || m.targetId == null) return
  emit('mergeTags', m.source.id, m.targetId, formatTag(m.source))
  mergeModal.value = null
}

function confirmDelete() {
  if (!deleteModal.value) return
  emit('deleteTag', deleteModal.value.id, formatTag(deleteModal.value))
  deleteModal.value = null
}
</script>

<template>
  <aside
    ref="containerEl"
    class="w-full h-full flex flex-col overflow-hidden"
  >
    <!-- Compact Docked Header & Collapsible Quick Create -->
    <div class="px-3 pt-2.5 pb-2 border-b border-ds-hairline/80 shrink-0">
      <div class="flex items-center justify-between gap-1">
        <span class="text-[11px] font-semibold tracking-wide text-ds-secondary flex items-center gap-1.5 min-w-0">
          <TagIcon class="w-3.5 h-3.5 text-ds-muted shrink-0" />
          <span class="truncate">Tag 目录</span>
          <span class="text-[10px] font-mono font-normal text-ds-muted">{{ totalTagCount }}</span>
        </span>
        <div class="flex items-center gap-0.5 shrink-0">
          <button
            type="button"
            class="p-1 rounded-md transition"
            :class="
              showCreator
                ? 'bg-[var(--accent-soft)] text-ds-accent'
                : 'text-ds-muted hover:text-ds-primary hover:bg-ds-hover'
            "
            title="新建 Tag"
            @click="toggleCreator"
          >
            <Plus class="w-3.5 h-3.5 transition-transform duration-200" :class="showCreator ? 'rotate-45' : ''" />
          </button>
          <button
            type="button"
            class="p-1 rounded-md text-ds-muted hover:text-ds-primary hover:bg-ds-hover transition"
            :title="allGroupsCollapsed ? '展开全部分类' : '收起全部分类'"
            @click="toggleAllGroups"
          >
            <ChevronsUpDown v-if="allGroupsCollapsed" class="w-3.5 h-3.5" />
            <ChevronsDownUp v-else class="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            class="p-1 rounded-md text-ds-muted hover:text-ds-primary hover:bg-ds-hover transition"
            title="收起 Tag 面板"
            @click="emit('collapse')"
          >
            <X class="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      <!-- Animated Collapsible Tag Creator -->
      <div class="ds-accordion" :class="{ 'ds-accordion-open': showCreator }">
        <div>
          <div class="pt-2 space-y-1.5">
            <div class="flex gap-1">
              <button
                v-for="cat in TAG_CATEGORIES"
                :key="cat.key"
                type="button"
                class="flex-1 py-1 rounded-md text-[10px] font-medium border transition truncate px-1"
                :class="
                  newTagNs === cat.key
                    ? 'border-ds-accent/50 bg-[var(--accent-soft)] text-ds-accent'
                    : 'border-ds-hairline text-ds-muted hover:text-ds-primary hover:bg-ds-hover'
                "
                @click="newTagNs = cat.key"
              >
                {{ cat.key === 'circle' ? '社团' : cat.shortLabel }}
              </button>
            </div>
            <div class="flex gap-1">
              <input
                ref="newTagInputEl"
                v-model="newTagName"
                placeholder="输入名称回车..."
                class="flex-1 min-w-0 px-2 py-1 rounded-md border border-ds-subtle bg-ds-inset text-xs text-ds-primary placeholder-ds-muted focus:outline-none focus:border-ds-accent"
                @keydown.enter.prevent="handleCreate"
                @keydown.esc.stop="showCreator = false"
              />
              <button
                type="button"
                class="px-2 py-1 rounded-md bg-ds-accent hover:bg-ds-accent-hover text-white text-[11px] font-medium transition shrink-0 disabled:opacity-40"
                :disabled="!newTagName.trim()"
                @click="handleCreate"
              >
                添加
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- Fixed 3 Collapsible Categories with Smooth Accordions -->
    <div class="ds-tag-scroll flex-1 overflow-y-auto px-2 pt-2.5 pb-5 space-y-2.5">
      <section
        v-for="cat in TAG_CATEGORIES"
        :key="cat.key"
        :data-tag-group="cat.key"
        class="space-y-0.5"
      >
        <button
          type="button"
          class="w-full px-1.5 py-1 rounded-md flex items-center justify-between text-[11px] font-medium text-ds-muted hover:text-ds-primary hover:bg-ds-hover/70 transition select-none"
          :aria-expanded="!collapsedGroups[cat.key]"
          @click="toggleGroup(cat.key)"
        >
          <span class="flex items-center gap-1.5 min-w-0">
            <ChevronRight
              class="w-3 h-3 shrink-0 opacity-70 transition-transform duration-200 ease-out"
              :class="!collapsedGroups[cat.key] ? 'rotate-90' : ''"
            />
            <span class="w-1.5 h-1.5 rounded-full shrink-0" :class="tagDotClass(cat.key)" />
            <span class="truncate">{{ cat.label }}</span>
          </span>
          <span class="flex items-center gap-1 shrink-0">
            <span
              v-if="collapsedGroups[cat.key] && selectedCountInGroup(cat.key) > 0"
              class="px-1.5 py-0.5 leading-none rounded-full bg-[var(--accent-soft)] text-ds-accent text-[10px] font-mono"
            >
              {{ selectedCountInGroup(cat.key) }}
            </span>
            <span class="font-mono text-[10px] opacity-70">{{ groupedTags[cat.key].length }}</span>
          </span>
        </button>

        <div class="ds-accordion" :class="{ 'ds-accordion-open': !collapsedGroups[cat.key] }">
          <div>
            <div
              v-if="groupedTags[cat.key].length === 0"
              class="mx-1 mt-0.5 px-2 py-1.5 text-[11px] text-ds-muted/65 rounded-md border border-dashed border-ds-hairline text-center"
            >
              {{ cat.emptyHint }}
            </div>

            <div v-else class="pt-0.5 space-y-0.5">
              <div
                v-for="t in groupedTags[cat.key]"
                :key="t.id"
                :data-tag-ns="cat.key"
                :data-tag-id="t.id"
                class="group relative flex items-center gap-0.5 rounded-md text-xs transition select-none"
                :class="[
                  isSelected(t)
                    ? 'bg-[var(--accent-soft)] text-ds-accent font-medium'
                    : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary',
                  dragState?.active && dragState.tagId === t.id ? 'opacity-40' : '',
                ]"
              >
                <!-- Drop indicator line (before) -->
                <div
                  v-if="
                    dragState?.active &&
                    dropIndicator?.tagId === t.id &&
                    dropIndicator.position === 'before'
                  "
                  class="absolute -top-0.5 inset-x-1 h-0.5 rounded-full bg-ds-accent pointer-events-none z-10"
                />

                <!-- Drag Handle -->
                <button
                  type="button"
                  class="pl-1 pr-0.5 py-1.5 text-ds-muted/40 opacity-0 group-hover:opacity-100 hover:text-ds-primary cursor-grab active:cursor-grabbing shrink-0 transition-opacity"
                  title="在当前分类内上下拖动排序"
                  @pointerdown="onDragHandlePointerDown($event, t, cat.key)"
                >
                  <GripVertical class="w-3 h-3" />
                </button>

                <!-- Click to filter -->
                <button
                  type="button"
                  class="flex-1 min-w-0 py-1.5 pr-1.5 text-left flex items-center justify-between gap-1"
                  :title="t.name"
                  @click="emit('toggleFilter', formatTag(t))"
                >
                  <span class="truncate">{{ t.name }}</span>
                  <span
                    class="text-[10px] font-mono shrink-0 group-hover:opacity-0 transition-opacity"
                    :class="isSelected(t) ? 'text-ds-accent' : 'text-ds-muted'"
                  >
                    {{ t.count }}
                  </span>
                </button>

                <!-- Floating Hover Actions Pill (does not crush tag label) -->
                <div
                  class="pointer-events-none opacity-0 group-hover:opacity-100 group-hover:pointer-events-auto absolute right-0.5 top-1/2 -translate-y-1/2 flex items-center gap-0.5 pl-3 pr-0.5 py-0.5 rounded-md bg-gradient-to-l from-ds-hover via-ds-hover to-transparent transition-opacity"
                >
                  <button
                    type="button"
                    class="p-1 rounded hover:bg-ds-surface text-ds-muted hover:text-ds-primary transition"
                    title="重命名"
                    @click.stop="openRename(t)"
                  >
                    <Pencil class="w-3 h-3" />
                  </button>
                  <button
                    type="button"
                    class="p-1 rounded hover:bg-ds-surface text-ds-muted hover:text-ds-accent transition"
                    title="合并到其他标签"
                    @click.stop="openMerge(t)"
                  >
                    <GitMerge class="w-3 h-3" />
                  </button>
                  <button
                    type="button"
                    class="p-1 rounded hover:bg-rose-500/15 text-ds-muted hover:text-rose-500 transition"
                    title="删除标签"
                    @click.stop="deleteModal = t"
                  >
                    <Trash2 class="w-3 h-3" />
                  </button>
                </div>

                <!-- Drop indicator line (after) -->
                <div
                  v-if="
                    dragState?.active &&
                    dropIndicator?.tagId === t.id &&
                    dropIndicator.position === 'after'
                  "
                  class="absolute -bottom-0.5 inset-x-1 h-0.5 rounded-full bg-ds-accent pointer-events-none z-10"
                />
              </div>
            </div>
          </div>
        </div>
      </section>
    </div>

    <!-- Floating Drag Pill -->
    <Teleport to="body">
      <div
        v-if="dragState?.active"
        class="fixed z-[100] pointer-events-none px-2.5 py-1 rounded-md bg-ds-surface border border-ds-accent shadow-xl text-xs font-medium text-ds-primary flex items-center gap-1.5"
        :style="{ left: `${dragState.clientX + 12}px`, top: `${dragState.clientY - 12}px` }"
      >
        <span class="w-1.5 h-1.5 rounded-full" :class="tagDotClass(dragState.namespace)" />
        <span>{{ dragState.name }}</span>
      </div>
    </Teleport>

    <!-- Rename Tag Modal -->
    <Teleport to="body">
      <div
        v-if="renameModal"
        class="fixed inset-0 z-50 bg-black/60 backdrop-blur-sm flex items-center justify-center p-4"
        @click.self="renameModal = null"
      >
        <div class="w-full max-w-sm rounded-xl border border-ds-subtle bg-ds-surface shadow-2xl p-5 space-y-4">
          <div class="flex items-center justify-between">
            <h3 class="text-sm font-semibold text-ds-primary">重命名标签</h3>
            <button class="p-1 rounded hover:bg-ds-hover text-ds-muted" @click="renameModal = null">
              <X class="w-4 h-4" />
            </button>
          </div>
          <div class="space-y-3 text-xs">
            <label class="block space-y-1">
              <span class="text-ds-secondary">所属分类</span>
              <select
                v-model="renameModal.namespace"
                class="w-full px-2.5 py-2 rounded-lg border border-ds-subtle bg-ds-inset text-ds-primary focus:outline-none focus:border-ds-accent"
              >
                <option value="circle">社团 / 作者</option>
                <option value="series">系列</option>
                <option value="tag">标签</option>
              </select>
            </label>
            <label class="block space-y-1">
              <span class="text-ds-secondary">标签名称</span>
              <input
                v-model="renameModal.name"
                autofocus
                class="w-full px-2.5 py-2 rounded-lg border border-ds-subtle bg-ds-inset text-ds-primary focus:outline-none focus:border-ds-accent"
                @keydown.enter.prevent="submitRename"
              />
            </label>
          </div>
          <div class="flex justify-end gap-2 pt-1">
            <button
              class="px-3 py-1.5 rounded-lg text-xs text-ds-secondary hover:bg-ds-hover transition"
              @click="renameModal = null"
            >
              取消
            </button>
            <button
              class="px-3.5 py-1.5 rounded-lg text-xs font-medium bg-ds-accent hover:bg-ds-accent-hover text-white transition"
              @click="submitRename"
            >
              确认修改
            </button>
          </div>
        </div>
      </div>
    </Teleport>

    <!-- Merge Tag Modal -->
    <Teleport to="body">
      <div
        v-if="mergeModal"
        class="fixed inset-0 z-50 bg-black/60 backdrop-blur-sm flex items-center justify-center p-4"
        @click.self="mergeModal = null"
      >
        <div class="w-full max-w-md rounded-xl border border-ds-subtle bg-ds-surface shadow-2xl p-5 space-y-4">
          <div class="flex items-center justify-between">
            <h3 class="text-sm font-semibold text-ds-primary">合并标签</h3>
            <button class="p-1 rounded hover:bg-ds-hover text-ds-muted" @click="mergeModal = null">
              <X class="w-4 h-4" />
            </button>
          </div>

          <p class="text-xs text-ds-secondary leading-relaxed">
            将「<span class="font-semibold text-ds-primary">{{ mergeModal.source.name }}</span>」（{{ mergeModal.source.count }} 项）合并到以下目标标签，原标签将被删除并同步更新侧边文件：
          </p>

          <div class="relative">
            <Search class="w-3.5 h-3.5 text-ds-muted absolute left-2.5 top-1/2 -translate-y-1/2" />
            <input
              v-model="mergeModal.search"
              placeholder="搜索目标标签..."
              class="w-full pl-8 pr-2.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-inset text-xs text-ds-primary placeholder-ds-muted focus:outline-none focus:border-ds-accent"
            />
          </div>

          <div class="max-h-56 overflow-y-auto rounded-lg border border-ds-hairline divide-y divide-ds-hairline bg-ds-inset">
            <div v-if="mergeCandidates.length === 0" class="py-6 text-center text-xs text-ds-muted">
              没有可选的目标标签
            </div>
            <button
              v-for="cand in mergeCandidates"
              :key="cand.id"
              type="button"
              class="w-full px-3 py-2 text-left text-xs flex items-center justify-between gap-2 transition"
              :class="
                mergeModal.targetId === cand.id
                  ? 'bg-[var(--accent-soft)] text-ds-accent font-medium'
                  : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'
              "
              @click="mergeModal.targetId = cand.id"
            >
              <span class="flex items-center gap-2 min-w-0">
                <span class="w-1.5 h-1.5 rounded-full shrink-0" :class="tagDotClass(cand.namespace)" />
                <span class="truncate">{{ cand.name }}</span>
              </span>
              <span class="font-mono text-[11px] text-ds-muted shrink-0">{{ cand.count }}</span>
            </button>
          </div>

          <div class="flex justify-end gap-2 pt-1">
            <button
              class="px-3 py-1.5 rounded-lg text-xs text-ds-secondary hover:bg-ds-hover transition"
              @click="mergeModal = null"
            >
              取消
            </button>
            <button
              class="px-3.5 py-1.5 rounded-lg text-xs font-medium bg-ds-accent hover:bg-ds-accent-hover text-white disabled:opacity-40 transition"
              :disabled="mergeModal.targetId == null"
              @click="submitMerge"
            >
              确认合并
            </button>
          </div>
        </div>
      </div>
    </Teleport>

    <!-- Delete Confirmation Modal -->
    <Teleport to="body">
      <div
        v-if="deleteModal"
        class="fixed inset-0 z-50 bg-black/60 backdrop-blur-sm flex items-center justify-center p-4"
        @click.self="deleteModal = null"
      >
        <div class="w-full max-w-sm rounded-xl border border-ds-subtle bg-ds-surface shadow-2xl p-5 space-y-4">
          <h3 class="text-sm font-semibold text-ds-primary">确认删除标签？</h3>
          <p class="text-xs text-ds-secondary leading-relaxed">
            将删除「<span class="font-semibold text-ds-primary">{{ deleteModal.name }}</span>」并从所有关联资源中移除
            <template v-if="deleteModal.count > 0">
              （当前分区 <span class="font-mono font-semibold text-ds-primary">{{ deleteModal.count }}</span> 项）
            </template>
            ，同时同步更新侧边文件。此操作不可撤销。
          </p>
          <div class="flex justify-end gap-2 pt-1">
            <button
              class="px-3 py-1.5 rounded-lg text-xs text-ds-secondary hover:bg-ds-hover transition"
              @click="deleteModal = null"
            >
              取消
            </button>
            <button
              class="px-3.5 py-1.5 rounded-lg text-xs font-medium bg-rose-600 hover:bg-rose-500 text-white transition"
              @click="confirmDelete"
            >
              确认删除
            </button>
          </div>
        </div>
      </div>
    </Teleport>
  </aside>
</template>
