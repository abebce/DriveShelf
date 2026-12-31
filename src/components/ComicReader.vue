<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import {
  ChevronDown,
  ChevronRight,
  Columns2,
  ExternalLink,
  FolderPlus,
  Library,
  Plus,
  Trash2,
  Ungroup,
  X,
} from 'lucide-vue-next'
import ComicReaderPane from './ComicReaderPane.vue'
import type { ComicProgress, ComicTab, ComicTabGroup, ComicTabGroupColor } from '../types'
import { reorderWithinList } from '../utils/format'
import { buildTabStripSegments, TAB_GROUP_COLORS, tabGroupColorMeta } from '../utils/tabs'

const props = defineProps<{
  tabs: ComicTab[]
  groups: ComicTabGroup[]
  activeTabId: string | null
  minimized: boolean
  isPopout?: boolean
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
  popoutTab: [tabId: string]
  saveProgress: [itemId: string, progress: ComicProgress]
}>()

const segments = computed(() => buildTabStripSegments(props.tabs, props.groups))

// Split view state (browser-like side-by-side reading)
const splitTabId = ref<string | null>(null)
const splitRatio = ref<number>(50)
const focusedPane = ref<'left' | 'right'>('left')
const draggingDivider = ref(false)
const readerAreaEl = ref<HTMLElement | null>(null)

const isSplitActive = computed(
  () =>
    splitTabId.value !== null &&
    splitTabId.value !== props.activeTabId &&
    props.tabs.some((t) => t.id === splitTabId.value),
)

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

function openInSplit(tabId: string) {
  if (props.tabs.length < 2) return
  if (tabId === props.activeTabId) {
    const other = props.tabs.find((t) => t.id !== tabId)
    if (!other) return
    splitTabId.value = other.id
  } else {
    splitTabId.value = tabId
  }
  focusedPane.value = 'right'
  closeMenus()
}

function toggleSplitView() {
  if (isSplitActive.value) {
    splitTabId.value = null
    focusedPane.value = 'left'
    return
  }
  const other = props.tabs.find((t) => t.id !== props.activeTabId)
  if (other) {
    splitTabId.value = other.id
    focusedPane.value = 'right'
  }
}

function closeSplitView() {
  splitTabId.value = null
  focusedPane.value = 'left'
}

const rightSplitTab = computed(() =>
  isSplitActive.value ? props.tabs.find((t) => t.id === splitTabId.value) ?? null : null,
)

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
  const x = Math.min(e.clientX, window.innerWidth - 210)
  const y = Math.min(e.clientY + 4, window.innerHeight - 260)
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

// Pointer drag-to-reorder across tabs + drag-to-split on right viewport
const dragTabId = ref<string | null>(null)
const dropTabId = ref<string | null>(null)
const dropPosition = ref<'before' | 'after'>('before')
const dropOverSplitZone = ref(false)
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

  // Check right split drop zone when dragging down into reading area
  if (props.tabs.length >= 2 && e.clientY > 48 && e.clientX > window.innerWidth * 0.5) {
    dropOverSplitZone.value = true
    dropTabId.value = null
    return
  }
  dropOverSplitZone.value = false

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
    if (dropOverSplitZone.value) {
      openInSplit(dragTabId.value)
      dragJustFinished = true
      window.setTimeout(() => {
        dragJustFinished = false
      }, 100)
    } else if (dropTabId.value && dragTabId.value !== dropTabId.value) {
      const fromIdx = props.tabs.findIndex((t) => t.id === dragTabId.value)
      const rawToIdx = props.tabs.findIndex((t) => t.id === dropTabId.value)
      if (fromIdx >= 0 && rawToIdx >= 0) {
        const targetTab = props.tabs[rawToIdx]
        let toIdx = dropPosition.value === 'after' ? rawToIdx + 1 : rawToIdx
        if (fromIdx < toIdx) toIdx -= 1
        const reordered = reorderWithinList(props.tabs, fromIdx, toIdx)
        emit('reorderTabs', reordered.map((t) => t.id))
        // 拖到某个分组的标签上时，自动加入该组合
        if (targetTab && targetTab.groupId !== props.tabs[fromIdx].groupId) {
          emit('assignGroup', dragTabId.value, targetTab.groupId)
        }
      }
      dragJustFinished = true
      window.setTimeout(() => {
        dragJustFinished = false
      }, 100)
    }
  }

  pendingTabId = null
  dragTabId.value = null
  dropTabId.value = null
  dropOverSplitZone.value = false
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
    <div class="h-10 px-2 bg-[#0a0b0e] border-b border-white/[0.08] flex items-center gap-1 shrink-0 relative z-30">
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
                class="group relative flex items-center gap-1.5 h-7 pl-2.5 pr-1.5 rounded-t-md border-t-2 max-w-[190px] min-w-[96px] cursor-pointer transition shrink-0"
                :class="[
                  tabGroupColorMeta(seg.group.color).ringClass,
                  tab.id === activeTabId
                    ? 'bg-[#14161a] text-white'
                    : 'bg-white/[0.04] text-[#a7b0be] hover:bg-white/[0.08] hover:text-white',
                  dragTabId === tab.id ? 'opacity-35 scale-[0.98]' : '',
                  dropTabId === tab.id && dragTabId && dragTabId !== tab.id ? 'bg-sky-500/15' : '',
                ]"
                :title="`${tab.manifest.title}（右键分组/分屏/弹出 · 拖动排序或拖至右侧分屏）`"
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
            class="group relative flex items-center gap-1.5 h-8 pl-3 pr-1.5 rounded-t-lg border border-b-0 max-w-[210px] min-w-[110px] cursor-pointer transition shrink-0"
            :class="[
              seg.tab.id === activeTabId
                ? 'bg-[#14161a] border-white/[0.12] text-white'
                : 'bg-transparent border-transparent text-[#a7b0be] hover:bg-white/[0.06] hover:text-white',
              dragTabId === seg.tab.id ? 'opacity-35 scale-[0.98]' : '',
              dropTabId === seg.tab.id && dragTabId && dragTabId !== seg.tab.id ? 'bg-sky-500/15' : '',
            ]"
            :title="`${seg.tab.manifest.title}（右键分组/分屏/弹出 · 拖动排序或拖至右侧分屏）`"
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
          v-if="!isPopout"
          type="button"
          class="ml-0.5 w-7 h-7 rounded-md inline-flex items-center justify-center text-[#989fab] hover:text-white hover:bg-white/[0.1] transition shrink-0"
          title="返回书架新开一本漫画标签（保留当前已打开标签）"
          @click="emit('minimize')"
        >
          <Plus class="w-4 h-4" />
        </button>
      </div>

      <!-- Right Actions: Split View / Popout Window / Back to Shelf / Close All -->
      <div class="flex items-center gap-1 shrink-0 pl-2 border-l border-white/[0.08]">
        <button
          v-if="tabs.length >= 2"
          type="button"
          class="inline-flex items-center gap-1 px-2 h-7 rounded-md text-[11px] font-medium transition"
          :class="isSplitActive ? 'bg-sky-500/25 text-sky-300' : 'text-[#c5ccd8] hover:text-white hover:bg-white/[0.09]'"
          :title="isSplitActive ? '关闭左右分屏' : '左右分屏对比阅读（也可以直接把标签拖到右侧）'"
          @click="toggleSplitView"
        >
          <Columns2 class="w-3.5 h-3.5" />
          <span class="hidden sm:inline">分屏</span>
        </button>
        <button
          v-if="!isPopout && activeTabId"
          type="button"
          class="inline-flex items-center gap-1 px-2 h-7 rounded-md text-[11px] font-medium text-[#c5ccd8] hover:text-white hover:bg-white/[0.09] transition"
          title="将当前漫画弹出到独立窗口"
          @click="emit('popoutTab', activeTabId)"
        >
          <ExternalLink class="w-3.5 h-3.5" />
          <span class="hidden md:inline">弹出</span>
        </button>
        <button
          v-if="!isPopout"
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

    <!-- Keep-alive Reader Panes (Single or Side-by-Side Split View!) -->
    <div ref="readerAreaEl" class="relative flex-1 min-h-0 flex overflow-hidden">
      <!-- Left (Primary) Pane -->
      <div
        class="relative min-w-0 h-full flex flex-col"
        :class="isSplitActive && focusedPane === 'left' ? 'ring-1 ring-inset ring-sky-500/60' : ''"
        :style="isSplitActive ? { width: `${splitRatio}%` } : { width: '100%' }"
        @pointerdown="isSplitActive && (focusedPane = 'left')"
      >
        <ComicReaderPane
          v-for="tab in tabs"
          :key="`left-${tab.id}`"
          v-show="tab.id === activeTabId"
          :manifest="tab.manifest"
          :initial-progress="tab.progress"
          :jump-seq="tab.jumpSeq"
          :active="!minimized && tab.id === activeTabId && (!isSplitActive || focusedPane === 'left')"
          @save-progress="(p) => emit('saveProgress', tab.id, p)"
          @minimize="emit('minimize')"
        />
      </div>

      <!-- Draggable Split Divider -->
      <div
        v-if="isSplitActive"
        class="w-1.5 shrink-0 bg-white/[0.08] hover:bg-sky-500/70 active:bg-sky-400 cursor-col-resize transition-colors flex items-center justify-center relative z-20"
        title="拖动调整左右分屏宽度"
        @pointerdown="startDividerDrag"
      >
        <span class="w-0.5 h-8 rounded-full bg-white/30" />
      </div>

      <!-- Right (Split) Pane -->
      <div
        v-if="isSplitActive && rightSplitTab"
        class="relative min-w-0 flex-1 h-full flex flex-col"
        :class="focusedPane === 'right' ? 'ring-1 ring-inset ring-sky-500/60' : ''"
        @pointerdown="focusedPane = 'right'"
      >
        <div class="h-7 px-2.5 bg-[#111318] border-b border-white/[0.08] flex items-center justify-between gap-2 shrink-0">
          <span class="text-[11px] font-medium text-[#d0d5df] truncate">分屏：{{ rightSplitTab.manifest.title }}</span>
          <button
            type="button"
            class="p-0.5 rounded hover:bg-white/[0.12] text-[#8d96a5] hover:text-white transition"
            title="关闭右侧分屏（保留标签）"
            @click.stop="closeSplitView"
          >
            <X class="w-3.5 h-3.5" />
          </button>
        </div>
        <ComicReaderPane
          :key="`right-${rightSplitTab.id}`"
          :manifest="rightSplitTab.manifest"
          :initial-progress="rightSplitTab.progress"
          :jump-seq="rightSplitTab.jumpSeq"
          :active="!minimized && focusedPane === 'right'"
          @save-progress="(p) => emit('saveProgress', rightSplitTab!.id, p)"
          @minimize="closeSplitView"
        />
      </div>

      <!-- Drag-to-Split Overlay Drop Zone -->
      <div
        v-if="dragTabId && tabs.length >= 2"
        class="absolute right-3 top-3 bottom-3 w-[44%] rounded-2xl border-2 border-dashed flex flex-col items-center justify-center gap-2 pointer-events-none z-40 transition-all"
        :class="
          dropOverSplitZone
            ? 'border-sky-400 bg-sky-500/20 text-sky-100 scale-[1.01]'
            : 'border-white/20 bg-black/30 text-white/60'
        "
      >
        <Columns2 class="w-8 h-8" />
        <span class="text-sm font-semibold">
          {{ dropOverSplitZone ? '松开以在右侧分屏阅读' : '拖到这里左右分屏' }}
        </span>
      </div>
    </div>

    <!-- Floating Ghost Tab While Dragging -->
    <div
      v-if="dragTabId && dragTabTitle"
      class="fixed z-[100] pointer-events-none px-3 py-1.5 rounded-lg bg-[#1a1d23]/95 border border-sky-400/70 shadow-2xl text-[11px] font-medium text-white max-w-[200px] truncate"
      :style="{ left: `${dragPointerX + 12}px`, top: `${dragPointerY - 14}px` }"
    >
      {{ dragTabTitle }}
    </div>

    <!-- Backdrop for Context Menus -->
    <div v-if="tabMenu || groupMenu" class="fixed inset-0 z-40" @click="closeMenus" />

    <!-- Tab Right-Click Menu -->
    <div
      v-if="tabMenu && tabMenuTarget"
      class="fixed z-50 w-52 rounded-xl border border-white/[0.14] bg-[#1a1d23] shadow-2xl p-1.5 text-xs space-y-0.5"
      :style="{ left: `${tabMenu.x}px`, top: `${tabMenu.y}px` }"
    >
      <button
        v-if="tabs.length >= 2"
        type="button"
        class="w-full px-2.5 py-2 rounded-lg text-left flex items-center gap-2 text-[#dce2ee] hover:bg-white/[0.08] transition"
        @click="openInSplit(tabMenuTarget.id)"
      >
        <Columns2 class="w-3.5 h-3.5 text-sky-400" />
        在右侧分屏打开
      </button>
      <button
        v-if="!isPopout"
        type="button"
        class="w-full px-2.5 py-2 rounded-lg text-left flex items-center gap-2 text-[#dce2ee] hover:bg-white/[0.08] transition"
        @click="emit('popoutTab', tabMenuTarget.id); closeMenus()"
      >
        <ExternalLink class="w-3.5 h-3.5 text-emerald-400" />
        弹出到独立窗口
      </button>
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
