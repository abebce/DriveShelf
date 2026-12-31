<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { convertFileSrc } from '@tauri-apps/api/core'
import {
  BookOpen,
  BookText,
  Check,
  CheckSquare,
  ChevronDown,
  Clapperboard,
  Clock,
  Film,
  Gamepad2,
  GripVertical,
  HardDrive,
  Headphones,
  Layers,
  ListFilter,
  Minus,
  Moon,
  Plus,
  RefreshCw,
  Search,
  Settings,
  Star,
  Sun,
  Tv,
  X,
} from 'lucide-vue-next'
import AudioPlayerBar from './components/AudioPlayerBar.vue'
import ClearedStamp from './components/ClearedStamp.vue'
import ComicReader from './components/ComicReader.vue'
import ComicTabBar from './components/ComicTabBar.vue'
import ComicVolumeGroupModal from './components/ComicVolumeGroupModal.vue'
import CoverCropModal from './components/CoverCropModal.vue'
import DetailModal from './components/DetailModal.vue'
import NovelReader from './components/NovelReader.vue'
import SettingsPanel from './components/SettingsPanel.vue'
import StarRating from './components/StarRating.vue'
import TagSidebar from './components/TagSidebar.vue'
import VideoEpisodesModal from './components/VideoEpisodesModal.vue'
import {
  useLibraryStore,
  type ClearedFilter,
  type RatingFilter,
  type ReviewFilter,
} from './stores/library'
import type { Item, ItemUpdate, MediaType, TagNamespace } from './types'
import {
  displayTagFilter,
  formatPlayTime,
  normalizeNamespace,
  reorderWithinList,
  tagDotClass,
  tagPillClass,
} from './utils/format'
import {
  computeCoverFitMode,
  getCoverFrameSpec,
  shouldShowCoverBackdrop,
  type CoverDimensions,
} from './utils/cover'
import {
  computeNovelPercent,
  parseAudioProgress,
  parseComicProgress,
  parseNovelProgress,
  parseVideoProgress,
  suggestCollectionTitle,
} from './utils/reader'

const LANDSCAPE_COLS_STORAGE_KEY = 'driveshelf_landscape_columns'

function loadLandscapeColumns(): 4 | 5 {
  try {
    return localStorage.getItem(LANDSCAPE_COLS_STORAGE_KEY) === '5' ? 5 : 4
  } catch {
    return 4
  }
}

const store = useLibraryStore()
const landscapeColumns = ref<4 | 5>(loadLandscapeColumns())

function setLandscapeColumns(cols: 4 | 5) {
  landscapeColumns.value = cols
  try {
    localStorage.setItem(LANDSCAPE_COLS_STORAGE_KEY, String(cols))
  } catch {
    // ignore storage errors
  }
}
const isDark = ref(true)
const batchTagNs = ref<TagNamespace>('tag')
const batchTagInput = ref('')
const batchDropdownOpen = ref(false)
const showMergeModal = ref(false)
const mergeTitleInput = ref('')
const mergingCollection = ref(false)
const brokenCoverIds = ref<Set<string>>(new Set())
const coverSizes = ref<Record<string, CoverDimensions>>({})
let searchTimer: ReturnType<typeof setTimeout> | null = null

watch(
  () => store.coverVersion,
  () => {
    brokenCoverIds.value = new Set()
  },
)

function markCoverBroken(itemId: string) {
  if (!brokenCoverIds.value.has(itemId)) {
    const next = new Set(brokenCoverIds.value)
    next.add(itemId)
    brokenCoverIds.value = next
  }
  if (coverSizes.value[itemId]) {
    const next = { ...coverSizes.value }
    delete next[itemId]
    coverSizes.value = next
  }
}

function onCoverLoad(itemId: string, e: Event) {
  const img = e.target as HTMLImageElement | null
  if (!img || img.naturalWidth <= 0 || img.naturalHeight <= 0) return
  const prev = coverSizes.value[itemId]
  if (!prev || prev.w !== img.naturalWidth || prev.h !== img.naturalHeight) {
    coverSizes.value = {
      ...coverSizes.value,
      [itemId]: { w: img.naturalWidth, h: img.naturalHeight },
    }
  }
}

function isCoverContained(item: Item): boolean {
  const spec = getCoverFrameSpec(item.media_type)
  const size = coverSizes.value[item.id]
  const ratio = size ? size.w / size.h : undefined
  return computeCoverFitMode(ratio, spec.frameRatio) === 'contain'
}

function hasCoverBackdrop(item: Item): boolean {
  const spec = getCoverFrameSpec(item.media_type)
  return shouldShowCoverBackdrop(coverSizes.value[item.id], spec.frameRatio)
}

const navItems = [
  { key: 'game', label: '游戏', icon: Gamepad2 },
  { key: 'comic', label: '漫画', icon: BookOpen },
  { key: 'novel', label: '小说', icon: BookText },
  { key: 'video', label: '视频', icon: Film },
  { key: 'audio', label: 'ASMR', icon: Headphones },
] as const

const batchSelectedSet = computed(() => new Set(store.batchSelectedIds))
const openComicTabIds = computed(() => new Set(store.comicTabs.map((t) => t.id)))

const batchTagNsLabel = computed(() => {
  if (batchTagNs.value === 'circle') return '社团/作者'
  if (batchTagNs.value === 'series') return '系列'
  return '标签'
})

const batchTagSuggestions = computed(() => {
  const kw = batchTagInput.value.trim().toLowerCase()
  return store.tags.filter((t) => {
    if (normalizeNamespace(t.namespace) !== batchTagNs.value) return false
    if (!kw) return true
    return t.name.toLowerCase().includes(kw)
  })
})

const gridLayoutClass = computed(() => {
  if (store.activeNav === 'settings') return 'ds-grid-portrait'
  if (store.activeNav === 'game' || store.activeNav === 'audio') {
    return landscapeColumns.value === 5 ? 'ds-grid-cols-5' : 'ds-grid-cols-4'
  }
  return getCoverFrameSpec(store.activeNav).gridClass
})

function coverAspectClass(type: MediaType): string {
  return getCoverFrameSpec(type).aspectClass
}

function maxCardTags(type: MediaType): number {
  return type === 'game' ? 6 : 2
}

function applyTheme(dark: boolean) {
  isDark.value = dark
  document.documentElement.classList.toggle('dark', dark)
  localStorage.setItem('driveshelf_theme', dark ? 'dark' : 'light')
}

onMounted(() => {
  const saved = localStorage.getItem('driveshelf_theme')
  applyTheme(saved !== 'light')
  store.init()
})

watch(
  () => [
    store.activeNav,
    store.activeVideoCategory,
    store.activeLibraryId,
    store.sortBy,
    store.ratingFilter,
    store.clearedFilter,
    store.reviewFilter,
    store.untaggedOnly,
  ],
  () => {
    if (store.activeNav !== 'settings') store.refreshAll()
  },
)

function onSearchInput() {
  if (searchTimer) clearTimeout(searchTimer)
  searchTimer = setTimeout(() => {
    store.refreshAll()
  }, 180)
}

function clearSearch() {
  store.searchQuery = ''
  store.refreshAll()
}

function selectNav(key: MediaType) {
  store.switchNav(key)
  if (key !== 'game' && batchTagNs.value === 'series') {
    batchTagNs.value = 'tag'
  }
}

const showRatingMenu = ref(false)
const showCleanupFilterMenu = ref(false)

const RATING_LABELS: Record<RatingFilter, string> = {
  all: '评分',
  '5': '5 星',
  '4': '4 星',
  '3': '3 星',
  '2': '2 星',
  '1': '1 星',
  '4plus': '4 星以上',
  '3plus': '3 星以上',
  unrated: '未评分',
}

const activeRatingLabel = computed(() => RATING_LABELS[store.ratingFilter])

const cleanupFilterCount = computed(
  () =>
    (store.untaggedOnly ? 1 : 0) +
    (store.ratingFilter === 'unrated' ? 1 : 0) +
    (store.reviewFilter !== 'all' ? 1 : 0),
)

const isQuickFilterClear = computed(
  () =>
    store.ratingFilter === 'all' &&
    store.clearedFilter === 'all' &&
    store.reviewFilter === 'all' &&
    !store.untaggedOnly,
)

function setRatingFilter(val: RatingFilter) {
  store.ratingFilter = val
  showRatingMenu.value = false
}

function toggleClearedFilter(val: ClearedFilter) {
  store.clearedFilter = store.clearedFilter === val ? 'all' : val
}

function toggleReviewFilter(val: ReviewFilter) {
  store.reviewFilter = store.reviewFilter === val ? 'all' : val
}

function closeFilterMenus() {
  showRatingMenu.value = false
  showCleanupFilterMenu.value = false
}

function resetQuickFilters() {
  store.ratingFilter = 'all'
  store.clearedFilter = 'all'
  store.reviewFilter = 'all'
  store.untaggedOnly = false
  closeFilterMenus()
}

function handleComicCoverClick(item: Item) {
  const selectedText = window.getSelection()?.toString().trim()
  if (selectedText) return
  if (store.batchMode) {
    store.toggleBatchSelect(item.id)
    return
  }
  store.openItem(item)
}

function handleCardClick(item: Item) {
  if (novelDragJustFinished) return
  const selectedText = window.getSelection()?.toString().trim()
  if (selectedText) return
  if (store.batchMode) {
    store.toggleBatchSelect(item.id)
    return
  }
  store.selectedItemId = item.id
}

function handleCardDblClick(item: Item) {
  if (store.batchMode) return
  store.openItem(item)
}

function handleSaveItem(itemId: string, payload: ItemUpdate, silent?: boolean) {
  store.updateItem(itemId, payload, { silent })
}

async function handleBatchTag(mode: 'add' | 'remove') {
  const clean = batchTagInput.value.trim()
  if (!clean) {
    store.showToast('请输入或选择一个 Tag', 'info')
    return
  }
  const raw =
    batchTagNs.value === 'tag'
      ? clean.includes(':')
        ? `tag:${clean}`
        : clean
      : `${batchTagNs.value}:${clean}`
  const ok = await store.batchUpdateTags(raw, mode)
  if (ok) {
    batchTagInput.value = ''
    batchDropdownOpen.value = false
  }
}

function pickBatchSuggestion(ns: string, name: string) {
  batchTagNs.value = (ns === 'circle' || ns === 'series' ? ns : 'tag') as TagNamespace
  batchTagInput.value = name
  batchDropdownOpen.value = false
}

function closeBatchDropdownSoon() {
  window.setTimeout(() => {
    batchDropdownOpen.value = false
  }, 150)
}

function placeholderIcon(type: MediaType) {
  switch (type) {
    case 'game':
      return Gamepad2
    case 'comic':
      return BookOpen
    case 'novel':
      return BookText
    case 'video':
      return Film
    case 'audio':
      return Headphones
  }
}

function openMergeCollectionModal() {
  const selected = store.items.filter((i) => batchSelectedSet.value.has(i.id))
  if (selected.length < 2) {
    store.showToast('请至少选择 2 本漫画再合并为合集', 'info')
    return
  }
  if (selected.some((i) => i.is_collection)) {
    store.showToast('所选条目包含已有合集，请先拆分后再合并', 'info')
    return
  }
  const sortedTitles = [...selected]
    .sort((a, b) => a.rel_path.localeCompare(b.rel_path, undefined, { numeric: true }))
    .map((i) => i.title)
  mergeTitleInput.value = suggestCollectionTitle(sortedTitles)
  showMergeModal.value = true
}

async function confirmMergeCollection() {
  if (mergingCollection.value) return
  mergingCollection.value = true
  try {
    const col = await store.mergeComicCollection(
      [...store.batchSelectedIds],
      mergeTitleInput.value.trim(),
    )
    if (col) {
      showMergeModal.value = false
    }
  } finally {
    mergingCollection.value = false
  }
}

function itemProgressBadge(item: Item): string | null {
  if (item.media_type === 'comic') {
    const p = parseComicProgress(item.progress_json)
    if (!p) return null
    if ((item.volume_count ?? 0) > 1 && p.volume_index != null) {
      return `第${p.volume_index + 1}卷 · ${p.page + 1}/${p.total}`
    }
    return `${p.page + 1}/${p.total}`
  }
  if (item.media_type === 'audio') {
    const p = parseAudioProgress(item.progress_json)
    return p ? `轨 ${p.track + 1}/${p.total}` : null
  }
  if (item.media_type === 'video') {
    const p = parseVideoProgress(item.progress_json)
    return p ? p.label ?? `第${p.episode + 1}集` : null
  }
  if (item.media_type === 'novel') {
    const p = parseNovelProgress(item.progress_json)
    if (!p || p.total_chapters <= 0) return null
    return `${computeNovelPercent(p.chapter, p.total_chapters, p.scroll_ratio)}%`
  }
  return null
}

function novelFormatBadge(item: Item): string | null {
  if (item.media_type !== 'novel') return null
  const ext = item.rel_path.split('.').pop()?.toLowerCase()
  if (ext === 'txt' || ext === 'epub' || ext === 'md' || ext === 'markdown' || ext === 'pdf') {
    return ext === 'markdown' ? 'MD' : ext.toUpperCase()
  }
  return null
}

// --- Pointer Drag-to-Reorder for Novel Compact List ---
const novelDragId = ref<string | null>(null)
const novelDropIndex = ref<number | null>(null)
let novelDragStartY = 0
let novelDragActivated = false
let novelDragJustFinished = false
let novelPendingId: string | null = null

function startNovelDrag(itemId: string, e: PointerEvent) {
  if (e.button !== 0 || store.batchMode) return
  novelPendingId = itemId
  novelDragStartY = e.clientY
  novelDragActivated = false
  window.addEventListener('pointermove', onNovelPointerMove)
  window.addEventListener('pointerup', onNovelPointerUp)
  window.addEventListener('pointercancel', onNovelPointerUp)
}

function onNovelPointerMove(e: PointerEvent) {
  if (!novelPendingId) return
  if (!novelDragActivated) {
    if (Math.abs(e.clientY - novelDragStartY) < 5) return
    novelDragActivated = true
    novelDragId.value = novelPendingId
  }
  const el = document.elementFromPoint(e.clientX, e.clientY)?.closest('[data-novel-row-idx]') as HTMLElement | null
  if (el) {
    const idx = Number(el.dataset.novelRowIdx)
    if (Number.isFinite(idx)) {
      novelDropIndex.value = idx
    }
  }
}

function onNovelPointerUp() {
  window.removeEventListener('pointermove', onNovelPointerMove)
  window.removeEventListener('pointerup', onNovelPointerUp)
  window.removeEventListener('pointercancel', onNovelPointerUp)

  if (novelDragActivated && novelDragId.value && novelDropIndex.value !== null) {
    const fromIdx = store.items.findIndex((i) => i.id === novelDragId.value)
    const toIdx = novelDropIndex.value
    if (fromIdx >= 0 && toIdx >= 0 && fromIdx !== toIdx) {
      const reordered = reorderWithinList(store.items, fromIdx, toIdx)
      store.reorderItems(
        'novel',
        reordered.map((i) => i.id),
      )
    }
    novelDragJustFinished = true
    window.setTimeout(() => {
      novelDragJustFinished = false
    }, 120)
  }

  novelPendingId = null
  novelDragId.value = null
  novelDropIndex.value = null
  novelDragActivated = false
}

onBeforeUnmount(() => {
  window.removeEventListener('pointermove', onNovelPointerMove)
  window.removeEventListener('pointerup', onNovelPointerUp)
  window.removeEventListener('pointercancel', onNovelPointerUp)
})

function videoEpisodeCountBadge(item: Item): string | null {
  if (item.media_type === 'video' && (item.category === 'series' || item.file_count > 1)) {
    return `${item.file_count} 集`
  }
  return null
}

function isGameCleared(item: Item): boolean {
  return item.media_type === 'game' && Boolean(item.is_cleared)
}
</script>

<template>
  <div class="h-screen w-screen flex bg-ds-canvas text-ds-primary">
    <!-- Shared SVG Distress Filter for Classic Cleared Stamp -->
    <svg width="0" height="0" class="fixed pointer-events-none" aria-hidden="true">
      <defs>
        <filter id="ds-stamp-distress-med" x="-15%" y="-15%" width="130%" height="130%">
          <feTurbulence type="fractalNoise" baseFrequency="0.55" numOctaves="4" seed="11" result="noise" />
          <feColorMatrix
            type="matrix"
            values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 -2.1 1.48"
            in="noise"
            result="mask"
          />
          <feComposite in="SourceGraphic" in2="mask" operator="in" result="worn" />
          <feDisplacementMap in="worn" in2="noise" scale="1.4" xChannelSelector="R" yChannelSelector="G" />
        </filter>
      </defs>
    </svg>
    <!-- Left Navigation Sidebar (Tier 1: Deep Charcoal, hosts smooth Tag Drawer below nav items) -->
    <nav class="w-56 shrink-0 border-r border-ds-hairline bg-ds-sidebar flex flex-col select-none">
      <!-- Brand Header -->
      <div class="px-4 py-4 flex items-center gap-2.5 border-b border-ds-hairline shrink-0">
        <div
          class="w-7 h-7 rounded-lg bg-ds-surface border border-ds-subtle flex items-center justify-center text-ds-accent text-[11px] font-bold tracking-tight"
        >
          DS
        </div>
        <div class="min-w-0">
          <div class="text-sm font-semibold tracking-tight text-ds-primary leading-tight">DriveShelf</div>
          <div class="text-[10px] text-ds-muted truncate mt-0.5">
            {{ store.envInfo?.is_portable ? '便携资源库' : '本地资源库' }}
          </div>
        </div>
      </div>

      <!-- Primary Media Tabs -->
      <div class="p-2.5 space-y-1 shrink-0">
        <button
          v-for="item in navItems"
          :key="item.key"
          type="button"
          class="w-full flex items-center justify-between gap-2 px-3 py-2 rounded-lg text-[13px] font-medium transition"
          :class="
            store.activeNav === item.key
              ? 'bg-[var(--accent-soft)] text-ds-accent'
              : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'
          "
          @click="selectNav(item.key)"
        >
          <span class="flex items-center gap-2.5 min-w-0">
            <component :is="item.icon" class="w-4 h-4 shrink-0" />
            <span class="truncate">{{ item.label }}</span>
          </span>
          <span
            v-if="store.navCounts[item.key] > 0"
            class="text-[11px] font-mono"
            :class="store.activeNav === item.key ? 'text-ds-accent' : 'text-ds-muted'"
          >
            {{ store.navCounts[item.key] }}
          </span>
        </button>
      </div>

      <!-- Permanently Docked Tag Directory Slot (Fills empty space below ASMR) -->
      <div class="flex-1 min-h-0 relative overflow-hidden">
        <div
          class="ds-tag-drawer absolute inset-0 border-t border-ds-hairline bg-ds-sidebar flex flex-col"
          :class="{ 'ds-tag-drawer-open': store.activeNav !== 'settings' }"
          :aria-hidden="store.activeNav === 'settings'"
        >
          <TagSidebar
            :grouped-tags="store.groupedTags"
            :all-tags="store.tags"
            :selected-filters="store.selectedTagFilters"
            :media-type="store.activeNav === 'settings' ? undefined : store.activeNav"
            @toggle-filter="store.toggleTagFilter"
            @create-tag="store.createTag"
            @rename-tag="store.renameTag"
            @merge-tags="store.mergeTags"
            @delete-tag="store.deleteTag"
            @reorder-tags="store.reorderTags"
          />
        </div>
      </div>

      <!-- Footer: Settings + Theme Toggle -->
      <div class="p-2.5 border-t border-ds-hairline flex items-center gap-1.5 shrink-0">
        <button
          type="button"
          class="flex-1 flex items-center gap-2.5 px-3 py-2 rounded-lg text-[13px] font-medium transition"
          :class="
            store.activeNav === 'settings'
              ? 'bg-[var(--accent-soft)] text-ds-accent'
              : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'
          "
          @click="store.switchNav('settings')"
        >
          <Settings class="w-4 h-4" />
          <span>设置</span>
        </button>
        <button
          type="button"
          class="p-2 rounded-lg border border-ds-hairline text-ds-secondary hover:text-ds-primary hover:bg-ds-hover transition"
          :title="isDark ? '切换为浅色主题' : '切换为炭黑暗夜主题'"
          @click="applyTheme(!isDark)"
        >
          <Sun v-if="isDark" class="w-4 h-4 text-amber-400" />
          <Moon v-else class="w-4 h-4" />
        </button>
      </div>
    </nav>

    <!-- Main Column -->
    <div class="flex-1 flex flex-col min-w-0 h-full overflow-hidden">
      <template v-if="store.activeNav === 'settings'">
        <header class="h-14 px-6 border-b border-ds-hairline bg-ds-sidebar/50 flex items-center shrink-0">
          <h1 class="text-sm font-semibold text-ds-primary">设置与资源库</h1>
        </header>
        <SettingsPanel />
      </template>

      <template v-else>
        <!-- Top Toolbar (3-column grid keeps search centered & prevents narrow-window overflow) -->
        <header class="h-14 px-4 border-b border-ds-hairline bg-ds-sidebar/40 grid grid-cols-[minmax(0,1fr)_minmax(180px,28rem)_minmax(max-content,1fr)] items-center gap-3 shrink-0 select-none">
          <!-- Left spacer keeps search bar centered -->
          <div aria-hidden="true" />

          <!-- Center: Search (Title + Personal Review + Tag + RJ Code) -->
          <div class="w-full min-w-0">
            <div class="relative w-full">
              <Search class="w-3.5 h-3.5 text-ds-muted absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none" />
              <input
                v-model="store.searchQuery"
                placeholder="搜索标题、我的评价、Tag 或 RJ 编号..."
                class="w-full pl-8 pr-7 py-1.5 rounded-lg border border-ds-subtle bg-ds-inset text-xs text-ds-primary placeholder-ds-muted focus:outline-none focus:border-ds-accent focus:ring-1 focus:ring-[var(--accent-ring)] transition"
                @input="onSearchInput"
              />
              <button
                v-if="store.searchQuery"
                type="button"
                class="absolute right-2 top-1/2 -translate-y-1/2 p-0.5 rounded text-ds-muted hover:text-ds-primary"
                @click="clearSearch"
              >
                <X class="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          <!-- Right: Sort, Batch Tagging, View Mode, Scan -->
          <div class="flex items-center gap-1.5 justify-self-end shrink-0">
            <!-- Sort (No File Size option) -->
            <select
              v-model="store.sortBy"
              class="px-2.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-surface text-xs text-ds-primary focus:outline-none focus:border-ds-accent"
            >
              <template v-if="store.activeNav === 'comic'">
                <option value="default">默认排序（同作者聚拢）</option>
                <option value="updated_desc">最近更新</option>
                <option value="recent_open">最近打开</option>
              </template>
              <template v-else-if="store.activeNav === 'game'">
                <option value="default">默认排序（同社团聚拢）</option>
                <option value="updated_desc">最近更新</option>
                <option value="rating_desc">评分优先</option>
                <option value="recent_open">最近打开</option>
                <option value="play_time_desc">游玩时长</option>
              </template>
              <template v-else>
                <option v-if="store.activeNav === 'novel'" value="manual">自定义排序</option>
                <option value="updated_desc">最近更新</option>
                <option value="rating_desc">评分优先</option>
                <option value="recent_open">最近打开</option>
              </template>
            </select>

            <!-- Batch Multi-Select Toggle -->
            <button
              type="button"
              class="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg border text-xs font-medium transition"
              :class="
                store.batchMode
                  ? 'bg-[var(--accent-soft)] text-ds-accent border-ds-accent/35'
                  : 'border-ds-subtle text-ds-secondary hover:text-ds-primary hover:bg-ds-hover'
              "
              title="多选批量添加/移除 Tag"
              @click="store.toggleBatchMode()"
            >
              <CheckSquare class="w-3.5 h-3.5" />
              <span class="hidden lg:inline">批量打标</span>
            </button>

            <!-- Card Density Toggle (Game & ASMR only: 4 or 5 per row) -->
            <div
              v-if="store.activeNav === 'game' || store.activeNav === 'audio'"
              class="flex rounded-lg border border-ds-subtle overflow-hidden bg-ds-surface"
              title="调整每行卡片数量"
            >
              <button
                type="button"
                class="px-2.5 py-1.5 text-[11px] font-medium whitespace-nowrap transition"
                :class="landscapeColumns === 4 ? 'bg-[var(--accent-soft)] text-ds-accent' : 'text-ds-muted hover:text-ds-primary hover:bg-ds-hover'"
                title="一行 4 张（大卡片）"
                @click="setLandscapeColumns(4)"
              >
                4列
              </button>
              <button
                type="button"
                class="px-2.5 py-1.5 text-[11px] font-medium whitespace-nowrap transition"
                :class="landscapeColumns === 5 ? 'bg-[var(--accent-soft)] text-ds-accent' : 'text-ds-muted hover:text-ds-primary hover:bg-ds-hover'"
                title="一行 5 张（小卡片）"
                @click="setLandscapeColumns(5)"
              >
                5列
              </button>
            </div>

            <!-- Refresh Current Page (Scan + Auto Title/Review/Author Cleanup) -->
            <button
              type="button"
              class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-ds-accent hover:bg-ds-accent-hover text-white text-xs font-medium disabled:opacity-55 transition"
              :disabled="store.scanning"
              title="仅刷新当前页面对应资源库，并自动整理标题、评价与作者标签（绝不改硬盘文件）"
              @click="store.scanAll(store.activeNav)"
            >
              <RefreshCw class="w-3.5 h-3.5" :class="store.scanning ? 'animate-spin' : ''" />
              <span class="hidden md:inline">{{ store.scanning ? (store.scanProgressText || '刷新中') : '刷新' }}</span>
            </button>
          </div>
        </header>

        <!-- Clean Sub-Filter Strip: Video Category (Single Source of Truth) + Quick Rating/Status Filters -->
        <div class="px-4 py-2 border-b border-ds-hairline bg-ds-canvas flex flex-wrap items-center gap-1.5 shrink-0 select-none">
          <!-- Single Video Category Switcher -->
          <div
            v-if="store.activeNav === 'video'"
            class="inline-flex items-center rounded-lg border border-ds-subtle bg-ds-surface p-0.5 mr-2"
          >
            <button
              type="button"
              class="px-2.5 py-1 rounded-md text-xs font-medium transition"
              :class="
                store.activeVideoCategory === 'all'
                  ? 'bg-[var(--accent-soft)] text-ds-accent'
                  : 'text-ds-secondary hover:text-ds-primary'
              "
              @click="store.activeVideoCategory = 'all'"
            >
              全部视频
            </button>
            <button
              type="button"
              class="px-2.5 py-1 rounded-md text-xs font-medium inline-flex items-center gap-1 transition"
              :class="
                store.activeVideoCategory === 'movie'
                  ? 'bg-[var(--accent-soft)] text-ds-accent'
                  : 'text-ds-secondary hover:text-ds-primary'
              "
              @click="store.activeVideoCategory = 'movie'"
            >
              <Clapperboard class="w-3 h-3" />
              电影
            </button>
            <button
              type="button"
              class="px-2.5 py-1 rounded-md text-xs font-medium inline-flex items-center gap-1 transition"
              :class="
                store.activeVideoCategory === 'series'
                  ? 'bg-[var(--accent-soft)] text-ds-accent'
                  : 'text-ds-secondary hover:text-ds-primary'
              "
              @click="store.activeVideoCategory = 'series'"
            >
              <Tv class="w-3 h-3" />
              电视剧
            </button>
          </div>

          <!-- Clean Backdrop to Dismiss Filter Dropdowns -->
          <div
            v-if="showRatingMenu || showCleanupFilterMenu"
            class="fixed inset-0 z-20"
            @click="closeFilterMenus"
          />

          <!-- All Pill -->
          <button
            type="button"
            class="px-2.5 py-1 rounded-full text-[11px] font-medium border transition"
            :class="
              isQuickFilterClear
                ? 'border-ds-accent/40 bg-[var(--accent-soft)] text-ds-accent'
                : 'border-ds-hairline text-ds-secondary hover:border-ds-subtle hover:text-ds-primary'
            "
            @click="resetQuickFilters"
          >
            全部
          </button>

          <!-- Star Rating Dropdown (Exact 1-5, 4+, 3+, Unrated) -->
          <div class="relative z-30">
            <button
              type="button"
              class="px-2.5 py-1 rounded-full text-[11px] font-medium border inline-flex items-center gap-1 transition"
              :class="
                store.ratingFilter !== 'all'
                  ? 'border-amber-500/45 bg-amber-500/15 text-amber-600 dark:text-amber-300'
                  : 'border-ds-hairline text-ds-secondary hover:border-ds-subtle hover:text-ds-primary'
              "
              @click="showCleanupFilterMenu = false; showRatingMenu = !showRatingMenu"
            >
              <Star
                class="w-3 h-3"
                :class="store.ratingFilter !== 'all' && store.ratingFilter !== 'unrated' ? 'fill-amber-400 text-amber-400' : ''"
              />
              <span>{{ activeRatingLabel }}</span>
              <X
                v-if="store.ratingFilter !== 'all'"
                class="w-3 h-3 opacity-75 hover:opacity-100 ml-0.5"
                @click.stop="setRatingFilter('all')"
              />
              <ChevronDown v-else class="w-3 h-3 opacity-65" />
            </button>

            <div
              v-if="showRatingMenu"
              class="absolute left-0 top-full mt-1.5 w-44 rounded-xl border border-ds-subtle bg-ds-surface shadow-2xl p-1.5 space-y-0.5 text-xs"
            >
              <button
                type="button"
                class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center justify-between transition"
                :class="store.ratingFilter === 'all' ? 'bg-[var(--accent-soft)] text-ds-accent font-medium' : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'"
                @click="setRatingFilter('all')"
              >
                <span>全部评分</span>
                <Check v-if="store.ratingFilter === 'all'" class="w-3.5 h-3.5" />
              </button>

              <div class="my-1 border-t border-ds-hairline" />
              <div class="px-2 py-0.5 text-[10px] text-ds-muted">快捷区间</div>
              <button
                v-for="opt in ([['4plus', '4 星以上'], ['3plus', '3 星以上']] as const)"
                :key="opt[0]"
                type="button"
                class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center justify-between transition"
                :class="store.ratingFilter === opt[0] ? 'bg-amber-500/15 text-amber-600 dark:text-amber-300 font-medium' : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'"
                @click="setRatingFilter(opt[0])"
              >
                <span>{{ opt[1] }}</span>
                <Check v-if="store.ratingFilter === opt[0]" class="w-3.5 h-3.5" />
              </button>

              <div class="my-1 border-t border-ds-hairline" />
              <div class="px-2 py-0.5 text-[10px] text-ds-muted">精确星级</div>
              <button
                v-for="n in ([5, 4, 3, 2, 1] as const)"
                :key="n"
                type="button"
                class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center justify-between transition"
                :class="store.ratingFilter === String(n) ? 'bg-amber-500/15 text-amber-600 dark:text-amber-300 font-medium' : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'"
                @click="setRatingFilter(String(n) as RatingFilter)"
              >
                <span class="inline-flex items-center gap-1">
                  <span class="text-amber-400 tracking-tighter text-[11px]">{{ '★'.repeat(n) }}</span>
                  <span class="text-ds-muted text-[11px]">{{ n }} 星</span>
                </span>
                <Check v-if="store.ratingFilter === String(n)" class="w-3.5 h-3.5" />
              </button>

              <div class="my-1 border-t border-ds-hairline" />
              <button
                type="button"
                class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center justify-between transition"
                :class="store.ratingFilter === 'unrated' ? 'bg-[var(--accent-soft)] text-ds-accent font-medium' : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'"
                @click="setRatingFilter('unrated')"
              >
                <span>未评分</span>
                <Check v-if="store.ratingFilter === 'unrated'" class="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          <!-- Game-Only Cleared Status Pills (linked directly to green stamp) -->
          <template v-if="store.activeNav === 'game'">
            <span class="h-3.5 w-px bg-ds-hairline mx-0.5" />
            <button
              type="button"
              class="px-2.5 py-1 rounded-full text-[11px] font-medium border transition"
              :class="
                store.clearedFilter === 'cleared'
                  ? 'border-emerald-700/45 bg-emerald-700/15 text-emerald-800 dark:border-emerald-500/40 dark:bg-emerald-600/20 dark:text-emerald-300'
                  : 'border-ds-hairline text-ds-secondary hover:border-ds-subtle hover:text-ds-primary'
              "
              @click="toggleClearedFilter('cleared')"
            >
              已通关
            </button>
            <button
              type="button"
              class="px-2.5 py-1 rounded-full text-[11px] font-medium border transition"
              :class="
                store.clearedFilter === 'uncleared'
                  ? 'border-ds-accent/40 bg-[var(--accent-soft)] text-ds-accent'
                  : 'border-ds-hairline text-ds-secondary hover:border-ds-subtle hover:text-ds-primary'
              "
              @click="toggleClearedFilter('uncleared')"
            >
              未通关
            </button>
          </template>

          <!-- Right Group: Low-frequency Cleanup Filters + Comic Auto-Group -->
          <div class="ml-auto flex items-center gap-1.5">
            <div class="relative z-30">
              <button
                type="button"
                class="px-2.5 py-1 rounded-full text-[11px] font-medium border inline-flex items-center gap-1 transition"
                :class="
                  cleanupFilterCount > 0
                    ? 'border-ds-accent/40 bg-[var(--accent-soft)] text-ds-accent'
                    : 'border-ds-hairline text-ds-secondary hover:border-ds-subtle hover:text-ds-primary'
                "
                title="按缺少标签、缺少评分或评语状态筛选，方便批量整理"
                @click="showRatingMenu = false; showCleanupFilterMenu = !showCleanupFilterMenu"
              >
                <ListFilter class="w-3 h-3" />
                <span>待整理</span>
                <span
                  v-if="cleanupFilterCount > 0"
                  class="px-1 leading-tight rounded-full bg-ds-accent text-white text-[10px] font-mono"
                >
                  {{ cleanupFilterCount }}
                </span>
                <ChevronDown class="w-3 h-3 opacity-65" />
              </button>

              <div
                v-if="showCleanupFilterMenu"
                class="absolute right-0 top-full mt-1.5 w-48 rounded-xl border border-ds-subtle bg-ds-surface shadow-2xl p-1.5 space-y-0.5 text-xs"
              >
                <div class="px-2 py-1 text-[10px] text-ds-muted">筛选缺少资料的作品</div>
                <button
                  type="button"
                  class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center justify-between transition"
                  :class="store.untaggedOnly ? 'bg-[var(--accent-soft)] text-ds-accent font-medium' : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'"
                  @click="store.untaggedOnly = !store.untaggedOnly"
                >
                  <span>还没打标签</span>
                  <Check v-if="store.untaggedOnly" class="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center justify-between transition"
                  :class="store.ratingFilter === 'unrated' ? 'bg-[var(--accent-soft)] text-ds-accent font-medium' : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'"
                  @click="store.ratingFilter = store.ratingFilter === 'unrated' ? 'all' : 'unrated'"
                >
                  <span>还没评分</span>
                  <Check v-if="store.ratingFilter === 'unrated'" class="w-3.5 h-3.5" />
                </button>
                <div class="my-1 border-t border-ds-hairline" />
                <button
                  type="button"
                  class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center justify-between transition"
                  :class="store.reviewFilter === 'no_review' ? 'bg-[var(--accent-soft)] text-ds-accent font-medium' : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'"
                  @click="toggleReviewFilter('no_review')"
                >
                  <span>没写评语</span>
                  <Check v-if="store.reviewFilter === 'no_review'" class="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center justify-between transition"
                  :class="store.reviewFilter === 'has_review' ? 'bg-[var(--accent-soft)] text-ds-accent font-medium' : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'"
                  @click="toggleReviewFilter('has_review')"
                >
                  <span>已写评语</span>
                  <Check v-if="store.reviewFilter === 'has_review'" class="w-3.5 h-3.5" />
                </button>
                <template v-if="cleanupFilterCount > 0">
                  <div class="my-1 border-t border-ds-hairline" />
                  <button
                    type="button"
                    class="w-full px-2.5 py-1 rounded-lg text-center text-[11px] text-ds-muted hover:text-ds-primary hover:bg-ds-hover transition"
                    @click="store.untaggedOnly = false; store.reviewFilter = 'all'; if (store.ratingFilter === 'unrated') store.ratingFilter = 'all'; closeFilterMenus()"
                  >
                    清空待整理筛选
                  </button>
                </template>
              </div>
            </div>

            <!-- Comic-only quick entry to Smart Multi-Volume Auto Grouping -->
            <button
              v-if="store.activeNav === 'comic'"
              type="button"
              class="inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-[11px] font-medium border border-sky-500/35 bg-sky-500/10 text-sky-600 dark:text-sky-300 hover:bg-sky-500/20 transition"
              title="自动识别同系列分卷与可追加的新卷，一键合并为合集卡片（绝不移动硬盘文件）"
              @click="store.showVolumeGroupModal = true"
            >
              <Layers class="w-3 h-3" />
              自动识别分卷
            </button>
          </div>
        </div>

        <!-- Active Tag Filter Pills (Clean display, no English prefix) -->
        <div
          v-if="store.selectedTagFilters.length > 0"
          class="px-4 py-1.5 border-b border-ds-hairline bg-ds-sidebar/30 flex flex-wrap gap-1.5 items-center shrink-0 select-none"
        >
          <span class="text-[11px] text-ds-muted">Tag 筛选：</span>
          <button
            v-for="raw in store.selectedTagFilters"
            :key="raw"
            type="button"
            class="inline-flex items-center gap-1.5 text-[11px] font-medium px-2.5 py-0.5 rounded-full border transition hover:border-rose-500/40 hover:text-rose-500"
            :class="tagPillClass(displayTagFilter(raw).namespace)"
            @click="store.toggleTagFilter(raw)"
          >
            <span class="w-1.5 h-1.5 rounded-full" :class="tagDotClass(displayTagFilter(raw).namespace)" />
            <span>{{ displayTagFilter(raw).name }}</span>
            <X class="w-3 h-3 opacity-70" />
          </button>
          <button
            type="button"
            class="text-[11px] text-ds-muted hover:text-ds-primary ml-1 underline"
            @click="store.selectedTagFilters = []; store.refreshAll()"
          >
            清空
          </button>
        </div>

        <!-- Workspace: Content Grid/List (Zero shift when toggling Tag drawer!) -->
        <div class="flex-1 flex min-h-0 overflow-hidden">
          <div class="flex-1 flex flex-col min-w-0 overflow-hidden">
            <main class="flex-1 overflow-y-auto p-5">
              <!-- Empty State -->
              <div
                v-if="store.items.length === 0"
                class="h-full flex flex-col items-center justify-center text-ds-muted gap-3"
              >
                <HardDrive class="w-10 h-10 opacity-30" />
                <div class="text-sm font-medium text-ds-secondary">
                  {{
                    store.activeNav === 'video' && store.activeVideoCategory === 'movie'
                      ? '「电影」分区暂无内容'
                      : store.activeNav === 'video' && store.activeVideoCategory === 'series'
                        ? '「电视剧」分区暂无内容'
                        : '没有找到符合条件的资源'
                  }}
                </div>
                <div class="flex items-center gap-2">
                  <button
                    v-if="store.hasActiveQuickFilters || store.searchQuery"
                    type="button"
                    class="px-3.5 py-1.5 rounded-lg border border-ds-subtle text-xs text-ds-primary hover:bg-ds-hover transition"
                    @click="store.clearFilters(); store.searchQuery = ''; store.refreshAll()"
                  >
                    重置筛选条件
                  </button>
                  <button
                    v-if="store.libraries.length === 0"
                    type="button"
                    class="px-3.5 py-1.5 rounded-lg bg-ds-accent text-white text-xs font-medium hover:bg-ds-accent-hover transition"
                    @click="store.switchNav('settings')"
                  >
                    去添加资源库目录
                  </button>
                </div>
              </div>

              <!-- Compact List Only Mode for Novels (Zero Cover Grid, Drag-to-Reorder) -->
              <div
                v-else-if="store.activeNav === 'novel'"
                class="rounded-xl border border-ds-hairline bg-ds-surface overflow-hidden"
              >
                <table class="w-full text-xs">
                  <thead class="bg-ds-sidebar/60 text-ds-secondary text-left border-b border-ds-hairline select-none">
                    <tr>
                      <th v-if="store.batchMode" class="px-3 py-2 w-9" />
                      <th v-else class="pl-2.5 pr-1 py-2 w-7" />
                      <th class="px-2.5 py-2 font-medium">书名</th>
                      <th class="px-3 py-2 font-medium w-56 hidden md:table-cell">标签</th>
                      <th class="px-3 py-2 font-medium w-32">评分</th>
                    </tr>
                  </thead>
                  <tbody class="divide-y divide-ds-hairline">
                    <tr
                      v-for="(item, idx) in store.items"
                      :key="item.id"
                      :data-novel-row-idx="idx"
                      class="cursor-pointer transition group select-none"
                      :class="[
                        batchSelectedSet.has(item.id) || store.selectedItemId === item.id
                          ? 'bg-[var(--accent-soft)]'
                          : 'hover:bg-ds-hover/70',
                        novelDragId === item.id ? 'opacity-45' : '',
                        novelDropIndex === idx && novelDragId && novelDragId !== item.id
                          ? 'ring-2 ring-inset ring-[var(--accent)]'
                          : '',
                      ]"
                      @click="handleCardClick(item)"
                      @dblclick="handleCardDblClick(item)"
                    >
                      <td v-if="store.batchMode" class="px-3 py-2">
                        <input
                          type="checkbox"
                          :checked="batchSelectedSet.has(item.id)"
                          class="rounded accent-[var(--accent)] pointer-events-none"
                        />
                      </td>
                      <td
                        v-else
                        class="pl-2.5 pr-1 py-2 text-ds-muted/60 hover:text-ds-primary cursor-grab active:cursor-grabbing"
                        title="按住拖动调整小说顺序"
                        @pointerdown.stop.prevent="startNovelDrag(item.id, $event)"
                        @click.stop
                      >
                        <GripVertical class="w-3.5 h-3.5" />
                      </td>
                      <td class="px-2.5 py-2 max-w-lg">
                        <div class="flex items-center gap-2 min-w-0">
                          <span
                            v-if="novelFormatBadge(item)"
                            class="text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded border border-ds-subtle bg-ds-inset text-ds-secondary shrink-0"
                          >
                            {{ novelFormatBadge(item) }}
                          </span>
                          <span class="font-medium text-[13px] text-ds-primary truncate select-text" :title="item.title">
                            {{ item.title }}
                          </span>
                        </div>
                      </td>
                      <td class="px-3 py-2 hidden md:table-cell">
                        <div class="flex flex-wrap gap-1">
                          <span
                            v-for="t in item.tags.slice(0, 3)"
                            :key="t.id"
                            class="inline-flex items-center gap-1 text-[10px] font-medium px-1.5 py-0.5 rounded border"
                            :class="tagPillClass(t.namespace)"
                          >
                            <span class="w-1 h-1 rounded-full" :class="tagDotClass(t.namespace)" />
                            {{ t.name }}
                          </span>
                        </div>
                      </td>
                      <td class="px-3 py-2" @click.stop>
                        <StarRating
                          :model-value="item.rating"
                          size="xs"
                          @change="(val) => store.setItemRating(item.id, val)"
                        />
                      </td>
                    </tr>
                  </tbody>
                </table>
              </div>

              <!-- Grid Mode (Container-Adaptive + Aspect-Aware Covers + Zero Clutter) -->
              <div v-else :class="gridLayoutClass">
                <article
                  v-for="item in store.items"
                  :key="item.id"
                  role="button"
                  tabindex="0"
                  class="group relative rounded-xl overflow-hidden border bg-ds-surface flex flex-col cursor-pointer transition-all duration-150 hover:-translate-y-0.5 hover:shadow-lg hover:shadow-black/20"
                  :class="
                    batchSelectedSet.has(item.id)
                      ? 'border-ds-accent ring-2 ring-[var(--accent-ring)]'
                      : store.isGameRunning(item.id)
                        ? 'border-emerald-500/75 ring-2 ring-emerald-500/40'
                        : store.selectedItemId === item.id
                          ? 'border-ds-accent/80 ring-1 ring-[var(--accent-ring)]'
                          : 'border-ds-hairline hover:border-ds-subtle'
                  "
                  @click="handleCardClick(item)"
                  @dblclick="handleCardDblClick(item)"
                >
                  <!-- Aspect-Aware Zero-Crop Cover Frame -->
                  <div
                    class="w-full relative overflow-hidden bg-ds-inset"
                    :class="coverAspectClass(item.media_type)"
                    :title="item.media_type === 'comic' && !store.batchMode ? '点击封面直接阅读 · 点击下方文字查看详情' : undefined"
                    @click="item.media_type === 'comic' ? ($event.stopPropagation(), handleComicCoverClick(item)) : undefined"
                  >
                    <template v-if="item.cover_abs && !brokenCoverIds.has(item.id)">
                      <!-- Soft blurred ambient fill mounted ONLY after load confirms mismatched aspect ratio -->
                      <img
                        v-if="hasCoverBackdrop(item)"
                        :src="`${convertFileSrc(item.cover_abs)}?v=${store.coverVersion}`"
                        alt=""
                        aria-hidden="true"
                        loading="lazy"
                        class="absolute inset-0 w-full h-full object-cover scale-125 blur-xl opacity-30 dark:opacity-35 brightness-95 dark:brightness-75 pointer-events-none select-none"
                      />
                      <img
                        :src="`${convertFileSrc(item.cover_abs)}?v=${store.coverVersion}`"
                        :alt="item.title"
                        loading="lazy"
                        class="relative z-[1] w-full h-full transition-transform duration-300"
                        :class="
                          isCoverContained(item)
                            ? 'object-contain group-hover:scale-[1.02] drop-shadow-[0_2px_8px_rgba(0,0,0,0.22)] dark:drop-shadow-[0_4px_12px_rgba(0,0,0,0.45)]'
                            : 'object-cover group-hover:scale-[1.03]'
                        "
                        @load="onCoverLoad(item.id, $event)"
                        @error="markCoverBroken(item.id)"
                      />
                    </template>
                    <!-- Restrained No-Cover Placeholder (NO duplicated title text!) -->
                    <div
                      v-else
                      class="w-full h-full flex flex-col items-center justify-center gap-2 text-ds-muted/50 bg-gradient-to-b from-ds-surface to-ds-inset"
                    >
                      <component :is="placeholderIcon(item.media_type)" class="w-8 h-8 opacity-40" />
                      <span class="text-[10px] opacity-0 group-hover:opacity-80 transition">
                        点开添加封面
                      </span>
                    </div>

                    <!-- Batch Selection Checkbox -->
                    <div
                      v-if="store.batchMode"
                      class="absolute top-2 left-2 z-[2] w-5 h-5 rounded-md border flex items-center justify-center transition shadow-sm"
                      :class="
                        batchSelectedSet.has(item.id)
                          ? 'bg-ds-accent border-ds-accent text-white'
                          : 'bg-black/55 border-white/50 text-transparent'
                      "
                    >
                      <Check class="w-3.5 h-3.5" />
                    </div>

                    <!-- Live Steam-Style Running Game Badge -->
                    <span
                      v-if="item.media_type === 'game' && store.isGameRunning(item.id) && !store.batchMode"
                      class="absolute top-2 left-2 z-[3] text-[10px] font-semibold px-2 py-0.5 rounded-full bg-emerald-600/95 text-white backdrop-blur-sm inline-flex items-center gap-1.5 shadow-md"
                    >
                      <span class="w-1.5 h-1.5 rounded-full bg-emerald-200 animate-pulse" />
                      运行中
                    </span>

                    <!-- Video Episode Count (Only when multi-episode series) -->
                    <span
                      v-if="videoEpisodeCountBadge(item) && !store.batchMode"
                      class="absolute top-2 left-2 z-[2] text-[10px] font-medium px-1.5 py-0.5 rounded bg-black/65 text-white/90 backdrop-blur-sm"
                    >
                      {{ videoEpisodeCountBadge(item) }}
                    </span>

                    <!-- Comic Multi-Volume Count Badge -->
                    <span
                      v-if="item.media_type === 'comic' && (item.volume_count ?? 0) > 1 && !store.batchMode"
                      class="absolute top-2 left-2 z-[2] text-[10px] font-medium px-1.5 py-0.5 rounded bg-black/70 text-white/95 backdrop-blur-sm inline-flex items-center gap-1"
                    >
                      <Layers class="w-3 h-3 text-sky-300" />
                      {{ item.volume_count }} 卷
                    </span>

                    <!-- Open Comic Tab Indicator -->
                    <span
                      v-if="item.media_type === 'comic' && openComicTabIds.has(item.id) && !store.batchMode"
                      class="absolute bottom-2 left-2 z-[2] text-[10px] font-medium px-1.5 py-0.5 rounded bg-sky-500/90 text-white backdrop-blur-sm inline-flex items-center gap-1 shadow-sm"
                    >
                      <BookOpen class="w-2.5 h-2.5" />
                      阅读中
                    </span>

                    <!-- Comic Cover Click-to-Read Hover Hint -->
                    <div
                      v-if="item.media_type === 'comic' && !store.batchMode"
                      class="absolute inset-0 z-[2] flex items-center justify-center bg-black/0 group-hover:bg-black/25 opacity-0 group-hover:opacity-100 transition pointer-events-none"
                    >
                      <span class="px-2.5 py-1 rounded-full bg-black/75 text-white text-[11px] font-medium backdrop-blur-sm inline-flex items-center gap-1 shadow-md">
                        <BookOpen class="w-3 h-3 text-sky-300" />
                        点击阅读
                      </span>
                    </div>

                    <!-- Novel Format Badge (TXT / EPUB / MD / PDF) -->
                    <span
                      v-if="novelFormatBadge(item) && !store.batchMode"
                      class="absolute top-2 left-2 z-[2] text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded bg-black/65 text-white/90 backdrop-blur-sm"
                    >
                      {{ novelFormatBadge(item) }}
                    </span>

                    <!-- Progress Badge (Comic / Audio / Video / Novel when tracked) -->
                    <span
                      v-if="itemProgressBadge(item)"
                      class="absolute top-2 right-2 z-[2] text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded bg-amber-500/95 text-neutral-950"
                    >
                      {{ itemProgressBadge(item) }}
                    </span>

                    <!-- External RJ Code: ONLY shown on ASMR -->
                    <span
                      v-if="item.media_type === 'audio' && item.external_code"
                      class="absolute bottom-2 right-2 z-[2] text-[10px] font-mono font-medium px-1.5 py-0.5 rounded bg-black/75 text-amber-300 border border-white/10 select-text"
                      @click.stop
                    >
                      {{ item.external_code }}
                    </span>
                  </div>

                  <!-- Clean Card Body: Fixed-height Title + Fixed-height Tag Row + 5 Stars -->
                  <div class="p-3 flex-1 flex flex-col gap-2">
                    <h3
                      class="text-[13px] font-medium line-clamp-2 leading-snug h-[2.75em] text-ds-primary select-text"
                      :title="item.title"
                    >
                      {{ item.title }}
                    </h3>

                    <div
                      class="flex items-center gap-1 overflow-hidden"
                      :class="
                        item.media_type === 'game'
                          ? 'h-[44px] flex-wrap content-start'
                          : 'h-[20px] flex-nowrap'
                      "
                      :title="item.tags.length > 0 ? item.tags.map((t) => t.name).join('、') : undefined"
                    >
                      <span
                        v-for="t in item.tags.slice(0, maxCardTags(item.media_type))"
                        :key="t.id"
                        class="inline-flex items-center gap-1 text-[10px] leading-[14px] font-medium px-1.5 py-0.5 rounded border min-w-0 max-w-[108px]"
                        :class="tagPillClass(t.namespace)"
                      >
                        <span class="w-1 h-1 rounded-full shrink-0" :class="tagDotClass(t.namespace)" />
                        <span class="truncate">{{ t.name }}</span>
                      </span>
                      <span
                        v-if="item.tags.length > maxCardTags(item.media_type)"
                        class="text-[10px] leading-[14px] text-ds-muted font-mono whitespace-nowrap shrink-0 px-0.5"
                      >
                        +{{ item.tags.length - maxCardTags(item.media_type) }}
                      </span>
                    </div>

                    <!-- Footer: Pure 5-Star Rating + Game Play Time (NO file size) -->
                    <div class="mt-auto pt-1.5 border-t border-ds-hairline flex items-center justify-between gap-2">
                      <StarRating
                        :model-value="item.rating"
                        size="xs"
                        @change="(val) => store.setItemRating(item.id, val)"
                      />
                      <span
                        v-if="item.media_type === 'game' && (store.isGameRunning(item.id) || formatPlayTime(item.play_time_sec))"
                        class="inline-flex items-center gap-1 text-[11px] font-mono shrink-0"
                        :class="store.isGameRunning(item.id) ? 'text-emerald-600 dark:text-emerald-400 font-semibold' : 'text-ds-muted'"
                        :title="store.isGameRunning(item.id) ? '正在运行中' : `已游玩 ${formatPlayTime(item.play_time_sec)}`"
                      >
                        <Clock class="w-3 h-3 opacity-80" />
                        {{ store.isGameRunning(item.id) ? (formatPlayTime(item.play_time_sec) ?? '运行中') : formatPlayTime(item.play_time_sec) }}
                      </span>
                    </div>
                  </div>

                  <!-- Distressed Green Double-Ring Cleared Stamp (Clipped by Card Edge) -->
                  <ClearedStamp v-if="isGameCleared(item)" :is-dark="isDark" />
                </article>
              </div>
            </main>

            <!-- Multi-Select Batch Tagging Action Bar (Sits cleanly above AudioPlayerBar) -->
            <div
              v-if="store.batchMode"
              class="shrink-0 px-4 py-2.5 border-t border-ds-subtle bg-ds-surface flex flex-wrap items-center gap-2.5 select-none"
            >
              <span class="text-xs font-medium text-ds-primary">
                已选 <strong class="font-mono text-ds-accent">{{ store.batchSelectedIds.length }}</strong> 项
              </span>
              <button
                type="button"
                class="text-xs text-ds-secondary hover:text-ds-primary underline"
                @click="store.selectAllVisible"
              >
                全选当前
              </button>
              <button
                v-if="store.batchSelectedIds.length > 0"
                type="button"
                class="text-xs text-ds-muted hover:text-ds-primary underline"
                @click="store.clearBatchSelection"
              >
                清空
              </button>

              <div class="flex items-center gap-1.5 ml-auto flex-wrap">
                <select
                  v-model="batchTagNs"
                  class="px-2 py-1.5 rounded-lg border border-ds-subtle bg-ds-inset text-xs text-ds-primary focus:outline-none focus:border-ds-accent"
                >
                  <option value="circle">社团/作者</option>
                  <option v-if="store.activeNav === 'game'" value="series">系列</option>
                  <option value="tag">标签</option>
                </select>

                <div class="relative">
                  <input
                    v-model="batchTagInput"
                    :placeholder="`输入或选择${batchTagNsLabel}...`"
                    class="w-44 px-2.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-inset text-xs text-ds-primary placeholder-ds-muted focus:outline-none focus:border-ds-accent"
                    @focus="batchDropdownOpen = true"
                    @click="batchDropdownOpen = true"
                    @input="batchDropdownOpen = true"
                    @blur="closeBatchDropdownSoon"
                    @keydown.enter.prevent="handleBatchTag('add')"
                    @keydown.esc="batchDropdownOpen = false"
                  />
                  <div
                    v-if="batchDropdownOpen"
                    class="absolute bottom-full left-0 mb-1 min-w-[14rem] max-h-60 overflow-y-auto rounded-lg border border-ds-subtle bg-ds-surface shadow-xl p-1 z-30"
                  >
                    <template v-if="batchTagSuggestions.length > 0">
                      <button
                        v-for="cand in batchTagSuggestions"
                        :key="cand.id"
                        type="button"
                        class="w-full px-2 py-1.5 rounded text-left text-xs flex items-center justify-between gap-2 text-ds-secondary hover:bg-ds-hover hover:text-ds-primary"
                        @mousedown.prevent="pickBatchSuggestion(cand.namespace, cand.name)"
                      >
                        <span class="flex items-center gap-1.5 min-w-0">
                          <span class="w-1.5 h-1.5 rounded-full shrink-0" :class="tagDotClass(cand.namespace)" />
                          <span class="truncate">{{ cand.name }}</span>
                        </span>
                        <span v-if="cand.count > 0" class="text-[10px] font-mono text-ds-muted shrink-0">
                          {{ cand.count }}
                        </span>
                      </button>
                    </template>
                    <div
                      v-else
                      class="px-2.5 py-2 text-[11px] text-ds-muted"
                    >
                      {{
                        batchTagInput.trim()
                          ? `暂无匹配的${batchTagNsLabel}，可直接添加`
                          : `当前暂无可选的${batchTagNsLabel}`
                      }}
                    </div>
                  </div>
                </div>

                <button
                  type="button"
                  class="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-ds-accent hover:bg-ds-accent-hover text-white text-xs font-medium disabled:opacity-40 transition"
                  :disabled="store.batchSelectedIds.length === 0 || !batchTagInput.trim()"
                  @click="handleBatchTag('add')"
                >
                  <Plus class="w-3.5 h-3.5" />
                  批量添加
                </button>
                <button
                  type="button"
                  class="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg border border-rose-500/40 text-rose-500 hover:bg-rose-500/10 text-xs font-medium disabled:opacity-40 transition"
                  :disabled="store.batchSelectedIds.length === 0 || !batchTagInput.trim()"
                  @click="handleBatchTag('remove')"
                >
                  <Minus class="w-3.5 h-3.5" />
                  批量移除
                </button>
                <button
                  v-if="store.activeNav === 'comic'"
                  type="button"
                  class="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg border border-sky-500/40 bg-sky-500/12 text-sky-600 dark:text-sky-300 hover:bg-sky-500/20 text-xs font-medium disabled:opacity-40 transition"
                  :disabled="store.batchSelectedIds.length < 2"
                  title="将勾选的多卷漫画合并为书架上的一张卡片（不改动硬盘文件）"
                  @click="openMergeCollectionModal"
                >
                  <Layers class="w-3.5 h-3.5" />
                  合并为合集
                </button>
                <button
                  type="button"
                  class="px-2.5 py-1.5 rounded-lg text-xs text-ds-secondary hover:bg-ds-hover transition"
                  @click="store.toggleBatchMode(false)"
                >
                  退出
                </button>
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- Minimized Multi-Tab Comic Bar -->
      <ComicTabBar
        v-if="store.comicTabs.length > 0 && store.comicReaderMinimized"
        :tabs="store.comicTabs"
        :groups="store.comicTabGroups"
        :active-tab-id="store.activeComicTabId"
        @restore="store.restoreComicReader"
        @close-tab="store.closeComicTab"
        @close-all="store.closeAllComicTabs"
      />

      <!-- Persistent Minimal ASMR Audio Bar -->
      <AudioPlayerBar
        v-if="store.activeAudio"
        :manifest="store.activeAudio.manifest"
        :initial-progress="store.activeAudio.initialProgress"
        :cover-version="store.coverVersion"
        @close="store.activeAudio = null"
        @save-progress="(p) => store.activeAudio && store.saveItemProgress(store.activeAudio.manifest.item_id, p)"
        @open-external="store.openExternalFile"
      />
    </div>

    <!-- Vnite-Style Immersive Detail Modal (Does NOT squeeze grid!) -->
    <DetailModal
      v-if="store.selectedItem"
      :item="store.selectedItem"
      :all-tags="store.tags"
      :cover-version="store.coverVersion"
      :initial-cover-size="coverSizes[store.selectedItem.id] ?? null"
      :locale-emulator-configured="Boolean(store.config.locale_emulator_path.trim())"
      :is-running="store.isGameRunning(store.selectedItem.id)"
      :suppressed="Boolean((store.comicTabs.length > 0 && !store.comicReaderMinimized) || store.activeNovel || store.activeVideo || store.showVolumeGroupModal || store.activeCoverCrop || showMergeModal)"
      :load-executables="store.listGameExecutables"
      :load-comic-volumes="store.getComicVolumes"
      :load-comic-folder-volumes="store.listComicFolderVolumes"
      :append-candidates="store.items"
      @close="store.selectedItemId = null"
      @save="handleSaveItem"
      @open="store.openItem"
      @open-comic-volume="(it, volIdx) => store.openComic(it, volIdx)"
      @reorder-comic-volumes="store.reorderCollectionVolumes"
      @reorder-comic-folder-volumes="store.reorderComicFolderVolumes"
      @append-comic-volumes="store.appendComicVolumesToCollection"
      @remove-comic-volume="store.removeVolumeFromCollection"
      @split-comic-collection="store.splitComicCollection"
      @open-episodes="store.openVideoEpisodes"
      @open-folder="store.openFolder"
      @delete-comic="store.deleteComicItem"
      @delete-comic-volume="store.deleteComicVolume"
      @regenerate-cover="store.regenerateCover"
      @open-cover-crop="store.openCoverCrop"
      @set-cover-file="store.setItemCoverFromFile"
      @set-cover-bytes="store.setItemCoverFromBytes"
      @toggle-tag="store.toggleItemTag"
      @jump-tag="store.jumpToTagFilter"
      @set-rating="store.setItemRating"
      @set-cleared="store.setItemCleared"
      @notify-error="(msg) => store.showToast(msg, 'error')"
    />

    <!-- Lossless Cover Crop Modal -->
    <CoverCropModal
      v-if="store.activeCoverCrop"
      :item-title="store.activeCoverCrop.itemTitle"
      :source-info="store.activeCoverCrop.sourceInfo"
      :cover-version="store.coverVersion"
      @close="store.activeCoverCrop = null"
      @apply="(crop) => store.activeCoverCrop && store.applyCoverCrop(store.activeCoverCrop.sourceInfo.item_id, crop)"
      @auto-crop="() => store.activeCoverCrop && store.autoCropCover(store.activeCoverCrop.sourceInfo.item_id)"
    />

    <!-- Smart Multi-Volume Comic Auto-Grouping Modal -->
    <ComicVolumeGroupModal
      v-if="store.showVolumeGroupModal"
      :load-preview="store.previewComicVolumeGroups"
      :apply-entries="store.applyComicVolumeGroups"
      @close="store.showVolumeGroupModal = false"
    />

    <!-- Merge Comic Volumes Modal -->
    <div
      v-if="showMergeModal"
      class="fixed inset-0 z-50 bg-black/65 backdrop-blur-sm flex items-center justify-center p-4"
      @click.self="!mergingCollection && (showMergeModal = false)"
    >
      <div class="w-full max-w-md rounded-2xl border border-ds-subtle bg-ds-surface shadow-2xl overflow-hidden">
        <header class="px-5 py-3.5 border-b border-ds-hairline flex items-center justify-between">
          <div class="flex items-center gap-2">
            <Layers class="w-4 h-4 text-sky-400" />
            <h3 class="text-sm font-semibold text-ds-primary">合并为多卷合集</h3>
          </div>
          <button
            type="button"
            class="p-1 rounded-lg hover:bg-ds-hover text-ds-muted hover:text-ds-primary"
            :disabled="mergingCollection"
            @click="showMergeModal = false"
          >
            <X class="w-4 h-4" />
          </button>
        </header>
        <div class="p-5 space-y-3 text-xs">
          <p class="text-ds-secondary leading-relaxed">
            将已选中的 <strong class="font-mono text-ds-primary">{{ store.batchSelectedIds.length }}</strong> 卷合并为书架上的一张卡片，阅读时支持无缝跨卷与精确跳卷。
            <span class="text-emerald-500">硬盘上的原压缩包完全不会移动或修改。</span>
          </p>
          <div class="space-y-1">
            <label class="text-ds-secondary font-medium">合集卡片标题</label>
            <input
              v-model="mergeTitleInput"
              placeholder="输入合集书名..."
              class="w-full px-3 py-2 rounded-lg border border-ds-subtle bg-ds-inset text-sm text-ds-primary focus:outline-none focus:border-ds-accent"
              @keydown.enter.prevent="confirmMergeCollection"
            />
          </div>
        </div>
        <footer class="px-5 py-3 border-t border-ds-hairline bg-ds-sidebar/50 flex justify-end gap-2">
          <button
            type="button"
            class="px-3.5 py-1.5 rounded-lg text-xs text-ds-secondary hover:bg-ds-hover transition"
            :disabled="mergingCollection"
            @click="showMergeModal = false"
          >
            取消
          </button>
          <button
            type="button"
            class="px-4 py-1.5 rounded-lg text-xs font-semibold bg-ds-accent hover:bg-ds-accent-hover text-white disabled:opacity-50 transition"
            :disabled="mergingCollection || !mergeTitleInput.trim()"
            @click="confirmMergeCollection"
          >
            {{ mergingCollection ? '合并中...' : '确认合并' }}
          </button>
        </footer>
      </div>
    </div>

    <!-- Browser-Style Multi-Tab Comic Reader Overlay -->
    <ComicReader
      v-if="store.comicTabs.length > 0"
      :tabs="store.comicTabs"
      :groups="store.comicTabGroups"
      :active-tab-id="store.activeComicTabId"
      :minimized="store.comicReaderMinimized"
      @switch-tab="store.switchComicTab"
      @close-tab="store.closeComicTab"
      @close-other-tabs="store.closeOtherComicTabs"
      @minimize="store.minimizeComicReader"
      @close-all="store.closeAllComicTabs"
      @reorder-tabs="store.reorderComicTabs"
      @create-group="store.createComicTabGroup"
      @assign-group="store.assignTabToGroup"
      @update-group="store.updateComicTabGroup"
      @toggle-group-collapse="store.toggleComicTabGroupCollapse"
      @ungroup="store.ungroupComicTabGroup"
      @close-group="store.closeComicTabGroup"
      @save-progress="(itemId, p) => store.saveItemProgress(itemId, p)"
    />

    <!-- Fullscreen High-Craft Novel Reader Overlay -->
    <NovelReader
      v-if="store.activeNovel"
      :manifest="store.activeNovel.manifest"
      :initial-progress="store.activeNovel.initialProgress"
      @close="store.activeNovel = null"
      @save-progress="(p) => store.activeNovel && store.saveItemProgress(store.activeNovel.manifest.item_id, p)"
      @open-external="store.openExternalFile"
    />

    <!-- Video Episodes Selector Modal -->
    <VideoEpisodesModal
      v-if="store.activeVideo"
      :manifest="store.activeVideo.manifest"
      :initial-progress="store.activeVideo.initialProgress"
      @close="store.activeVideo = null"
      @play-episode="(ep) => store.activeVideo && store.playVideoEpisode(store.activeVideo.manifest.item_id, ep, store.activeVideo.manifest.episodes.length)"
    />

    <!-- Toast (Automatically shifts up to avoid overlapping Bottom Bars!) -->
    <div
      v-if="store.toast"
      class="fixed right-5 z-[60] px-4 py-2.5 rounded-lg shadow-xl text-xs font-medium text-white border border-white/10 transition-all"
      :class="[
        store.activeAudio && store.comicTabs.length > 0 && store.comicReaderMinimized
          ? 'bottom-36'
          : store.activeAudio
            ? 'bottom-28'
            : store.comicTabs.length > 0 && store.comicReaderMinimized
              ? 'bottom-16'
              : store.batchMode
                ? 'bottom-20'
                : 'bottom-5',
        store.toast.type === 'error'
          ? 'bg-rose-600'
          : store.toast.type === 'success'
            ? 'bg-emerald-600'
            : 'bg-ds-surface !text-ds-primary !border-ds-subtle',
      ]"
    >
      {{ store.toast.message }}
    </div>
  </div>
</template>
