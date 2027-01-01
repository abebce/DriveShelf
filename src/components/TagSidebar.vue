<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  ArrowUpDown,
  ChevronRight,
  ChevronsDownUp,
  ChevronsUpDown,
  GitMerge,
  GripVertical,
  Pencil,
  Pin,
  PinOff,
  Plus,
  Search,
  Tag as TagIcon,
  Trash2,
  X,
} from 'lucide-vue-next'
import type { MediaType, Tag, TagNamespace } from '../types'
import {
  formatTag,
  getTagCategoriesForMedia,
  normalizeNamespace,
  tagDotClass,
} from '../utils/format'

type TagSortMode = 'count' | 'name' | 'custom'

const props = defineProps<{
  groupedTags: Record<TagNamespace, Tag[]>
  allTags: Tag[]
  selectedFilters: string[]
  mediaType?: MediaType
}>()

const emit = defineEmits<{
  toggleFilter: [rawTag: string]
  createTag: [rawTag: string]
  renameTag: [tagId: number, newRaw: string, oldRawLabel: string]
  mergeTags: [sourceId: number, targetId: number, sourceRawLabel: string]
  deleteTag: [tagId: number, tagLabel: string]
  reorderTags: [namespace: TagNamespace, orderedTagIds: number[]]
}>()

const COLLAPSED_GROUPS_STORAGE_KEY = 'driveshelf_collapsed_tag_groups'
const TAG_SORT_MODE_KEY = 'driveshelf_tag_sort_mode'
const PINNED_TAGS_KEY = 'driveshelf_pinned_tags'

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
  return { circle: true, series: true, tag: true }
}

function persistCollapsedGroups(next: Record<TagNamespace, boolean>) {
  try {
    localStorage.setItem(COLLAPSED_GROUPS_STORAGE_KEY, JSON.stringify(next))
  } catch {
    // ignore storage quota errors
  }
}

function loadSortMode(): TagSortMode {
  try {
    const raw = localStorage.getItem(TAG_SORT_MODE_KEY)
    if (raw === 'count' || raw === 'name' || raw === 'custom') return raw
  } catch {
    // ignore
  }
  return 'count'
}

function loadPinnedKeys(): Set<string> {
  try {
    const raw = localStorage.getItem(PINNED_TAGS_KEY)
    if (raw) {
      const arr = JSON.parse(raw)
      if (Array.isArray(arr)) return new Set(arr.filter((v): v is string => typeof v === 'string'))
    }
  } catch {
    // ignore
  }
  return new Set()
}

const collapsedGroups = ref<Record<TagNamespace, boolean>>(loadCollapsedGroups())
const sortMode = ref<TagSortMode>(loadSortMode())
const pinnedKeys = ref<Set<string>>(loadPinnedKeys())
const searchQuery = ref('')

const visibleCategories = computed(() => getTagCategoriesForMedia(props.mediaType))
const hasSearch = computed(() => searchQuery.value.trim().length > 0)

const allVisibleCollapsed = computed(() =>
  visibleCategories.value.every((c) => Boolean(collapsedGroups.value[c.key])),
)

function pinKey(tag: Tag): string {
  const scope = tag.media_type ?? props.mediaType ?? 'all'
  return `${scope}:${normalizeNamespace(tag.namespace)}:${tag.name.trim().toLowerCase()}`
}

function isPinned(tag: Tag): boolean {
  return pinnedKeys.value.has(pinKey(tag))
}

function togglePin(tag: Tag) {
  const key = pinKey(tag)
  const next = new Set(pinnedKeys.value)
  if (next.has(key)) next.delete(key)
  else next.add(key)
  pinnedKeys.value = next
  try {
    localStorage.setItem(PINNED_TAGS_KEY, JSON.stringify(Array.from(next)))
  } catch {
    // ignore
  }
}

const SORT_LABELS: Record<TagSortMode, string> = {
  count: '热度',
  name: '名称',
  custom: '排序',
}

function cycleSortMode() {
  const order: TagSortMode[] = ['count', 'name', 'custom']
  const next = order[(order.indexOf(sortMode.value) + 1) % order.length]
  sortMode.value = next
  try {
    localStorage.setItem(TAG_SORT_MODE_KEY, next)
  } catch {
    // ignore
  }
}

function toggleAllGroups() {
  const nextCollapsed = !allVisibleCollapsed.value
  const next = { ...collapsedGroups.value }
  for (const cat of visibleCategories.value) {
    next[cat.key] = nextCollapsed
  }
  collapsedGroups.value = next
  persistCollapsedGroups(next)
}

function toggleGroup(ns: TagNamespace) {
  const next = {
    ...collapsedGroups.value,
    [ns]: !collapsedGroups.value[ns],
  }
  collapsedGroups.value = next
  persistCollapsedGroups(next)
}

function isSelected(t: Tag): boolean {
  return props.selectedFilters.includes(formatTag(t))
}

function selectedCountInGroup(ns: TagNamespace): number {
  const list = props.groupedTags[ns] ?? []
  return list.filter((t) => isSelected(t)).length
}

function sortTagsList(list: Tag[]): Tag[] {
  if (sortMode.value === 'custom') {
    return list
  }
  return [...list].sort((a, b) => {
    const ap = isPinned(a) ? 0 : 1
    const bp = isPinned(b) ? 0 : 1
    if (ap !== bp) return ap - bp
    if (sortMode.value === 'count') {
      if (a.count !== b.count) return b.count - a.count
      return a.name.localeCompare(b.name, 'zh-Hans-CN', { numeric: true, sensitivity: 'base' })
    }
    return a.name.localeCompare(b.name, 'zh-Hans-CN', { numeric: true, sensitivity: 'base' })
  })
}

const processedGroups = computed<Record<TagNamespace, Tag[]>>(() => {
  const kw = searchQuery.value.trim().toLowerCase()
  const result = {} as Record<TagNamespace, Tag[]>
  for (const ns of ['circle', 'series', 'tag'] as TagNamespace[]) {
    const rawList = props.groupedTags[ns] ?? []
    const filtered = kw ? rawList.filter((t) => t.name.toLowerCase().includes(kw)) : rawList
    result[ns] = sortTagsList(filtered)
  }
  return result
})

const totalSearchMatches = computed(() =>
  visibleCategories.value.reduce((sum, c) => sum + processedGroups.value[c.key].length, 0),
)

function isGroupExpanded(ns: TagNamespace): boolean {
  if (hasSearch.value) {
    return processedGroups.value[ns].length > 0
  }
  return !collapsedGroups.value[ns]
}

const newTagName = ref('')
const newTagNs = ref<TagNamespace>('tag')
const showCreator = ref(false)
const newTagInputEl = ref<HTMLInputElement | null>(null)
const containerEl = ref<HTMLElement | null>(null)

watch(
  () => props.mediaType,
  () => {
    if (!visibleCategories.value.some((c) => c.key === newTagNs.value)) {
      newTagNs.value = 'tag'
    }
    searchQuery.value = ''
    closeContextMenu()
  },
)

function toggleCreator() {
  showCreator.value = !showCreator.value
  if (showCreator.value) {
    nextTick(() => {
      newTagInputEl.value?.focus()
    })
  }
}

// --- Right-Click Context Menu ---
const contextMenu = ref<{
  tag: Tag
  x: number
  y: number
} | null>(null)

function openContextMenu(e: MouseEvent, tag: Tag) {
  e.preventDefault()
  e.stopPropagation()
  const menuW = 148
  const menuH = 160
  const maxX = Math.max(8, window.innerWidth - menuW - 8)
  const maxY = Math.max(8, window.innerHeight - menuH - 8)
  contextMenu.value = {
    tag,
    x: Math.min(Math.max(8, e.clientX), maxX),
    y: Math.min(Math.max(8, e.clientY), maxY),
  }
}

function closeContextMenu() {
  contextMenu.value = null
}

// --- Pointer-based within-category drag reorder (active in 'custom' mode) ---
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

// Rename / Merge / Delete modal states
const renameModal = ref<{
  tag: Tag
  name: string
  namespace: TagNamespace
} | null>(null)

const mergeModal = ref<{
  source: Tag
  targetId: number | null
  search: string
} | null>(null)

const deleteModal = ref<Tag | null>(null)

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

let startX = 0
let startY = 0

function onDragHandlePointerDown(e: PointerEvent, tag: Tag, ns: TagNamespace) {
  if (e.button !== 0 || sortMode.value !== 'custom') return
  e.preventDefault()
  e.stopPropagation()
  startX = e.clientX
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
  if (!st.active && Math.hypot(e.clientX - startX, e.clientY - startY) < 4) return
  st.active = true
  st.clientX = e.clientX
  st.clientY = e.clientY

  const root = containerEl.value
  if (!root) return
  const groupEl = root.querySelector<HTMLElement>(`[data-tag-group="${st.namespace}"]`)
  if (!groupEl) return
  const groupRect = groupEl.getBoundingClientRect()
  if (
    e.clientY < groupRect.top - 16 ||
    e.clientY > groupRect.bottom + 16 ||
    e.clientX < groupRect.left - 24 ||
    e.clientX > groupRect.right + 24
  ) {
    dropIndicator.value = null
    return
  }

  const pills = Array.from(
    groupEl.querySelectorAll<HTMLElement>(`[data-tag-ns="${st.namespace}"][data-tag-id]`),
  )
  let found: { tagId: number; position: 'before' | 'after' } | null = null
  let bestDist = Number.POSITIVE_INFINITY
  for (const el of pills) {
    const id = Number(el.dataset.tagId)
    const rect = el.getBoundingClientRect()
    const cx = rect.left + rect.width / 2
    const cy = rect.top + rect.height / 2
    const d = Math.hypot(e.clientX - cx, e.clientY - cy)
    if (d < bestDist) {
      bestDist = d
      found = { tagId: id, position: e.clientX < cx ? 'before' : 'after' }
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
  if (!ids.includes(st.tagId)) return

  const without = ids.filter((id) => id !== st.tagId)
  const targetIdx = without.indexOf(ind.tagId)
  if (targetIdx < 0) return

  const insertAt = ind.position === 'before' ? targetIdx : targetIdx + 1
  without.splice(insertAt, 0, st.tagId)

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
  if (contextMenu.value) {
    closeContextMenu()
  } else if (deleteModal.value) {
    deleteModal.value = null
  } else if (mergeModal.value) {
    mergeModal.value = null
  } else if (renameModal.value) {
    renameModal.value = null
  }
}

function onWindowPointerDown(e: PointerEvent) {
  if (!contextMenu.value) return
  const target = e.target as HTMLElement | null
  if (target?.closest('[data-tag-context-menu]')) return
  closeContextMenu()
}

onMounted(() => {
  window.addEventListener('keydown', onKeydown)
  window.addEventListener('pointerdown', onWindowPointerDown)
  window.addEventListener('resize', closeContextMenu)
})
onBeforeUnmount(() => {
  cleanupDrag()
  window.removeEventListener('keydown', onKeydown)
  window.removeEventListener('pointerdown', onWindowPointerDown)
  window.removeEventListener('resize', closeContextMenu)
})

// --- Tag Manage Modals ---
function openRename(tag: Tag) {
  closeContextMenu()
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
  closeContextMenu()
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

function openDelete(tag: Tag) {
  closeContextMenu()
  deleteModal.value = tag
}

function confirmDelete() {
  if (!deleteModal.value) return
  emit('deleteTag', deleteModal.value.id, formatTag(deleteModal.value))
  deleteModal.value = null
}

function handleTagChipKeydown(e: KeyboardEvent, tag: Tag) {
  if (e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10')) {
    e.preventDefault()
    const el = e.currentTarget as HTMLElement | null
    const rect = el?.getBoundingClientRect()
    const mock = {
      preventDefault() {},
      stopPropagation() {},
      clientX: rect ? rect.left + rect.width / 2 : 120,
      clientY: rect ? rect.bottom : 120,
    } as MouseEvent
    openContextMenu(mock, tag)
  }
}

/**
 * Distinct tactile chip styling by category + state:
 * - circle: crisp rounded-md card-chip with sky dot & elevated surface border (multi-work gets richer weight)
 * - series: crisp rounded-md chip with teal border tint & dot
 * - tag:    rounded-full pill with `#` micro-prefix & crisp surface boundary
 */
function chipClass(tag: Tag, ns: TagNamespace): string {
  const shape = ns === 'tag' ? 'rounded-full' : 'rounded-md'
  if (isSelected(tag)) {
    return `${shape} bg-ds-accent text-white border border-ds-accent shadow-sm font-medium`
  }
  if (isPinned(tag)) {
    return `${shape} bg-ds-surface text-ds-primary border border-ds-accent/50 shadow-[0_1px_2px_rgba(15,23,42,0.06)] hover:border-ds-accent font-medium`
  }
  if (ns === 'circle') {
    if (tag.count >= 2) {
      return `${shape} bg-ds-surface text-ds-primary border border-sky-500/25 shadow-[0_1px_2px_rgba(15,23,42,0.05)] hover:border-sky-500/55 hover:bg-ds-hover/80 font-medium`
    }
    return `${shape} bg-ds-surface/85 text-ds-secondary border border-ds-subtle hover:border-sky-500/40 hover:text-ds-primary hover:bg-ds-surface`
  }
  if (ns === 'series') {
    return `${shape} bg-ds-surface text-ds-primary border border-teal-500/25 shadow-[0_1px_2px_rgba(15,23,42,0.05)] hover:border-teal-500/55 hover:bg-ds-hover/80 font-medium`
  }
  return `${shape} bg-ds-surface text-ds-primary border border-ds-subtle shadow-[0_1px_2px_rgba(15,23,42,0.05)] hover:border-ds-accent/50 hover:bg-ds-hover/80`
}

function countBadgeClass(tag: Tag, ns: TagNamespace): string {
  if (isSelected(tag)) {
    return 'bg-white/20 text-white'
  }
  if (ns === 'circle' && tag.count >= 2) {
    return 'bg-sky-500/12 text-sky-700 dark:text-sky-300'
  }
  if (ns === 'series') {
    return 'bg-teal-500/12 text-teal-700 dark:text-teal-300'
  }
  return 'bg-ds-inset text-ds-muted'
}
</script>

<template>
  <aside
    ref="containerEl"
    class="w-full h-full flex flex-col overflow-hidden"
  >
    <!-- Header + Mini Search + Collapsible Quick Create -->
    <div class="px-2.5 pt-2.5 pb-2 border-b border-ds-hairline/80 shrink-0 space-y-2">
      <div class="flex items-center justify-between gap-1 px-0.5">
        <span class="text-[11px] font-semibold tracking-wide text-ds-secondary flex items-center gap-1.5 min-w-0">
          <TagIcon class="w-3.5 h-3.5 text-ds-muted shrink-0" aria-hidden="true" />
          <span class="truncate">Tag 目录</span>
        </span>
        <div class="flex items-center gap-0.5 shrink-0">
          <button
            type="button"
            class="px-1.5 py-0.5 rounded text-[10px] font-medium text-ds-muted hover:text-ds-primary hover:bg-ds-hover transition-colors inline-flex items-center gap-0.5"
            :class="sortMode === 'custom' ? 'text-ds-accent bg-[var(--accent-soft)]' : ''"
            :title="`排序方式：${SORT_LABELS[sortMode]}（点击切换：热度 / 名称 / 自定义拖拽）`"
            :aria-label="`切换标签排序，当前按${SORT_LABELS[sortMode]}`"
            @click="cycleSortMode"
          >
            <ArrowUpDown class="w-2.5 h-2.5 shrink-0" aria-hidden="true" />
            <span>{{ SORT_LABELS[sortMode] }}</span>
          </button>
          <button
            type="button"
            class="p-1 rounded-md text-ds-muted hover:text-ds-primary hover:bg-ds-hover transition-colors"
            :title="allVisibleCollapsed ? '展开全部分类' : '折叠全部分类'"
            :aria-label="allVisibleCollapsed ? '展开全部分类' : '折叠全部分类'"
            @click="toggleAllGroups"
          >
            <ChevronsUpDown v-if="allVisibleCollapsed" class="w-3.5 h-3.5" aria-hidden="true" />
            <ChevronsDownUp v-else class="w-3.5 h-3.5" aria-hidden="true" />
          </button>
          <button
            type="button"
            class="p-1 rounded-md transition-colors"
            :class="
              showCreator
                ? 'bg-[var(--accent-soft)] text-ds-accent'
                : 'text-ds-muted hover:text-ds-primary hover:bg-ds-hover'
            "
            title="新建 Tag"
            aria-label="新建 Tag"
            @click="toggleCreator"
          >
            <Plus class="w-3.5 h-3.5 transition-transform duration-200" :class="showCreator ? 'rotate-45' : ''" aria-hidden="true" />
          </button>
        </div>
      </div>

      <!-- Mini Live Search Input -->
      <div class="relative">
        <Search class="w-3 h-3 text-ds-muted absolute left-2 top-1/2 -translate-y-1/2 pointer-events-none" aria-hidden="true" />
        <input
          v-model="searchQuery"
          type="text"
          autocomplete="off"
          :spellcheck="false"
          aria-label="筛选标签"
          placeholder="搜索标签…"
          class="w-full pl-6 pr-6 py-1 rounded-md border border-ds-hairline bg-ds-surface text-[11px] text-ds-primary placeholder-ds-muted focus:outline-none focus-visible:ring-1 focus-visible:ring-ds-accent/50 transition-colors"
          @keydown.esc.stop="searchQuery = ''"
        />
        <button
          v-if="hasSearch"
          type="button"
          class="p-0.5 rounded text-ds-muted hover:text-ds-primary absolute right-1.5 top-1/2 -translate-y-1/2 transition-colors"
          aria-label="清除标签搜索"
          @click="searchQuery = ''"
        >
          <X class="w-3 h-3" aria-hidden="true" />
        </button>
      </div>

      <!-- Animated Collapsible Tag Creator -->
      <div class="ds-accordion" :class="{ 'ds-accordion-open': showCreator }">
        <div>
          <div class="pt-0.5 space-y-1.5">
            <div class="flex gap-1">
              <button
                v-for="cat in visibleCategories"
                :key="cat.key"
                type="button"
                class="flex-1 py-1 rounded-md text-[10px] font-medium transition-colors truncate px-1 border"
                :class="
                  newTagNs === cat.key
                    ? 'border-ds-accent/50 bg-[var(--accent-soft)] text-ds-accent'
                    : 'border-ds-hairline bg-ds-surface text-ds-muted hover:text-ds-primary hover:bg-ds-hover'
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
                autocomplete="off"
                aria-label="新标签名称"
                placeholder="输入名称回车…"
                class="flex-1 min-w-0 px-2 py-1 rounded-md border border-ds-subtle bg-ds-surface text-xs text-ds-primary placeholder-ds-muted focus:outline-none focus-visible:ring-1 focus-visible:ring-ds-accent"
                @keydown.enter.prevent="handleCreate"
                @keydown.esc.stop="showCreator = false"
              />
              <button
                type="button"
                class="px-2 py-1 rounded-md bg-ds-accent hover:bg-ds-accent-hover text-white text-[11px] font-medium transition-colors shrink-0 disabled:opacity-40"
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

    <!-- Tactile Flow-Wrap Tag Categories (No Singleton Folding!) -->
    <div
      class="ds-tag-scroll flex-1 overflow-y-auto px-2 pt-2 pb-6 space-y-3"
      @scroll="closeContextMenu"
    >
      <div
        v-if="hasSearch && totalSearchMatches === 0"
        class="py-8 px-3 text-center space-y-2"
      >
        <p class="text-[11px] text-ds-muted">未匹配到标签</p>
        <button
          type="button"
          class="text-[11px] text-ds-accent hover:underline"
          @click="searchQuery = ''"
        >
          清除搜索
        </button>
      </div>

      <section
        v-for="(cat, catIdx) in visibleCategories"
        v-show="!hasSearch || processedGroups[cat.key].length > 0"
        :key="cat.key"
        :data-tag-group="cat.key"
        class="space-y-1.5"
        :class="catIdx > 0 ? 'pt-2.5 border-t border-ds-hairline/70' : ''"
      >
        <button
          type="button"
          class="w-full px-1.5 py-1 rounded-md flex items-center justify-between text-[11px] font-semibold text-ds-secondary hover:text-ds-primary hover:bg-ds-hover/70 transition-colors select-none"
          :aria-expanded="isGroupExpanded(cat.key)"
          @click="toggleGroup(cat.key)"
        >
          <span class="flex items-center gap-1.5 min-w-0">
            <ChevronRight
              class="w-3 h-3 shrink-0 opacity-70 transition-transform duration-200 ease-out"
              :class="isGroupExpanded(cat.key) ? 'rotate-90' : ''"
              aria-hidden="true"
            />
            <span class="w-1.5 h-1.5 rounded-full shrink-0" :class="tagDotClass(cat.key)" aria-hidden="true" />
            <span class="truncate">{{ cat.label }}</span>
          </span>
          <span class="flex items-center gap-1 shrink-0">
            <span
              v-if="!isGroupExpanded(cat.key) && selectedCountInGroup(cat.key) > 0"
              class="px-1.5 py-0.5 leading-none rounded-full bg-ds-accent text-white text-[10px] ds-num"
            >
              {{ selectedCountInGroup(cat.key) }}
            </span>
            <span class="ds-num text-[10px] text-ds-muted">{{ processedGroups[cat.key].length }}</span>
          </span>
        </button>

        <div class="ds-accordion" :class="{ 'ds-accordion-open': isGroupExpanded(cat.key) }">
          <div>
            <div
              v-if="processedGroups[cat.key].length === 0"
              class="mx-1 mt-0.5 px-2 py-2 text-[11px] text-ds-muted/70 rounded-md border border-dashed border-ds-hairline text-center"
            >
              {{ cat.emptyHint }}
            </div>

            <div v-else class="px-0.5 pt-0.5 flex flex-wrap gap-1.5">
              <div
                v-for="t in processedGroups[cat.key]"
                :key="t.id"
                :data-tag-ns="cat.key"
                :data-tag-id="t.id"
                class="relative max-w-full inline-flex items-center"
                :class="dragState?.active && dragState.tagId === t.id ? 'opacity-35' : ''"
              >
                <!-- Drop indicator (before) -->
                <div
                  v-if="
                    dragState?.active &&
                    dropIndicator?.tagId === t.id &&
                    dropIndicator.position === 'before'
                  "
                  class="absolute -left-1 top-0.5 bottom-0.5 w-0.5 rounded-full bg-ds-accent pointer-events-none z-10"
                />

                <button
                  type="button"
                  :aria-pressed="isSelected(t)"
                  :title="`${t.name}（${t.count} 项）· 右键管理`"
                  class="max-w-full inline-flex items-center gap-1.5 py-1 text-[11px] leading-snug transition-colors select-none"
                  :class="[
                    chipClass(t, cat.key),
                    sortMode === 'custom' ? 'pl-1 pr-1.5' : t.count > 0 ? 'pl-2 pr-1.5' : 'px-2',
                  ]"
                  @click="emit('toggleFilter', formatTag(t))"
                  @contextmenu="openContextMenu($event, t)"
                  @keydown="handleTagChipKeydown($event, t)"
                >
                  <span
                    v-if="sortMode === 'custom'"
                    class="text-ds-muted/60 hover:text-ds-primary cursor-grab active:cursor-grabbing shrink-0"
                    aria-hidden="true"
                    @pointerdown.stop="onDragHandlePointerDown($event, t, cat.key)"
                    @click.stop
                  >
                    <GripVertical class="w-2.5 h-2.5" />
                  </span>
                  <Pin
                    v-else-if="isPinned(t)"
                    class="w-2.5 h-2.5 shrink-0"
                    :class="isSelected(t) ? 'text-white' : 'text-ds-accent'"
                    aria-hidden="true"
                  />
                  <span
                    v-else-if="cat.key === 'circle' || cat.key === 'series'"
                    class="w-1.5 h-1.5 rounded-full shrink-0"
                    :class="isSelected(t) ? 'bg-white/85' : tagDotClass(cat.key)"
                    aria-hidden="true"
                  />
                  <span
                    v-else
                    class="text-[10px] shrink-0"
                    :class="isSelected(t) ? 'text-white/75' : 'text-ds-muted/70'"
                    aria-hidden="true"
                  >#</span>

                  <span class="truncate">{{ t.name }}</span>

                  <span
                    v-if="t.count > 0"
                    class="ds-num text-[10px] leading-none px-1.5 py-0.5 shrink-0"
                    :class="[
                      cat.key === 'tag' ? 'rounded-full' : 'rounded',
                      countBadgeClass(t, cat.key),
                    ]"
                  >
                    {{ t.count }}
                  </span>
                </button>

                <!-- Drop indicator (after) -->
                <div
                  v-if="
                    dragState?.active &&
                    dropIndicator?.tagId === t.id &&
                    dropIndicator.position === 'after'
                  "
                  class="absolute -right-1 top-0.5 bottom-0.5 w-0.5 rounded-full bg-ds-accent pointer-events-none z-10"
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

    <!-- Right-Click Context Menu -->
    <Teleport to="body">
      <div
        v-if="contextMenu"
        data-tag-context-menu
        role="menu"
        class="fixed z-[90] w-36 rounded-lg border border-ds-subtle bg-ds-surface shadow-2xl p-1 text-xs space-y-0.5"
        :style="{ left: `${contextMenu.x}px`, top: `${contextMenu.y}px` }"
      >
        <div class="px-2 py-1 text-[10px] text-ds-muted truncate border-b border-ds-hairline mb-0.5">
          {{ contextMenu.tag.name }}
        </div>
        <button
          type="button"
          role="menuitem"
          class="w-full px-2 py-1.5 rounded-md text-left flex items-center gap-2 text-ds-secondary hover:bg-ds-hover hover:text-ds-primary transition-colors"
          @click="togglePin(contextMenu.tag); closeContextMenu()"
        >
          <PinOff v-if="isPinned(contextMenu.tag)" class="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <Pin v-else class="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <span>{{ isPinned(contextMenu.tag) ? '取消置顶' : '置顶显示' }}</span>
        </button>
        <button
          type="button"
          role="menuitem"
          class="w-full px-2 py-1.5 rounded-md text-left flex items-center gap-2 text-ds-secondary hover:bg-ds-hover hover:text-ds-primary transition-colors"
          @click="openRename(contextMenu.tag)"
        >
          <Pencil class="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <span>重命名</span>
        </button>
        <button
          type="button"
          role="menuitem"
          class="w-full px-2 py-1.5 rounded-md text-left flex items-center gap-2 text-ds-secondary hover:bg-ds-hover hover:text-ds-accent transition-colors"
          @click="openMerge(contextMenu.tag)"
        >
          <GitMerge class="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <span>合并到…</span>
        </button>
        <div class="my-0.5 border-t border-ds-hairline" />
        <button
          type="button"
          role="menuitem"
          class="w-full px-2 py-1.5 rounded-md text-left flex items-center gap-2 text-rose-500 hover:bg-rose-500/10 transition-colors"
          @click="openDelete(contextMenu.tag)"
        >
          <Trash2 class="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <span>删除标签</span>
        </button>
      </div>
    </Teleport>

    <!-- Rename Tag Modal -->
    <Teleport to="body">
      <div
        v-if="renameModal"
        class="fixed inset-0 z-50 bg-black/60 backdrop-blur-sm flex items-center justify-center p-4"
        style="overscroll-behavior: contain"
        @click.self="renameModal = null"
      >
        <div class="w-full max-w-sm rounded-xl border border-ds-subtle bg-ds-surface shadow-2xl p-5 space-y-4">
          <div class="flex items-center justify-between">
            <h3 class="text-sm font-semibold text-ds-primary">重命名标签</h3>
            <button
              type="button"
              aria-label="关闭窗口"
              class="p-1 rounded hover:bg-ds-hover text-ds-muted"
              @click="renameModal = null"
            >
              <X class="w-4 h-4" aria-hidden="true" />
            </button>
          </div>
          <div class="space-y-3 text-xs">
            <label class="block space-y-1">
              <span class="text-ds-secondary">所属分类</span>
              <select
                v-model="renameModal.namespace"
                class="w-full px-2.5 py-2 rounded-lg border border-ds-subtle bg-ds-inset text-ds-primary focus:outline-none focus-visible:ring-1 focus-visible:ring-ds-accent"
              >
                <option v-for="cat in visibleCategories" :key="cat.key" :value="cat.key">
                  {{ cat.label }}
                </option>
              </select>
            </label>
            <label class="block space-y-1">
              <span class="text-ds-secondary">标签名称</span>
              <input
                v-model="renameModal.name"
                autocomplete="off"
                class="w-full px-2.5 py-2 rounded-lg border border-ds-subtle bg-ds-inset text-ds-primary focus:outline-none focus-visible:ring-1 focus-visible:ring-ds-accent"
                @keydown.enter.prevent="submitRename"
              />
            </label>
          </div>
          <div class="flex justify-end gap-2 pt-1">
            <button
              type="button"
              class="px-3 py-1.5 rounded-lg text-xs text-ds-secondary hover:bg-ds-hover transition-colors"
              @click="renameModal = null"
            >
              取消
            </button>
            <button
              type="button"
              class="px-3.5 py-1.5 rounded-lg text-xs font-medium bg-ds-accent hover:bg-ds-accent-hover text-white transition-colors"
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
        style="overscroll-behavior: contain"
        @click.self="mergeModal = null"
      >
        <div class="w-full max-w-md rounded-xl border border-ds-subtle bg-ds-surface shadow-2xl p-5 space-y-4">
          <div class="flex items-center justify-between">
            <h3 class="text-sm font-semibold text-ds-primary">合并标签</h3>
            <button
              type="button"
              aria-label="关闭窗口"
              class="p-1 rounded hover:bg-ds-hover text-ds-muted"
              @click="mergeModal = null"
            >
              <X class="w-4 h-4" aria-hidden="true" />
            </button>
          </div>

          <p class="text-xs text-ds-secondary leading-relaxed">
            将「<span class="font-semibold text-ds-primary">{{ mergeModal.source.name }}</span>」（<span class="ds-num">{{ mergeModal.source.count }}</span> 项）合并到目标标签：
          </p>

          <div class="relative">
            <Search class="w-3.5 h-3.5 text-ds-muted absolute left-2.5 top-1/2 -translate-y-1/2" aria-hidden="true" />
            <input
              v-model="mergeModal.search"
              autocomplete="off"
              aria-label="搜索目标标签"
              placeholder="搜索目标标签…"
              class="w-full pl-8 pr-2.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-inset text-xs text-ds-primary placeholder-ds-muted focus:outline-none focus-visible:ring-1 focus-visible:ring-ds-accent"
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
              class="w-full px-3 py-2 text-left text-xs flex items-center justify-between gap-2 transition-colors"
              :class="
                mergeModal.targetId === cand.id
                  ? 'bg-[var(--accent-soft)] text-ds-accent font-medium'
                  : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'
              "
              @click="mergeModal.targetId = cand.id"
            >
              <span class="flex items-center gap-2 min-w-0">
                <span class="w-1.5 h-1.5 rounded-full shrink-0" :class="tagDotClass(cand.namespace)" aria-hidden="true" />
                <span class="truncate">{{ cand.name }}</span>
              </span>
              <span class="ds-num text-[11px] text-ds-muted shrink-0">{{ cand.count }}</span>
            </button>
          </div>

          <div class="flex justify-end gap-2 pt-1">
            <button
              type="button"
              class="px-3 py-1.5 rounded-lg text-xs text-ds-secondary hover:bg-ds-hover transition-colors"
              @click="mergeModal = null"
            >
              取消
            </button>
            <button
              type="button"
              class="px-3.5 py-1.5 rounded-lg text-xs font-medium bg-ds-accent hover:bg-ds-accent-hover text-white disabled:opacity-40 transition-colors"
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
        style="overscroll-behavior: contain"
        @click.self="deleteModal = null"
      >
        <div class="w-full max-w-sm rounded-xl border border-ds-subtle bg-ds-surface shadow-2xl p-5 space-y-4">
          <h3 class="text-sm font-semibold text-ds-primary">确认删除标签</h3>
          <p class="text-xs text-ds-secondary leading-relaxed">
            仅在当前分类删除「<span class="font-semibold text-ds-primary">{{ deleteModal.name }}</span>」
            <template v-if="deleteModal.count > 0">
              （关联 <span class="ds-num font-semibold text-ds-primary">{{ deleteModal.count }}</span> 项）
            </template>
            ，操作不可撤销。
          </p>
          <div class="flex justify-end gap-2 pt-1">
            <button
              type="button"
              class="px-3 py-1.5 rounded-lg text-xs text-ds-secondary hover:bg-ds-hover transition-colors"
              @click="deleteModal = null"
            >
              取消
            </button>
            <button
              type="button"
              class="px-3.5 py-1.5 rounded-lg text-xs font-medium bg-rose-600 hover:bg-rose-500 text-white transition-colors"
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
