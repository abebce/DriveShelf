<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import {
  ArrowLeftRight,
  ChevronDown,
  ChevronRight,
  Columns2,
  FolderPlus,
  Library,
  Maximize2,
  Plus,
  Trash2,
  Ungroup,
  X,
} from 'lucide-vue-next'
import ComicReaderPane from './ComicReaderPane.vue'
import type { ComicProgress, ComicTab, ComicTabGroup, ComicTabGroupColor } from '../types'
import { reorderWithinList } from '../utils/format'
import {
  applySplitSnap,
  buildTabStripSegments,
  resolveSplitDropSide,
  TAB_GROUP_COLORS,
  tabGroupColorMeta,
  type SplitSide,
} from '../utils/tabs'

const props = defineProps<{
  tabs: ComicTab[]
  groups: ComicTabGroup[]
  activeTabId: string | null
  minimized: boolean
}>()

const emit = defineEmits<{
  switchTab: [tabId: string]
  closeTab: [tabId: string]
  closeOtherTabs: [tabId: string]
  minimize: []
  closeAll: []
  reorderTabs: [orderedIds: string[]]
  createGroup: [tabIds: string[], name?: string, color?: ComicTabGroupColor]
  assignGroup: [tabId: string, groupId: string | null]
  updateGroup: [groupId: string, patch: Partial<Pick<ComicTabGroup, 'name' | 'color' | 'collapsed'>>]
  toggleGroupCollapse: [groupId: string]
  ungroup: [groupId: string]
  closeGroup: [groupId: string]
  saveProgress: [itemId: string, progress: ComicProgress]
}>()

const segments = computed(() => buildTabStripSegments(props.tabs, props.groups))

// Chrome-style Split View (拆分视图) state
// Left side is always `activeTabId`, right side is `splitTabId` when split is active.
const splitTabId = ref<string | null>(null)
const splitRatio = ref<number>(50)
const focusedPane = ref<SplitSide>('left')
const draggingDivider = ref(false)
const tabStripEl = ref<HTMLElement | null>(null)
const readerAreaEl = ref<HTMLElement | null>(null)

const isSplitActive = computed(
  () =>
    splitTabId.value !== null &&
    splitTabId.value !== props.activeTabId &&
    props.tabs.some((t) => t.id === props.activeTabId) &&
    props.tabs.some((t) => t.id === splitTabId.value),
)

const tabIds = computed(() => props.tabs.map((t) => t.id))

watch(
  () => [props.tabs.map((t) => t.id).join(','), props.activeTabId],
  () => {
    if (splitTabId.value && !props.tabs.some((t) => t.id === splitTabId.value)) {
      splitTabId.value = null
      focusedPane.value = 'left'
    } else if (splitTabId.value && splitTabId.value === props.activeTabId) {
      const other = props.tabs.find((t) => t.id !== props.activeTabId)
      splitTabId.value = other ? other.id : null
      if (!splitTabId.value) focusedPane.value = 'left'
    }
  },
)

function snapTabToSide(tabId: string, side: SplitSide) {
  if (props.tabs.length < 2) return
  const next = applySplitSnap(
    props.activeTabId,
    isSplitActive.value ? splitTabId.value : null,
    tabId,
    side,
    tabIds.value,
  )
  splitTabId.value = next.rightTabId
  if (next.leftTabId !== props.activeTabId) {
    emit('switchTab', next.leftTabId)
  }
  focusedPane.value = side
  closeMenus()
}

function toggleSplitView() {
  if (isSplitActive.value) {
    closeSplitView()
    return
  }
  const other = props.tabs.find((t) => t.id !== props.activeTabId)
  if (other) {
    splitTabId.value = other.id
    focusedPane.value = 'right'
  }
}

function swapSplitPanes() {
  if (!isSplitActive.value || !props.activeTabId || !splitTabId.value) return
  const oldLeft = props.activeTabId
  const oldRight = splitTabId.value
  splitTabId.value = oldLeft
  emit('switchTab', oldRight)
  focusedPane.value = focusedPane.value === 'left' ? 'right' : 'left'
}

function expandOnlyTab(tabId: string) {
  splitTabId.value = null
  focusedPane.value = 'left'
  if (tabId !== props.activeTabId) {
    emit('switchTab', tabId)
  }
}

function closeSplitView() {
  if (focusedPane.value === 'right' && splitTabId.value) {
    const keepId = splitTabId.value
    splitTabId.value = null
    focusedPane.value = 'left'
    emit('switchTab', keepId)
    return
  }
  splitTabId.value = null
  focusedPane.value = 'left'
}

function paneSideOf(tabId: string): SplitSide | null {
  if (!isSplitActive.value) return null
  if (tabId === props.activeTabId) return 'left'
  if (tabId === splitTabId.value) return 'right'
  return null
}

function isTabVisibleInReader(tabId: string): boolean {
  if (tabId === props.activeTabId) return true
  return isSplitActive.value && tabId === splitTabId.value
}

function isPaneFocused(tabId: string): boolean {
  if (!isSplitActive.value) return tabId === props.activeTabId
  return focusedPane.value === 'left' ? tabId === props.activeTabId : tabId === splitTabId.value
}

function focusPaneByTabId(tabId: string) {
  const side = paneSideOf(tabId)
  if (side) focusedPane.value = side
}

function paneContainerStyle(tabId: string): Record<string, string | number> {
  if (!isSplitActive.value) {
    return { width: '100%', order: 0 }
  }
  if (tabId === props.activeTabId) {
    return { width: `calc(${splitRatio.value}% - 3px)`, order: 0 }
  }
  if (tabId === splitTabId.value) {
    return { flex: '1 1 0%', order: 2 }
  }
  return {}
}

function paneContainerClass(tabId: string): string {
  if (!isSplitActive.value) return ''
  return isPaneFocused(tabId) ? 'ring-1 ring-inset ring-sky-500/55' : ''
}

function startDividerDrag(e: PointerEvent) {
  if (e.button !== 0 || !readerAreaEl.value) return
  e.preventDefault()
  draggingDivider.value = true
  window.addEventListener('pointermove', onDividerMove)
  window.addEventListener('pointerup', stopDividerDrag)
  window.addEventListener('pointercancel', stopDividerDrag)
}

function onDividerMove(e: PointerEvent) {
  if (!readerAreaEl.value) return
  const rect = readerAreaEl.value.getBoundingClientRect()
  if (rect.width <= 0) return
  const pct = ((e.clientX - rect.left) / rect.width) * 100
  splitRatio.value = Math.max(25, Math.min(75, Math.round(pct * 10) / 10))
}

function stopDividerDrag() {
  draggingDivider.value = false
  window.removeEventListener('pointermove', onDividerMove)
  window.removeEventListener('pointerup', stopDividerDrag)
  window.removeEventListener('pointercancel', stopDividerDrag)
}

function resetDividerRatio() {
  splitRatio.value = 50
}

// Tab context menu state
const tabMenu = ref<{ tabId: string; x: number; y: number } | null>(null)
// Group popover editor state
const groupMenu = ref<{ groupId: string; x: number; y: number } | null>(null)
const groupNameDraft = ref('')

const tabMenuTarget = computed(() =>
  tabMenu.value ? props.tabs.find((t) => t.id === tabMenu.value!.tabId) ?? null : null,
)
const groupMenuTarget = computed(() =>
  groupMenu.value ? props.groups.find((g) => g.id === groupMenu.value!.groupId) ?? null : null,
)

function openTabMenu(tabId: string, e: MouseEvent) {
  e.preventDefault()
  groupMenu.value = null
  const x = Math.min(e.clientX, window.innerWidth - 224)
  const y = Math.min(e.clientY + 4, window.innerHeight - 320)
  tabMenu.value = { tabId, x: Math.max(8, x), y: Math.max(8, y) }
}

function openGroupMenu(group: ComicTabGroup, e: MouseEvent) {
  e.preventDefault()
  tabMenu.value = null
  groupNameDraft.value = group.name
  const x = Math.min(e.clientX, window.innerWidth - 230)
  const y = Math.min(e.clientY + 4, window.innerHeight - 240)
  groupMenu.value = { groupId: group.id, x: Math.max(8, x), y: Math.max(8, y) }
}

function closeMenus() {
  tabMenu.value = null
  groupMenu.value = null
}

function handleCreateNewGroupForTab(tabId: string) {
  emit('createGroup', [tabId])
  closeMenus()
}

function commitGroupName() {
  if (!groupMenuTarget.value) return
  emit('updateGroup', groupMenuTarget.value.id, { name: groupNameDraft.value })
}

// Pointer drag-to-reorder across tabs + Windows Snap left/right Chrome Split View
const dragTabId = ref<string | null>(null)
const dropTabId = ref<string | null>(null)
const dropPosition = ref<'before' | 'after'>('before')
const dropSplitSide = ref<SplitSide | null>(null)
const dragPointerX = ref(0)
const dragPointerY = ref(0)
let dragStartX = 0
let dragStartY = 0
let dragActivated = false
let dragJustFinished = false
let pendingTabId: string | null = null

const dragTabTitle = computed(
  () => props.tabs.find((t) => t.id === dragTabId.value)?.manifest.title ?? '',
)

function startTabDrag(tabId: string, e: PointerEvent) {
  if (e.button !== 0) return
  pendingTabId = tabId
  dragStartX = e.clientX
  dragStartY = e.clientY
  dragPointerX.value = e.clientX
  dragPointerY.value = e.clientY
  dragActivated = false
  window.addEventListener('pointermove', onTabPointerMove)
  window.addEventListener('pointerup', onTabPointerUp)
  window.addEventListener('pointercancel', onTabPointerUp)
}

function onTabPointerMove(e: PointerEvent) {
  if (!pendingTabId) return
  if (!dragActivated) {
    if (Math.abs(e.clientX - dragStartX) < 5 && Math.abs(e.clientY - dragStartY) < 5) return
    dragActivated = true
    dragTabId.value = pendingTabId
    closeMenus()
  }
  dragPointerX.value = e.clientX
  dragPointerY.value = e.clientY

  const stripBottom = tabStripEl.value?.getBoundingClientRect().bottom ?? 40
  const side = resolveSplitDropSide(
    e.clientX,
    e.clientY,
    stripBottom,
    window.innerWidth,
    props.tabs.length,
  )
  if (side) {
    dropSplitSide.value = side
    dropTabId.value = null
    return
  }
  dropSplitSide.value = null

  const el = document.elementFromPoint(e.clientX, e.clientY)?.closest('[data-comic-tab-id]') as HTMLElement | null
  if (el?.dataset.comicTabId) {
    const rect = el.getBoundingClientRect()
    dropTabId.value = el.dataset.comicTabId
    dropPosition.value = e.clientX < rect.left + rect.width / 2 ? 'before' : 'after'
  } else {
    dropTabId.value = null
  }
}

function onTabPointerUp() {
  window.removeEventListener('pointermove', onTabPointerMove)
  window.removeEventListener('pointerup', onTabPointerUp)
  window.removeEventListener('pointercancel', onTabPointerUp)

  if (dragActivated && dragTabId.value) {
    if (dropSplitSide.value) {
      snapTabToSide(dragTabId.value, dropSplitSide.value)
      dragJustFinished = true
      window.setTimeout(() => {
        dragJustFinished = false
      }, 120)
    } else if (dropTabId.value && dragTabId.value !== dropTabId.value) {
      const fromIdx = props.tabs.findIndex((t) => t.id === dragTabId.value)
      const rawToIdx = props.tabs.findIndex((t) => t.id === dropTabId.value)
      if (fromIdx >= 0 && rawToIdx >= 0) {
        const targetTab = props.tabs[rawToIdx]
        let toIdx = dropPosition.value === 'after' ? rawToIdx + 1 : rawToIdx
        if (fromIdx < toIdx) toIdx -= 1
        const reordered = reorderWithinList(props.tabs, fromIdx, toIdx)
        emit('reorderTabs', reordered.map((t) => t.id))
        if (targetTab && targetTab.groupId !== props.tabs[fromIdx].groupId) {
          emit('assignGroup', dragTabId.value, targetTab.groupId)
        }
      }
      dragJustFinished = true
      window.setTimeout(() => {
        dragJustFinished = false
      }, 120)
    }
  }

  pendingTabId = null
  dragTabId.value = null
  dropTabId.value = null
  dropSplitSide.value = null
  dragActivated = false
}

function handleTabClick(tabId: string) {
  if (dragJustFinished) return
  if (isSplitActive.value && tabId === splitTabId.value) {
    focusedPane.value = 'right'
    return
  }
  focusedPane.value = 'left'
  emit('switchTab', tabId)
}

onBeforeUnmount(() => {
  window.removeEventListener('pointermove', onTabPointerMove)
  window.removeEventListener('pointerup', onTabPointerUp)
  window.removeEventListener('pointercancel', onTabPointerUp)
  stopDividerDrag()
})
</script>

<template>
  <div
    v-show="!minimized"
    class="fixed inset-0 z-50 bg-[#0d0e11] text-[#edeff3] flex flex-col select-none"
  >
    <!-- Browser-Style Top Tab Strip -->
    <div
      ref="tabStripEl"
      class="h-10 px-2 bg-[#0a0b0e] border-b border-white/[0.08] flex items-center gap-1 shrink-0 relative z-30"
    >
      <div class="flex-1 min-w-0 flex items-center gap-1 overflow-x-auto no-scrollbar">
        <template v-for="seg in segments" :key="seg.kind === 'group' ? seg.group.id : seg.tab.id">
          <!-- Colored Collapsible Tab Group -->
          <div
            v-if="seg.kind === 'group'"
            class="flex items-center gap-1 shrink-0 rounded-t-lg px-1 pt-0.5 bg-white/[0.03] border border-b-0 border-white/[0.07]"
          >
            <button
              type="button"
              class="inline-flex items-center gap-1 px-2 py-1 rounded-md border text-[11px] font-medium transition max-w-[140px] shrink-0"
              :class="tabGroupColorMeta(seg.group.color).chipClass"
              :title="`${seg.group.name}（点击折叠/展开 · 右键改名或换色）`"
              @click="emit('toggleGroupCollapse', seg.group.id)"
              @contextmenu="openGroupMenu(seg.group, $event)"
            >
              <span class="w-1.5 h-1.5 rounded-full shrink-0" :class="tabGroupColorMeta(seg.group.color).dotClass" />
              <span class="truncate">{{ seg.group.name }}</span>
              <span class="text-[10px] opacity-70 font-mono">{{ seg.tabs.length }}</span>
              <ChevronRight v-if="seg.group.collapsed" class="w-3 h-3 shrink-0 opacity-75" />
              <ChevronDown v-else class="w-3 h-3 shrink-0 opacity-75" />
            </button>

            <template v-if="!seg.group.collapsed">
              <div
                v-for="tab in seg.tabs"
                :key="tab.id"
                :data-comic-tab-id="tab.id"
                class="group relative flex items-center gap-1.5 h-7 pl-2 pr-1.5 rounded-t-md border-t-2 max-w-[200px] min-w-[96px] cursor-pointer transition shrink-0"
                :class="[
                  tabGroupColorMeta(seg.group.color).ringClass,
                  isTabVisibleInReader(tab.id)
                    ? 'bg-[#14161a] text-white'
                    : 'bg-white/[0.04] text-[#a7b0be] hover:bg-white/[0.08] hover:text-white',
                  isSplitActive && paneSideOf(tab.id) ? 'ring-1 ring-sky-400/40' : '',
                  dragTabId === tab.id ? 'opacity-35 scale-[0.98]' : '',
                  dropTabId === tab.id && dragTabId && dragTabId !== tab.id ? 'bg-sky-500/15' : '',
                ]"
                :title="`${tab.manifest.title}（拖动排序 · 拖到左/右半屏拆分视图 · 右键更多操作）`"
                @pointerdown="startTabDrag(tab.id, $event)"
                @click="handleTabClick(tab.id)"
                @contextmenu="openTabMenu(tab.id, $event)"
              >
                <div
                  v-if="dropTabId === tab.id && dragTabId && dragTabId !== tab.id && dropPosition === 'before'"
                  class="absolute left-0 top-1 bottom-1 w-0.5 rounded-full bg-sky-400 pointer-events-none"
                />
                <div
                  v-if="dropTabId === tab.id && dragTabId && dragTabId !== tab.id && dropPosition === 'after'"
                  class="absolute right-0 top-1 bottom-1 w-0.5 rounded-full bg-sky-400 pointer-events-none"
                />
                <span
                  v-if="paneSideOf(tab.id)"
                  class="text-[9px] font-semibold px-1 py-px rounded shrink-0"
                  :class="
                    isPaneFocused(tab.id)
                      ? 'bg-sky-500/30 text-sky-200'
                      : 'bg-white/[0.1] text-[#98a2b3]'
                  "
                >
                  {{ paneSideOf(tab.id) === 'left' ? '左' : '右' }}
                </span>
                <span class="text-[11px] truncate flex-1">{{ tab.manifest.title }}</span>
                <button
                  type="button"
                  class="p-0.5 rounded hover:bg-white/[0.14] text-[#8d96a5] hover:text-white opacity-70 group-hover:opacity-100 shrink-0"
                  title="关闭标签"
                  @pointerdown.stop
                  @click.stop="emit('closeTab', tab.id)"
                >
                  <X class="w-3 h-3" />
                </button>
              </div>
            </template>
          </div>

          <!-- Standalone Tab -->
          <div
            v-else
            :data-comic-tab-id="seg.tab.id"
            class="group relative flex items-center gap-1.5 h-8 pl-2.5 pr-1.5 rounded-t-lg border border-b-0 max-w-[215px] min-w-[110px] cursor-pointer transition shrink-0"
            :class="[
              isTabVisibleInReader(seg.tab.id)
                ? isSplitActive && paneSideOf(seg.tab.id)
                  ? 'bg-[#14161a] border-sky-400/45 text-white'
                  : 'bg-[#14161a] border-white/[0.12] text-white'
                : 'bg-transparent border-transparent text-[#a7b0be] hover:bg-white/[0.06] hover:text-white',
              dragTabId === seg.tab.id ? 'opacity-35 scale-[0.98]' : '',
              dropTabId === seg.tab.id && dragTabId && dragTabId !== seg.tab.id ? 'bg-sky-500/15' : '',
            ]"
            :title="`${seg.tab.manifest.title}（拖动排序 · 拖到左/右半屏拆分视图 · 右键更多操作）`"
            @pointerdown="startTabDrag(seg.tab.id, $event)"
            @click="handleTabClick(seg.tab.id)"
            @contextmenu="openTabMenu(seg.tab.id, $event)"
          >
            <div
              v-if="dropTabId === seg.tab.id && dragTabId && dragTabId !== seg.tab.id && dropPosition === 'before'"
              class="absolute left-0 top-1 bottom-1 w-0.5 rounded-full bg-sky-400 pointer-events-none"
            />
            <div
              v-if="dropTabId === seg.tab.id && dragTabId && dragTabId !== seg.tab.id && dropPosition === 'after'"
              class="absolute right-0 top-1 bottom-1 w-0.5 rounded-full bg-sky-400 pointer-events-none"
            />
            <span
              v-if="paneSideOf(seg.tab.id)"
              class="text-[9px] font-semibold px-1 py-px rounded shrink-0"
              :class="
                isPaneFocused(seg.tab.id)
                  ? 'bg-sky-500/30 text-sky-200'
                  : 'bg-white/[0.1] text-[#98a2b3]'
              "
            >
              {{ paneSideOf(seg.tab.id) === 'left' ? '左' : '右' }}
            </span>
            <span class="text-[11px] font-medium truncate flex-1">{{ seg.tab.manifest.title }}</span>
            <button
              type="button"
              class="p-0.5 rounded hover:bg-white/[0.14] text-[#8d96a5] hover:text-white opacity-70 group-hover:opacity-100 shrink-0"
              title="关闭标签"
              @pointerdown.stop
              @click.stop="emit('closeTab', seg.tab.id)"
            >
              <X class="w-3 h-3" />
            </button>
          </div>
        </template>

        <!-- New Tab (+) Button: returns to bookshelf keeping open tabs alive -->
        <button
          type="button"
          class="ml-0.5 w-7 h-7 rounded-md inline-flex items-center justify-center text-[#989fab] hover:text-white hover:bg-white/[0.1] transition shrink-0"
          title="返回书架新开一本漫画标签（保留当前已打开标签）"
          @click="emit('minimize')"
        >
          <Plus class="w-4 h-4" />
        </button>
      </div>

      <!-- Right Actions: Split View / Back to Shelf / Close All -->
      <div class="flex items-center gap-1 shrink-0 pl-2 border-l border-white/[0.08]">
        <button
          v-if="tabs.length >= 2"
          type="button"
          class="inline-flex items-center gap-1 px-2.5 h-7 rounded-md text-[11px] font-medium transition"
          :class="isSplitActive ? 'bg-sky-500/25 text-sky-300' : 'text-[#c5ccd8] hover:text-white hover:bg-white/[0.09]'"
          :title="isSplitActive ? '退出拆分视图（保留全部标签）' : '开启拆分视图（也可直接将标签拖到左半屏或右半屏）'"
          @click="toggleSplitView"
        >
          <Columns2 class="w-3.5 h-3.5" />
          <span class="hidden sm:inline">{{ isSplitActive ? '退出拆分' : '拆分视图' }}</span>
        </button>
        <button
          type="button"
          class="inline-flex items-center gap-1 px-2.5 h-7 rounded-md text-[11px] font-medium text-[#c5ccd8] hover:text-white hover:bg-white/[0.09] transition"
          title="收起到书架底部（Esc），不关闭已打开的漫画"
          @click="emit('minimize')"
        >
          <Library class="w-3.5 h-3.5" />
          <span class="hidden sm:inline">返回书架</span>
        </button>
        <button
          type="button"
          class="p-1.5 rounded-md hover:bg-rose-500/20 text-[#989fab] hover:text-rose-300 transition"
          title="关闭全部标签并退出阅读器"
          @click="emit('closeAll')"
        >
          <X class="w-4 h-4" />
        </button>
      </div>
    </div>

    <!-- Single-Instance Keep-Alive Reader Panes (Ordered via CSS `order` so split/swap NEVER reloads!) -->
    <div ref="readerAreaEl" class="relative flex-1 min-h-0 flex overflow-hidden">
      <div
        v-for="tab in tabs"
        :key="tab.id"
        v-show="isTabVisibleInReader(tab.id)"
        :data-split-pane="paneSideOf(tab.id) ?? 'single'"
        :style="paneContainerStyle(tab.id)"
        class="relative min-w-0 h-full flex flex-col"
        :class="paneContainerClass(tab.id)"
        @pointerdown="focusPaneByTabId(tab.id)"
      >
        <!-- Sleek Chrome-style Split View Pane Header -->
        <div
          v-if="isSplitActive"
          class="h-7 px-2.5 bg-[#101216] border-b border-white/[0.08] flex items-center justify-between gap-2 shrink-0"
        >
          <div class="flex items-center gap-1.5 min-w-0">
            <span
              class="w-1.5 h-1.5 rounded-full shrink-0 transition"
              :class="isPaneFocused(tab.id) ? 'bg-sky-400' : 'bg-white/25'"
            />
            <span class="text-[10px] font-medium text-[#8e98aa] shrink-0">
              {{ paneSideOf(tab.id) === 'left' ? '左侧' : '右侧' }}
            </span>
            <span class="text-[11px] font-medium text-[#d8dde7] truncate">
              {{ tab.manifest.title }}
            </span>
          </div>

          <div class="flex items-center gap-0.5 shrink-0">
            <button
              type="button"
              class="p-1 rounded hover:bg-white/[0.1] text-[#8d96a5] hover:text-white transition"
              title="交换左右画面"
              @click.stop="swapSplitPanes"
            >
              <ArrowLeftRight class="w-3 h-3" />
            </button>
            <button
              type="button"
              class="p-1 rounded hover:bg-white/[0.1] text-[#8d96a5] hover:text-white transition"
              title="仅展开此漫画"
              @click.stop="expandOnlyTab(tab.id)"
            >
              <Maximize2 class="w-3 h-3" />
            </button>
            <button
              type="button"
              class="p-1 rounded hover:bg-white/[0.1] text-[#8d96a5] hover:text-white transition"
              title="退出拆分视图（保留全部标签）"
              @click.stop="closeSplitView"
            >
              <X class="w-3 h-3" />
            </button>
          </div>
        </div>

        <ComicReaderPane
          :manifest="tab.manifest"
          :initial-progress="tab.progress"
          :jump-seq="tab.jumpSeq"
          :active="!minimized && isPaneFocused(tab.id)"
          @save-progress="(p) => emit('saveProgress', tab.id, p)"
          @minimize="isSplitActive ? closeSplitView() : emit('minimize')"
        />
      </div>

      <!-- Draggable Split Divider (Double-click to reset to 50/50) -->
      <div
        v-if="isSplitActive"
        style="order: 1"
        class="w-1.5 shrink-0 bg-white/[0.08] hover:bg-sky-500/75 active:bg-sky-400 cursor-col-resize transition-colors flex items-center justify-center relative z-20"
        :class="draggingDivider ? 'bg-sky-400' : ''"
        title="拖动调整左右比例 · 双击重置为 50/50"
        @pointerdown="startDividerDrag"
        @dblclick="resetDividerRatio"
      >
        <span class="w-0.5 h-8 rounded-full bg-white/35" />
      </div>

      <!-- Windows Snap / Chrome Split View Left & Right Edge Drop Preview Overlays -->
      <template v-if="dragTabId && tabs.length >= 2">
        <div
          class="absolute left-2.5 top-2.5 bottom-2.5 rounded-2xl border-2 border-dashed flex flex-col items-center justify-center gap-2 pointer-events-none z-40 transition-all duration-150"
          :style="{ width: 'calc(50% - 14px)' }"
          :class="
            dropSplitSide === 'left'
              ? 'border-sky-400 bg-sky-500/22 text-sky-50 shadow-[0_0_40px_rgba(56,189,248,0.22)] scale-[1.005]'
              : 'border-white/18 bg-black/22 text-white/50'
          "
        >
          <Columns2 class="w-8 h-8" />
          <span class="text-sm font-semibold">
            {{ dropSplitSide === 'left' ? '松开以拆分到左侧' : '拖到左侧占半屏' }}
          </span>
        </div>

        <div
          class="absolute right-2.5 top-2.5 bottom-2.5 rounded-2xl border-2 border-dashed flex flex-col items-center justify-center gap-2 pointer-events-none z-40 transition-all duration-150"
          :style="{ width: 'calc(50% - 14px)' }"
          :class="
            dropSplitSide === 'right'
              ? 'border-sky-400 bg-sky-500/22 text-sky-50 shadow-[0_0_40px_rgba(56,189,248,0.22)] scale-[1.005]'
              : 'border-white/18 bg-black/22 text-white/50'
          "
        >
          <Columns2 class="w-8 h-8" />
          <span class="text-sm font-semibold">
            {{ dropSplitSide === 'right' ? '松开以拆分到右侧' : '拖到右侧占半屏' }}
          </span>
        </div>
      </template>
    </div>

    <!-- Floating Ghost Tab While Dragging -->
    <div
      v-if="dragTabId && dragTabTitle"
      class="fixed z-[100] pointer-events-none px-3 py-1.5 rounded-lg bg-[#1a1d23]/95 border border-sky-400/70 shadow-2xl text-[11px] font-medium text-white max-w-[210px] truncate"
      :style="{ left: `${dragPointerX + 12}px`, top: `${dragPointerY - 14}px` }"
    >
      {{ dragTabTitle }}
    </div>

    <!-- Backdrop for Context Menus -->
    <div v-if="tabMenu || groupMenu" class="fixed inset-0 z-40" @click="closeMenus" />

    <!-- Tab Right-Click Menu -->
    <div
      v-if="tabMenu && tabMenuTarget"
      class="fixed z-50 w-56 rounded-xl border border-white/[0.14] bg-[#1a1d23] shadow-2xl p-1.5 text-xs space-y-0.5"
      :style="{ left: `${tabMenu.x}px`, top: `${tabMenu.y}px` }"
    >
      <template v-if="tabs.length >= 2">
        <button
          type="button"
          class="w-full px-2.5 py-2 rounded-lg text-left flex items-center gap-2 text-[#dce2ee] hover:bg-white/[0.08] transition"
          @click="snapTabToSide(tabMenuTarget.id, 'left')"
        >
          <Columns2 class="w-3.5 h-3.5 text-sky-400" />
          在左侧拆分视图打开
        </button>
        <button
          type="button"
          class="w-full px-2.5 py-2 rounded-lg text-left flex items-center gap-2 text-[#dce2ee] hover:bg-white/[0.08] transition"
          @click="snapTabToSide(tabMenuTarget.id, 'right')"
        >
          <Columns2 class="w-3.5 h-3.5 text-sky-400" />
          在右侧拆分视图打开
        </button>
        <button
          v-if="isSplitActive"
          type="button"
          class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 text-[#d0d5df] hover:bg-white/[0.08] transition"
          @click="swapSplitPanes(); closeMenus()"
        >
          <ArrowLeftRight class="w-3.5 h-3.5 text-[#989fab]" />
          交换左右画面
        </button>
        <button
          v-if="isSplitActive"
          type="button"
          class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 text-[#d0d5df] hover:bg-white/[0.08] transition"
          @click="closeSplitView(); closeMenus()"
        >
          <Maximize2 class="w-3.5 h-3.5 text-[#989fab]" />
          退出拆分视图
        </button>
        <div class="my-1 border-t border-white/[0.08]" />
      </template>

      <button
        type="button"
        class="w-full px-2.5 py-2 rounded-lg text-left flex items-center gap-2 text-[#dce2ee] hover:bg-white/[0.08] transition"
        @click="handleCreateNewGroupForTab(tabMenuTarget.id)"
      >
        <FolderPlus class="w-3.5 h-3.5 text-sky-400" />
        加入新组合
      </button>

      <template v-if="groups.length > 0">
        <div class="px-2.5 pt-1.5 pb-0.5 text-[10px] text-[#7f8899]">移到已有组合</div>
        <button
          v-for="g in groups"
          :key="g.id"
          type="button"
          class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 text-[#d0d5df] hover:bg-white/[0.08] transition"
          @click="emit('assignGroup', tabMenuTarget.id, g.id); closeMenus()"
        >
          <span class="w-2 h-2 rounded-full shrink-0" :class="tabGroupColorMeta(g.color).dotClass" />
          <span class="truncate flex-1">{{ g.name }}</span>
          <span v-if="tabMenuTarget.groupId === g.id" class="text-[10px] text-sky-400">当前</span>
        </button>
      </template>

      <button
        v-if="tabMenuTarget.groupId"
        type="button"
        class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 text-[#d0d5df] hover:bg-white/[0.08] transition"
        @click="emit('assignGroup', tabMenuTarget.id, null); closeMenus()"
      >
        <Ungroup class="w-3.5 h-3.5 text-[#989fab]" />
        移出组合
      </button>

      <div class="my-1 border-t border-white/[0.08]" />

      <button
        type="button"
        class="w-full px-2.5 py-1.5 rounded-lg text-left text-[#d0d5df] hover:bg-white/[0.08] disabled:opacity-35 transition"
        :disabled="tabs.length <= 1"
        @click="emit('closeOtherTabs', tabMenuTarget.id); closeMenus()"
      >
        关闭其他标签
      </button>
      <button
        type="button"
        class="w-full px-2.5 py-1.5 rounded-lg text-left text-rose-300 hover:bg-rose-500/15 transition"
        @click="emit('closeTab', tabMenuTarget.id); closeMenus()"
      >
        关闭此标签
      </button>
    </div>

    <!-- Group Right-Click Menu -->
    <div
      v-if="groupMenu && groupMenuTarget"
      class="fixed z-50 w-56 rounded-xl border border-white/[0.14] bg-[#1a1d23] shadow-2xl p-2.5 text-xs space-y-2.5"
      :style="{ left: `${groupMenu.x}px`, top: `${groupMenu.y}px` }"
    >
      <div class="space-y-1">
        <div class="text-[10px] text-[#7f8899]">组合名称</div>
        <input
          v-model="groupNameDraft"
          class="w-full px-2.5 py-1.5 rounded-lg border border-white/[0.14] bg-[#111318] text-xs text-white focus:outline-none focus:border-sky-400"
          @input="commitGroupName"
          @keydown.enter.prevent="commitGroupName(); closeMenus()"
        />
      </div>

      <div class="space-y-1">
        <div class="text-[10px] text-[#7f8899]">组合颜色</div>
        <div class="flex items-center gap-2">
          <button
            v-for="c in TAB_GROUP_COLORS"
            :key="c.key"
            type="button"
            class="w-5 h-5 rounded-full transition ring-offset-2 ring-offset-[#1a1d23]"
            :class="[c.dotClass, groupMenuTarget.color === c.key ? 'ring-2 ring-white scale-110' : 'opacity-75 hover:opacity-100']"
            :title="c.label"
            @click="emit('updateGroup', groupMenuTarget.id, { color: c.key })"
          />
        </div>
      </div>

      <div class="pt-1 border-t border-white/[0.08] space-y-0.5">
        <button
          type="button"
          class="w-full px-2 py-1.5 rounded-lg text-left flex items-center gap-2 text-[#d0d5df] hover:bg-white/[0.08] transition"
          @click="emit('ungroup', groupMenuTarget.id); closeMenus()"
        >
          <Ungroup class="w-3.5 h-3.5" />
          解散组合（保留标签）
        </button>
        <button
          type="button"
          class="w-full px-2 py-1.5 rounded-lg text-left flex items-center gap-2 text-rose-300 hover:bg-rose-500/15 transition"
          @click="emit('closeGroup', groupMenuTarget.id); closeMenus()"
        >
          <Trash2 class="w-3.5 h-3.5" />
          关闭整组标签
        </button>
      </div>
    </div>
  </div>
</template>
