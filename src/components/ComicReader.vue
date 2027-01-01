<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  ArrowDownToLine,
  ChevronDown,
  ChevronRight,
  Columns2,
  Columns3,
  FolderPlus,
  Library,
  Maximize2,
  Minimize2,
  PictureInPicture2,
  Pin,
  PinOff,
  Plus,
  Square,
  Trash2,
  Ungroup,
  X,
} from 'lucide-vue-next'
import ComicReaderPane from './ComicReaderPane.vue'
import type { ComicProgress, ComicTab, ComicTabGroup, ComicTabGroupColor } from '../types'
import { reorderWithinList } from '../utils/format'
import {
  buildTabStripSegments,
  equalPaneRatios,
  insertPaneTab,
  TAB_GROUP_COLORS,
  tabGroupColorMeta,
  type MultiPaneDropZone,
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

const MAX_PANES = 4
const AUTOHIDE_STORAGE_KEY = 'driveshelf_comic_autohide'

interface FloatingWinState {
  x: number
  y: number
  w: number
  h: number
  z: number
  expanded?: boolean
}

const segments = computed(() => buildTabStripSegments(props.tabs, props.groups))

// Docked multi-pane state (1 / 2 / 3 / 4 different comics side-by-side)
const paneTabIds = ref<string[]>([])
const paneRatios = ref<number[]>([])
const focusedTabId = ref<string | null>(props.activeTabId)

// In-app Chrome-style tear-off floating windows
const floatingMap = ref<Record<string, FloatingWinState>>({})
const floatBarEls = ref<Record<string, HTMLElement | null>>({})
const floatBarsVisible = ref<Record<string, boolean>>({})
const floatHideTimers: Record<string, ReturnType<typeof setTimeout> | undefined> = {}
let zCounter = 1

const draggingFloatId = ref<string | null>(null)
const dockHoverTop = ref(false)
const edgeSnapPreview = ref<'left' | 'right' | null>(null)

const tabStripEl = ref<HTMLElement | null>(null)
const dockedRowEl = ref<HTMLElement | null>(null)
const inlineControlsEl = ref<HTMLElement | null>(null)

const dockedTabs = computed(() => props.tabs.filter((t) => !floatingMap.value[t.id]))
const isSplitActive = computed(() => paneTabIds.value.length >= 2)
const hasFloating = computed(() => Object.keys(floatingMap.value).length > 0)

function isFloating(tabId: string): boolean {
  return Boolean(floatingMap.value[tabId])
}

function paneIndexOf(tabId: string): number {
  if (isFloating(tabId)) return -1
  return paneTabIds.value.indexOf(tabId)
}

function isTabVisible(tabId: string): boolean {
  if (isFloating(tabId)) return true
  if (props.minimized) return false
  return paneTabIds.value.includes(tabId)
}

function setFloatBarEl(tabId: string, el: unknown) {
  floatBarEls.value[tabId] = (el as HTMLElement | null) ?? null
}

function syncPaneStateWithTabs() {
  const validIds = new Set(props.tabs.map((t) => t.id))

  const nextFloat: Record<string, FloatingWinState> = {}
  for (const [id, st] of Object.entries(floatingMap.value)) {
    if (validIds.has(id)) nextFloat[id] = st
  }
  floatingMap.value = nextFloat

  const nextPanes = paneTabIds.value.filter((id) => validIds.has(id) && !nextFloat[id])
  if (nextPanes.length === 0) {
    const fallback =
      props.activeTabId && validIds.has(props.activeTabId) && !nextFloat[props.activeTabId]
        ? props.activeTabId
        : props.tabs.find((t) => !nextFloat[t.id])?.id ?? null
    paneTabIds.value = fallback ? [fallback] : []
    paneRatios.value = equalPaneRatios(paneTabIds.value.length)
  } else if (nextPanes.length !== paneTabIds.value.length) {
    paneTabIds.value = nextPanes
    paneRatios.value = equalPaneRatios(nextPanes.length)
  }

  if (!focusedTabId.value || !validIds.has(focusedTabId.value)) {
    focusedTabId.value = props.activeTabId ?? paneTabIds.value[0] ?? Object.keys(nextFloat)[0] ?? null
  }
}

watch(
  () => [props.tabs.map((t) => t.id).join(','), props.activeTabId],
  ([, newActive], old) => {
    syncPaneStateWithTabs()
    const prevActive = old?.[1]
    if (newActive && newActive !== prevActive && !isFloating(newActive)) {
      if (paneTabIds.value.length <= 1) {
        paneTabIds.value = [newActive]
        paneRatios.value = [100]
      } else if (!paneTabIds.value.includes(newActive)) {
        const replaceIdx = paneTabIds.value.indexOf(focusedTabId.value ?? '')
        const next = [...paneTabIds.value]
        next[replaceIdx >= 0 ? replaceIdx : 0] = newActive
        paneTabIds.value = next
      }
      focusedTabId.value = newActive
    }
  },
  { immediate: true },
)

// --- Auto-hide bars (default ON, 100% SOLID opaque matte #111318!) ---
function loadAutoHidePref(): boolean {
  try {
    const raw = localStorage.getItem(AUTOHIDE_STORAGE_KEY)
    if (raw === '0' || raw === 'false') return false
  } catch {
    // ignore
  }
  return true
}

const autoHideBars = ref<boolean>(loadAutoHidePref())
const barsHovered = ref(false)
const childMenuOpen = ref(false)
const brieflyRevealed = ref(false)
let hideTimer: ReturnType<typeof setTimeout> | null = null
let briefTimer: ReturnType<typeof setTimeout> | null = null

function clearHideTimer() {
  if (hideTimer) {
    clearTimeout(hideTimer)
    hideTimer = null
  }
}

function pulseBarsReveal(ms = 1200) {
  if (!autoHideBars.value || props.minimized) return
  brieflyRevealed.value = true
  if (briefTimer) clearTimeout(briefTimer)
  briefTimer = setTimeout(() => {
    brieflyRevealed.value = false
    briefTimer = null
  }, ms)
}

function toggleAutoHideBars() {
  autoHideBars.value = !autoHideBars.value
  try {
    localStorage.setItem(AUTOHIDE_STORAGE_KEY, autoHideBars.value ? '1' : '0')
  } catch {
    // ignore
  }
  clearHideTimer()
  if (autoHideBars.value) barsHovered.value = false
}

const barsVisible = computed(() => {
  if (!autoHideBars.value) return true
  return Boolean(
    barsHovered.value ||
      brieflyRevealed.value ||
      childMenuOpen.value ||
      tabMenu.value ||
      groupMenu.value ||
      dragTabId.value ||
      dockHoverTop.value,
  )
})

function onWindowPointerMove(e: PointerEvent) {
  if (!autoHideBars.value || props.minimized) return
  const target = e.target as HTMLElement | null
  const inBar = Boolean(target?.closest('[data-reader-bar]'))
  const nearTop = e.clientY <= 40
  const nearBottom = e.clientY >= window.innerHeight - 36
  if (inBar || nearTop || nearBottom) {
    clearHideTimer()
    barsHovered.value = true
  } else if (barsHovered.value && !hideTimer) {
    hideTimer = setTimeout(() => {
      barsHovered.value = false
      hideTimer = null
    }, 260)
  }
}

function onReaderKeydown(e: KeyboardEvent) {
  if (props.minimized) return
  const target = e.target as HTMLElement | null
  if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA')) return
  if (e.key === 'h' || e.key === 'H') {
    e.preventDefault()
    toggleAutoHideBars()
  }
}

watch(
  () => props.minimized,
  (isMin) => {
    if (!isMin) pulseBarsReveal(1200)
  },
)

// --- Quick 1 / 2 / 3-Column Multi-Comic Switcher ---
function setPaneCount(count: 1 | 2 | 3) {
  const candidates = dockedTabs.value.map((t) => t.id)
  if (candidates.length === 0) return

  const startIds = paneTabIds.value.filter((id) => candidates.includes(id))
  const next: string[] = [...startIds]
  for (const id of candidates) {
    if (next.length >= count) break
    if (!next.includes(id)) next.push(id)
  }
  const finalIds = next.slice(0, Math.min(count, candidates.length))
  paneTabIds.value = finalIds
  paneRatios.value = equalPaneRatios(finalIds.length)
  if (finalIds.length > 0 && !finalIds.includes(focusedTabId.value ?? '')) {
    focusedTabId.value = finalIds[0]
    emit('switchTab', finalIds[0])
  }
}

function expandOnlyTab(tabId: string) {
  if (isFloating(tabId)) dockTabBack(tabId)
  paneTabIds.value = [tabId]
  paneRatios.value = [100]
  focusedTabId.value = tabId
  emit('switchTab', tabId)
}

function placeTabInZone(tabId: string, zone: Exclude<MultiPaneDropZone, 'float'>) {
  if (isFloating(tabId)) {
    const next = { ...floatingMap.value }
    delete next[tabId]
    floatingMap.value = next
  }
  const updated = insertPaneTab(paneTabIds.value, tabId, zone, MAX_PANES)
  paneTabIds.value = updated
  paneRatios.value = equalPaneRatios(updated.length)
  focusedTabId.value = tabId
  emit('switchTab', tabId)
  closeMenus()
}

// --- Floating Window Hover Reveal ---
function revealFloatBarsBriefly(tabId: string, ms = 1100) {
  floatBarsVisible.value = { ...floatBarsVisible.value, [tabId]: true }
  if (floatHideTimers[tabId]) clearTimeout(floatHideTimers[tabId])
  floatHideTimers[tabId] = setTimeout(() => {
    if (draggingFloatId.value !== tabId && !childMenuOpen.value) {
      floatBarsVisible.value = { ...floatBarsVisible.value, [tabId]: false }
    }
    delete floatHideTimers[tabId]
  }, ms)
}

function onFloatPointerMove(tabId: string, e: PointerEvent) {
  const el = e.currentTarget as HTMLElement | null
  if (!el) return
  const rect = el.getBoundingClientRect()
  const localY = e.clientY - rect.top
  const inBar = Boolean((e.target as HTMLElement | null)?.closest('[data-reader-bar]'))
  const nearEdge = localY <= 36 || localY >= rect.height - 36
  if (inBar || nearEdge || draggingFloatId.value === tabId || childMenuOpen.value) {
    if (floatHideTimers[tabId]) {
      clearTimeout(floatHideTimers[tabId])
      delete floatHideTimers[tabId]
    }
    if (!floatBarsVisible.value[tabId]) {
      floatBarsVisible.value = { ...floatBarsVisible.value, [tabId]: true }
    }
  } else if (floatBarsVisible.value[tabId] && !floatHideTimers[tabId]) {
    floatHideTimers[tabId] = setTimeout(() => {
      floatBarsVisible.value = { ...floatBarsVisible.value, [tabId]: false }
      delete floatHideTimers[tabId]
    }, 240)
  }
}

function onFloatPointerLeave(tabId: string) {
  if (draggingFloatId.value === tabId || childMenuOpen.value) return
  if (floatHideTimers[tabId]) {
    clearTimeout(floatHideTimers[tabId])
    delete floatHideTimers[tabId]
  }
  floatBarsVisible.value = { ...floatBarsVisible.value, [tabId]: false }
}

// --- Pop Out & Dock Back ---
function popOutTab(tabId: string, pointerX?: number, pointerY?: number): FloatingWinState | null {
  closeMenus()
  if (!props.tabs.some((t) => t.id === tabId)) return null
  const count = Object.keys(floatingMap.value).length
  const w = Math.min(540, Math.max(360, Math.round(window.innerWidth * 0.4)))
  const h = Math.min(680, Math.max(420, Math.round(window.innerHeight * 0.72)))
  const x =
    pointerX != null
      ? Math.min(Math.max(12, Math.round(pointerX - w / 2)), Math.max(12, window.innerWidth - w - 12))
      : Math.min(Math.max(24, Math.round((window.innerWidth - w) / 2 + count * 28)), Math.max(12, window.innerWidth - w - 12))
  const y =
    pointerY != null
      ? Math.min(Math.max(12, Math.round(pointerY - 16)), Math.max(12, window.innerHeight - h - 12))
      : Math.min(Math.max(48, Math.round((window.innerHeight - h) / 2 + count * 22)), Math.max(12, window.innerHeight - h - 12))

  zCounter += 1
  const win: FloatingWinState = { x, y, w, h, z: zCounter }
  floatingMap.value = { ...floatingMap.value, [tabId]: win }
  focusedTabId.value = tabId
  nextTick(() => revealFloatBarsBriefly(tabId, 1100))

  const remaining = paneTabIds.value.filter((id) => id !== tabId)
  if (remaining.length > 0) {
    paneTabIds.value = remaining
    paneRatios.value = equalPaneRatios(remaining.length)
  } else {
    const nextDocked = props.tabs.find((t) => !floatingMap.value[t.id])
    paneTabIds.value = nextDocked ? [nextDocked.id] : []
    paneRatios.value = equalPaneRatios(paneTabIds.value.length)
    if (nextDocked) emit('switchTab', nextDocked.id)
  }
  return win
}

function dockTabBack(tabId: string) {
  closeMenus()
  if (!floatingMap.value[tabId]) return
  const next = { ...floatingMap.value }
  delete next[tabId]
  floatingMap.value = next

  if (paneTabIds.value.length === 0) {
    paneTabIds.value = [tabId]
    paneRatios.value = [100]
  } else if (paneTabIds.value.length < MAX_PANES && !paneTabIds.value.includes(tabId)) {
    paneTabIds.value = [...paneTabIds.value, tabId]
    paneRatios.value = equalPaneRatios(paneTabIds.value.length)
  } else {
    paneTabIds.value = [tabId]
    paneRatios.value = [100]
  }
  focusedTabId.value = tabId
  emit('switchTab', tabId)
}

function bringFloatToFront(tabId: string) {
  const win = floatingMap.value[tabId]
  if (!win) return
  zCounter += 1
  floatingMap.value = { ...floatingMap.value, [tabId]: { ...win, z: zCounter } }
  focusedTabId.value = tabId
}

function toggleFloatSize(tabId: string) {
  const win = floatingMap.value[tabId]
  if (!win) return
  if (win.expanded) {
    const w = Math.min(540, Math.round(window.innerWidth * 0.4))
    const h = Math.min(680, Math.round(window.innerHeight * 0.72))
    floatingMap.value = {
      ...floatingMap.value,
      [tabId]: {
        ...win,
        expanded: false,
        w,
        h,
        x: Math.min(win.x, Math.max(12, window.innerWidth - w - 12)),
        y: Math.min(win.y, Math.max(44, window.innerHeight - h - 12)),
      },
    }
  } else {
    const w = Math.round(window.innerWidth * 0.86)
    const h = Math.round(window.innerHeight * 0.86)
    floatingMap.value = {
      ...floatingMap.value,
      [tabId]: {
        ...win,
        expanded: true,
        w,
        h,
        x: Math.round((window.innerWidth - w) / 2),
        y: Math.max(40, Math.round((window.innerHeight - h) / 2)),
      },
    }
  }
}

// --- Live Floating Window Drag (move freely, drag to top edge to dock, drag to left/right edge to split!) ---
let floatDragId: string | null = null
let floatStartX = 0
let floatStartY = 0
let floatOrigX = 0
let floatOrigY = 0

function beginLiveFloatDrag(tabId: string, win: FloatingWinState, startX: number, startY: number) {
  floatDragId = tabId
  draggingFloatId.value = tabId
  floatStartX = startX
  floatStartY = startY
  floatOrigX = win.x
  floatOrigY = win.y
  dockHoverTop.value = false
  edgeSnapPreview.value = null
  window.addEventListener('pointermove', onFloatDragMove)
  window.addEventListener('pointerup', onFloatDragUp)
  window.addEventListener('pointercancel', onFloatDragUp)
}

function startFloatDrag(tabId: string, e: PointerEvent) {
  if (e.button !== 0 || (e.target as HTMLElement | null)?.closest('button')) return
  const win = floatingMap.value[tabId]
  if (!win) return
  e.preventDefault()
  bringFloatToFront(tabId)
  beginLiveFloatDrag(tabId, win, e.clientX, e.clientY)
}

function onFloatDragMove(e: PointerEvent) {
  if (!floatDragId) return
  const win = floatingMap.value[floatDragId]
  if (!win) return
  const nx = Math.min(Math.max(120 - win.w, floatOrigX + (e.clientX - floatStartX)), window.innerWidth - 120)
  const ny = Math.min(Math.max(0, floatOrigY + (e.clientY - floatStartY)), window.innerHeight - 48)
  floatingMap.value = {
    ...floatingMap.value,
    [floatDragId]: { ...win, x: nx, y: ny },
  }

  dockHoverTop.value = !props.minimized && e.clientY <= 36
  if (!props.minimized && !dockHoverTop.value && paneTabIds.value.length >= 1) {
    if (e.clientX <= 32) edgeSnapPreview.value = 'left'
    else if (e.clientX >= window.innerWidth - 32) edgeSnapPreview.value = 'right'
    else edgeSnapPreview.value = null
  } else {
    edgeSnapPreview.value = null
  }
}

function onFloatDragUp(e: PointerEvent) {
  window.removeEventListener('pointermove', onFloatDragMove)
  window.removeEventListener('pointerup', onFloatDragUp)
  window.removeEventListener('pointercancel', onFloatDragUp)
  const id = floatDragId
  const dockTop = !props.minimized && e.clientY <= 36
  const snapSide = edgeSnapPreview.value
  floatDragId = null
  draggingFloatId.value = null
  dockHoverTop.value = false
  edgeSnapPreview.value = null

  if (!id) return
  if (dockTop) {
    dockTabBack(id)
  } else if (snapSide) {
    placeTabInZone(id, snapSide)
  }
}

// --- Resize Floating Window ---
let resizeFloatId: string | null = null
let resizeStartX = 0
let resizeStartY = 0
let resizeOrigW = 0
let resizeOrigH = 0

function startFloatResize(tabId: string, e: PointerEvent) {
  if (e.button !== 0) return
  const win = floatingMap.value[tabId]
  if (!win) return
  e.preventDefault()
  e.stopPropagation()
  bringFloatToFront(tabId)
  resizeFloatId = tabId
  resizeStartX = e.clientX
  resizeStartY = e.clientY
  resizeOrigW = win.w
  resizeOrigH = win.h
  window.addEventListener('pointermove', onFloatResizeMove)
  window.addEventListener('pointerup', stopFloatResize)
  window.addEventListener('pointercancel', stopFloatResize)
}

function onFloatResizeMove(e: PointerEvent) {
  if (!resizeFloatId) return
  const win = floatingMap.value[resizeFloatId]
  if (!win) return
  const w = Math.min(Math.max(300, resizeOrigW + (e.clientX - resizeStartX)), window.innerWidth - win.x - 8)
  const h = Math.min(Math.max(340, resizeOrigH + (e.clientY - resizeStartY)), window.innerHeight - win.y - 8)
  floatingMap.value = {
    ...floatingMap.value,
    [resizeFloatId]: { ...win, w, h, expanded: false },
  }
}

function stopFloatResize() {
  resizeFloatId = null
  window.removeEventListener('pointermove', onFloatResizeMove)
  window.removeEventListener('pointerup', stopFloatResize)
  window.removeEventListener('pointercancel', stopFloatResize)
}

// --- Draggable Split Dividers ---
let dividerIndex = -1
let dividerStartX = 0
let dividerStartRatios: number[] = []
const draggingDivider = ref(false)

function startDividerDrag(idx: number, e: PointerEvent) {
  if (e.button !== 0 || !dockedRowEl.value) return
  e.preventDefault()
  dividerIndex = idx
  dividerStartX = e.clientX
  dividerStartRatios = [...paneRatios.value]
  draggingDivider.value = true
  window.addEventListener('pointermove', onDividerMove)
  window.addEventListener('pointerup', stopDividerDrag)
  window.addEventListener('pointercancel', stopDividerDrag)
}

function onDividerMove(e: PointerEvent) {
  if (dividerIndex < 0 || !dockedRowEl.value) return
  const totalW = dockedRowEl.value.getBoundingClientRect().width
  if (totalW <= 0) return
  const deltaPct = ((e.clientX - dividerStartX) / totalW) * 100
  const left = dividerStartRatios[dividerIndex]
  const right = dividerStartRatios[dividerIndex + 1]
  const sumPair = left + right
  const minPct = 18
  const clampedLeft = Math.max(minPct, Math.min(sumPair - minPct, left + deltaPct))
  const next = [...dividerStartRatios]
  next[dividerIndex] = clampedLeft
  next[dividerIndex + 1] = sumPair - clampedLeft
  paneRatios.value = next
}

function stopDividerDrag() {
  dividerIndex = -1
  draggingDivider.value = false
  window.removeEventListener('pointermove', onDividerMove)
  window.removeEventListener('pointerup', stopDividerDrag)
  window.removeEventListener('pointercancel', stopDividerDrag)
}

function resetDividerRatios() {
  paneRatios.value = equalPaneRatios(paneTabIds.value.length)
}

// --- True Chrome-Style Tab Drag: Reorder in Strip OR Live Tear-Off Immediately Below Strip! ---
let pendingTabId: string | null = null
let dragStartX = 0
let dragStartY = 0
let dragActivated = false
let dragJustFinished = false

const dragTabId = ref<string | null>(null)
const dropTabId = ref<string | null>(null)
const dropPosition = ref<'before' | 'after'>('before')

function startTabDrag(tabId: string, e: PointerEvent) {
  if (e.button !== 0 || (e.target as HTMLElement | null)?.closest('button')) return
  pendingTabId = tabId
  dragStartX = e.clientX
  dragStartY = e.clientY
  dragActivated = false
  window.addEventListener('pointermove', onTabPointerMove)
  window.addEventListener('pointerup', onTabPointerUp)
  window.addEventListener('pointercancel', onTabPointerUp)
}

function cleanupTabDrag() {
  window.removeEventListener('pointermove', onTabPointerMove)
  window.removeEventListener('pointerup', onTabPointerUp)
  window.removeEventListener('pointercancel', onTabPointerUp)
  pendingTabId = null
  dragTabId.value = null
  dropTabId.value = null
  dragActivated = false
}

function onTabPointerMove(e: PointerEvent) {
  if (!pendingTabId) return
  if (!dragActivated && Math.hypot(e.clientX - dragStartX, e.clientY - dragStartY) < 6) return
  if (!dragActivated) {
    dragActivated = true
    dragTabId.value = pendingTabId
    closeMenus()
  }

  const stripBottom = tabStripEl.value?.getBoundingClientRect().bottom ?? 38
  // LIVE CHROME TEAR-OFF: pulling just 14px below the tab bar immediately turns it into a live floating window!
  if (e.clientY > stripBottom + 14) {
    const tornId = pendingTabId
    cleanupTabDrag()
    dragJustFinished = true
    window.setTimeout(() => {
      dragJustFinished = false
    }, 150)

    const existing = floatingMap.value[tornId]
    const win = existing ?? popOutTab(tornId, e.clientX, e.clientY)
    if (win) {
      bringFloatToFront(tornId)
      beginLiveFloatDrag(tornId, win, e.clientX, e.clientY)
    }
    return
  }

  // Otherwise reorder horizontally inside the tab strip
  const els = Array.from(tabStripEl.value?.querySelectorAll<HTMLElement>('[data-comic-tab-id]') ?? [])
  let found: HTMLElement | null = null
  for (const el of els) {
    const r = el.getBoundingClientRect()
    if (e.clientX >= r.left && e.clientX <= r.right) {
      found = el
      dropPosition.value = e.clientX < r.left + r.width / 2 ? 'before' : 'after'
      break
    }
  }
  dropTabId.value = found?.dataset.comicTabId ?? null
}

function onTabPointerUp() {
  const id = dragTabId.value
  const targetId = dropTabId.value
  const pos = dropPosition.value
  const wasActive = dragActivated
  cleanupTabDrag()

  if (wasActive && id) {
    if (targetId && targetId !== id) {
      const fromIdx = props.tabs.findIndex((t) => t.id === id)
      const rawToIdx = props.tabs.findIndex((t) => t.id === targetId)
      if (fromIdx >= 0 && rawToIdx >= 0) {
        const targetTab = props.tabs[rawToIdx]
        let toIdx = pos === 'after' ? rawToIdx + 1 : rawToIdx
        if (fromIdx < toIdx) toIdx -= 1
        const reordered = reorderWithinList(props.tabs, fromIdx, toIdx)
        emit('reorderTabs', reordered.map((t) => t.id))
        if (targetTab && targetTab.groupId !== props.tabs[fromIdx].groupId) {
          emit('assignGroup', id, targetTab.groupId)
        }
      }
    }
    dragJustFinished = true
    window.setTimeout(() => {
      dragJustFinished = false
    }, 120)
  }
}

function handleTabClick(tabId: string) {
  if (dragJustFinished) return
  if (isFloating(tabId)) {
    bringFloatToFront(tabId)
    return
  }
  focusedTabId.value = tabId
  if (!paneTabIds.value.includes(tabId)) {
    if (paneTabIds.value.length <= 1) {
      paneTabIds.value = [tabId]
      paneRatios.value = [100]
    } else {
      const next = [...paneTabIds.value]
      next[next.length - 1] = tabId
      paneTabIds.value = next
    }
  }
  emit('switchTab', tabId)
}

// --- Context Menus ---
const tabMenu = ref<{ tabId: string; x: number; y: number } | null>(null)
const groupMenu = ref<{ groupId: string; x: number; y: number } | null>(null)
const groupNameDraft = ref('')

const tabMenuTarget = computed(() =>
  tabMenu.value ? props.tabs.find((t) => t.id === tabMenu.value!.tabId) ?? null : null,
)
const groupMenuTarget = computed(() =>
  groupMenu.value ? props.groups.find((g) => g.id === groupMenu.value!.groupId) ?? null : null,
)

function closeMenus() {
  tabMenu.value = null
  groupMenu.value = null
}

function openTabMenu(tabId: string, e: MouseEvent) {
  e.preventDefault()
  e.stopPropagation()
  groupMenu.value = null
  tabMenu.value = {
    tabId,
    x: Math.min(e.clientX, window.innerWidth - 220),
    y: Math.min(e.clientY, window.innerHeight - 340),
  }
}

function openGroupMenu(group: ComicTabGroup, e: MouseEvent) {
  e.preventDefault()
  e.stopPropagation()
  tabMenu.value = null
  groupNameDraft.value = group.name
  groupMenu.value = {
    groupId: group.id,
    x: Math.min(e.clientX, window.innerWidth - 220),
    y: Math.min(e.clientY, window.innerHeight - 230),
  }
}

function commitGroupName() {
  if (!groupMenu.value) return
  const clean = groupNameDraft.value.trim()
  if (clean) emit('updateGroup', groupMenu.value.groupId, { name: clean })
}

function handleCreateNewGroupForTab(tabId: string) {
  emit('createGroup', [tabId])
  closeMenus()
}

function tabDisplayClass(tabId: string): string {
  if (isFloating(tabId)) {
    return 'bg-[#171b24] text-[#93c5fd] border-x border-t border-white/[0.1] rounded-t-md'
  }
  if (paneTabIds.value.includes(tabId)) {
    return 'bg-[#1a1e27] text-white border-x border-t-2 border-t-[#3b82f6] border-x-white/[0.12] rounded-t-md -mb-px pb-px z-10'
  }
  return 'bg-transparent text-[#94a3b8] hover:bg-white/[0.06] hover:text-[#e2e8f0] rounded-t-md border-x border-transparent'
}

function paneWrapperStyle(tabId: string): Record<string, string> {
  const fl = floatingMap.value[tabId]
  if (fl) {
    return {
      position: 'fixed',
      left: `${fl.x}px`,
      top: `${fl.y}px`,
      width: `${fl.w}px`,
      height: `${fl.h}px`,
      zIndex: String(65 + fl.z),
      pointerEvents: 'auto',
    }
  }
  const idx = paneIndexOf(tabId)
  if (idx < 0) return {}
  const ratio = paneRatios.value[idx] ?? 100 / Math.max(1, paneTabIds.value.length)
  return {
    order: String(idx * 2),
    flexBasis: `${ratio}%`,
    flexGrow: '1',
    flexShrink: '1',
  }
}

onMounted(() => {
  window.addEventListener('keydown', onReaderKeydown)
  window.addEventListener('pointermove', onWindowPointerMove)
  if (!props.minimized) pulseBarsReveal(1200)
})

onBeforeUnmount(() => {
  clearHideTimer()
  if (briefTimer) clearTimeout(briefTimer)
  for (const t of Object.values(floatHideTimers)) {
    if (t) clearTimeout(t)
  }
  window.removeEventListener('keydown', onReaderKeydown)
  window.removeEventListener('pointermove', onWindowPointerMove)
  cleanupTabDrag()
  window.removeEventListener('pointermove', onFloatDragMove)
  window.removeEventListener('pointerup', onFloatDragUp)
  window.removeEventListener('pointercancel', onFloatDragUp)
  stopFloatResize()
  stopDividerDrag()
})
</script>

<template>
  <!-- Root remains mounted so Floating Mini Windows stay alive even over the bookshelf (single instance, zero reload!) -->
  <div class="fixed inset-0 z-50 pointer-events-none select-none">
    <!-- Fullscreen Dark Studio Canvas Container (becomes transparent pass-through when minimized!) -->
    <div
      class="fixed inset-0 z-[50] text-[#e2e8f0] flex flex-col"
      :class="minimized ? 'pointer-events-none bg-transparent' : 'pointer-events-auto bg-[#090a0d]'"
    >
      <!-- Minimal Solid Browser Tab Strip (100% Opaque #111318, Chrome-style connected tabs) -->
      <div
        v-show="!minimized"
        ref="tabStripEl"
        data-reader-bar
        class="h-10 px-2 pt-1.5 bg-[#111318] border-b flex items-end gap-1 shrink-0 z-[58] transition-transform duration-150 ease-out"
        :class="[
          dockHoverTop ? 'border-[#3b82f6] shadow-[0_2px_16px_rgba(59,130,246,0.35)]' : 'border-white/[0.1] shadow-[0_4px_20px_rgba(0,0,0,0.6)]',
          autoHideBars ? 'fixed top-0 inset-x-0' : 'relative',
          autoHideBars && !barsVisible ? '-translate-y-full pointer-events-none' : 'translate-y-0',
        ]"
      >
        <div class="flex-1 min-w-0 flex items-end gap-0.5 overflow-x-auto no-scrollbar">
          <template v-for="seg in segments" :key="seg.kind === 'group' ? seg.group.id : seg.tab.id">
            <!-- Colored Tab Group -->
            <div
              v-if="seg.kind === 'group'"
              class="flex items-end gap-0.5 shrink-0 rounded-t-md px-1 pt-0.5 bg-white/[0.03] border border-b-0 border-white/[0.08]"
            >
              <button
                type="button"
                class="inline-flex items-center gap-1 px-1.5 py-1 mb-0.5 rounded border text-[11px] font-medium transition-colors max-w-[128px] shrink-0"
                :class="tabGroupColorMeta(seg.group.color).chipClass"
                :title="`${seg.group.name}（点击折叠 · 右键编辑）`"
                @click="emit('toggleGroupCollapse', seg.group.id)"
                @contextmenu="openGroupMenu(seg.group, $event)"
              >
                <span class="w-1.5 h-1.5 rounded-full shrink-0" :class="tabGroupColorMeta(seg.group.color).dotClass" />
                <span class="truncate">{{ seg.group.name }}</span>
                <span class="text-[10px] opacity-75 ds-num">{{ seg.tabs.length }}</span>
                <ChevronRight v-if="seg.group.collapsed" class="w-3 h-3 shrink-0 opacity-75" />
                <ChevronDown v-else class="w-3 h-3 shrink-0 opacity-75" />
              </button>

              <template v-if="!seg.group.collapsed">
                <div
                  v-for="tab in seg.tabs"
                  :key="tab.id"
                  :data-comic-tab-id="tab.id"
                  class="group relative flex items-center gap-1.5 h-8 pl-2.5 pr-1.5 max-w-[205px] min-w-[96px] cursor-pointer transition-colors shrink-0"
                  :class="[
                    tabDisplayClass(tab.id),
                    dragTabId === tab.id ? 'opacity-40' : '',
                  ]"
                  :title="`${tab.manifest.title}（左右拖动排序 · 往下拖直接变悬浮小窗）`"
                  @pointerdown="startTabDrag(tab.id, $event)"
                  @click="handleTabClick(tab.id)"
                  @contextmenu="openTabMenu(tab.id, $event)"
                >
                  <div
                    v-if="dropTabId === tab.id && dragTabId && dragTabId !== tab.id && dropPosition === 'before'"
                    class="absolute left-0 top-1.5 bottom-1.5 w-0.5 rounded-full bg-white pointer-events-none"
                  />
                  <div
                    v-if="dropTabId === tab.id && dragTabId && dragTabId !== tab.id && dropPosition === 'after'"
                    class="absolute right-0 top-1.5 bottom-1.5 w-0.5 rounded-full bg-white pointer-events-none"
                  />
                  <PictureInPicture2
                    v-if="isFloating(tab.id)"
                    class="w-3 h-3 text-[#60a5fa] shrink-0"
                    aria-hidden="true"
                  />
                  <span
                    v-else-if="isSplitActive && paneIndexOf(tab.id) >= 0"
                    class="text-[10px] ds-num font-medium px-1 rounded shrink-0"
                    :class="focusedTabId === tab.id ? 'bg-[#3b82f6] text-white' : 'bg-white/[0.1] text-[#cbd5e1]'"
                  >
                    {{ paneIndexOf(tab.id) + 1 }}
                  </span>
                  <span class="text-xs truncate flex-1">{{ tab.manifest.title }}</span>
                  <button
                    type="button"
                    aria-label="关闭标签"
                    class="p-0.5 rounded hover:bg-white/[0.14] text-[#94a3b8] hover:text-white shrink-0"
                    @pointerdown.stop
                    @click.stop="emit('closeTab', tab.id)"
                  >
                    <X class="w-3 h-3" aria-hidden="true" />
                  </button>
                </div>
              </template>
            </div>

            <!-- Standalone Browser Tab -->
            <div
              v-else
              :data-comic-tab-id="seg.tab.id"
              class="group relative flex items-center gap-1.5 h-8 pl-2.5 pr-1.5 max-w-[220px] min-w-[108px] cursor-pointer transition-colors shrink-0"
              :class="[
                tabDisplayClass(seg.tab.id),
                dragTabId === seg.tab.id ? 'opacity-40' : '',
              ]"
              :title="`${seg.tab.manifest.title}（左右拖动排序 · 往下拖直接变悬浮小窗）`"
              @pointerdown="startTabDrag(seg.tab.id, $event)"
              @click="handleTabClick(seg.tab.id)"
              @contextmenu="openTabMenu(seg.tab.id, $event)"
            >
              <div
                v-if="dropTabId === seg.tab.id && dragTabId && dragTabId !== seg.tab.id && dropPosition === 'before'"
                class="absolute left-0 top-1.5 bottom-1.5 w-0.5 rounded-full bg-white pointer-events-none"
              />
              <div
                v-if="dropTabId === seg.tab.id && dragTabId && dragTabId !== seg.tab.id && dropPosition === 'after'"
                class="absolute right-0 top-1.5 bottom-1.5 w-0.5 rounded-full bg-white pointer-events-none"
              />
              <PictureInPicture2
                v-if="isFloating(seg.tab.id)"
                class="w-3 h-3 text-[#60a5fa] shrink-0"
                aria-hidden="true"
              />
              <span
                v-else-if="isSplitActive && paneIndexOf(seg.tab.id) >= 0"
                class="text-[10px] ds-num font-medium px-1 rounded shrink-0"
                :class="focusedTabId === seg.tab.id ? 'bg-[#3b82f6] text-white' : 'bg-white/[0.1] text-[#cbd5e1]'"
              >
                {{ paneIndexOf(seg.tab.id) + 1 }}
              </span>
              <span class="text-xs truncate flex-1">{{ seg.tab.manifest.title }}</span>
              <button
                type="button"
                aria-label="关闭标签"
                class="p-0.5 rounded hover:bg-white/[0.14] text-[#94a3b8] hover:text-white shrink-0"
                @pointerdown.stop
                @click.stop="emit('closeTab', seg.tab.id)"
              >
                <X class="w-3 h-3" aria-hidden="true" />
              </button>
            </div>
          </template>

          <!-- New Tab (+) Button -->
          <button
            type="button"
            class="ml-0.5 mb-1 w-6 h-6 rounded inline-flex items-center justify-center text-[#94a3b8] hover:text-white hover:bg-white/[0.1] transition-colors shrink-0"
            title="返回书架打开更多漫画"
            aria-label="打开新漫画"
            @click="emit('minimize')"
          >
            <Plus class="w-3.5 h-3.5" aria-hidden="true" />
          </button>

          <!-- Quiet Inline Dock Hint (replaces ugly giant blue banner!) -->
          <span
            v-if="dockHoverTop"
            class="ml-2 mb-1 px-2 py-0.5 rounded bg-white/[0.1] text-[11px] text-[#e2e8f0] shrink-0"
          >
            松开合并到标签栏
          </span>
        </div>

        <!-- Inline Single-Pane Reading Controls -->
        <div
          v-show="!isSplitActive"
          ref="inlineControlsEl"
          class="flex items-center gap-1 mb-1 shrink-0 pl-2 border-l border-white/[0.1]"
        />

        <!-- Compact Right Actions -->
        <div class="flex items-center gap-1 mb-1 shrink-0 pl-2 border-l border-white/[0.1]">
          <div
            v-if="dockedTabs.length >= 2"
            class="inline-flex items-center rounded border border-white/[0.12] bg-[#0a0c10] overflow-hidden h-6"
          >
            <button
              type="button"
              class="px-1.5 h-full inline-flex items-center transition-colors"
              :class="paneTabIds.length === 1 ? 'bg-[#3b82f6] text-white' : 'text-[#94a3b8] hover:text-white hover:bg-white/[0.08]'"
              title="单栏"
              aria-label="单栏"
              @click="setPaneCount(1)"
            >
              <Square class="w-3 h-3" aria-hidden="true" />
            </button>
            <button
              type="button"
              class="px-1.5 h-full inline-flex items-center transition-colors"
              :class="paneTabIds.length === 2 ? 'bg-[#3b82f6] text-white' : 'text-[#94a3b8] hover:text-white hover:bg-white/[0.08]'"
              title="双栏并排（2 本不同漫画）"
              aria-label="双栏并排"
              @click="setPaneCount(2)"
            >
              <Columns2 class="w-3 h-3" aria-hidden="true" />
            </button>
            <button
              v-if="dockedTabs.length >= 3"
              type="button"
              class="px-1.5 h-full inline-flex items-center transition-colors"
              :class="paneTabIds.length >= 3 ? 'bg-[#3b82f6] text-white' : 'text-[#94a3b8] hover:text-white hover:bg-white/[0.08]'"
              title="三栏并排（3 本不同漫画）"
              aria-label="三栏并排"
              @click="setPaneCount(3)"
            >
              <Columns3 class="w-3 h-3" aria-hidden="true" />
            </button>
          </div>

          <button
            v-if="!isSplitActive && paneTabIds.length === 1"
            type="button"
            class="p-1 rounded text-[#cbd5e1] hover:text-white hover:bg-white/[0.1] transition-colors"
            title="弹出为悬浮小窗"
            aria-label="弹出为悬浮小窗"
            @click="popOutTab(paneTabIds[0])"
          >
            <PictureInPicture2 class="w-3.5 h-3.5" aria-hidden="true" />
          </button>

          <button
            type="button"
            class="p-1 rounded transition-colors"
            :class="autoHideBars ? 'text-[#94a3b8] hover:text-white hover:bg-white/[0.1]' : 'bg-[#3b82f6]/20 text-[#93c5fd]'"
            :title="autoHideBars ? '自动隐藏中（按 H 固定）' : '已固定栏位（按 H 自动隐藏）'"
            :aria-label="autoHideBars ? '固定工具栏' : '开启自动隐藏'"
            :aria-pressed="!autoHideBars"
            @click="toggleAutoHideBars"
          >
            <PinOff v-if="autoHideBars" class="w-3.5 h-3.5" aria-hidden="true" />
            <Pin v-else class="w-3.5 h-3.5" aria-hidden="true" />
          </button>

          <button
            type="button"
            class="inline-flex items-center gap-1 px-2 h-6 rounded text-[11px] text-[#e2e8f0] hover:text-white hover:bg-white/[0.1] transition-colors"
            title="返回书架（Esc）"
            @click="emit('minimize')"
          >
            <Library class="w-3.5 h-3.5" aria-hidden="true" />
            <span class="hidden sm:inline">书架</span>
          </button>

          <button
            type="button"
            class="p-1 rounded text-[#94a3b8] hover:text-rose-300 hover:bg-rose-500/20 transition-colors"
            title="关闭全部标签"
            aria-label="关闭全部标签"
            @click="emit('closeAll')"
          >
            <X class="w-3.5 h-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>

      <!-- True CSS Flex Multi-Pane Row (pass-through when minimized so floating panes stay mounted & live!) -->
      <div ref="dockedRowEl" class="relative flex-1 min-h-0 flex w-full overflow-hidden">
        <!-- Empty Docked Placeholder (when every tab is currently floating) -->
        <div
          v-if="!minimized && paneTabIds.length === 0 && hasFloating"
          class="flex-1 flex flex-col items-center justify-center gap-3 text-sm text-[#94a3b8]"
        >
          <p>当前漫画均在悬浮小窗中</p>
          <button
            type="button"
            class="px-3 py-1.5 rounded-md bg-white/[0.08] hover:bg-white/[0.14] text-[#e2e8f0] text-xs transition-colors"
            @click="emit('minimize')"
          >
            返回书架
          </button>
        </div>

        <!-- Draggable Hairline Dividers Between Adjacent Docked Panes -->
        <div
          v-for="idx in minimized ? 0 : Math.max(0, paneTabIds.length - 1)"
          :key="`div-${idx}`"
          :style="{ order: String((idx - 1) * 2 + 1) }"
          class="relative w-px shrink-0 bg-white/[0.1] z-20 cursor-col-resize group/div"
          title="拖动调整分栏宽度 · 双击平均分配"
          @pointerdown="startDividerDrag(idx - 1, $event)"
          @dblclick="resetDividerRatios"
        >
          <span
            class="absolute inset-y-0 -left-1 -right-1 transition-colors"
            :class="draggingDivider ? 'bg-[#3b82f6]/50' : 'group-hover/div:bg-white/[0.18]'"
          />
        </div>

        <!-- Single Keep-Alive List: Docked Panes participate in Flex Row, Floating Panes lift to fixed! -->
        <div
          v-for="tab in tabs"
          :key="tab.id"
          v-show="isTabVisible(tab.id)"
          :style="paneWrapperStyle(tab.id)"
          :class="
            isFloating(tab.id)
              ? 'rounded-lg overflow-hidden border border-white/[0.14] bg-[#090a0d] shadow-[0_24px_64px_rgba(0,0,0,0.78)] flex flex-col'
              : 'relative min-w-0 h-full flex flex-col overflow-hidden'
          "
          @pointerdown="isFloating(tab.id) ? bringFloatToFront(tab.id) : (focusedTabId = tab.id)"
          @pointermove="isFloating(tab.id) && onFloatPointerMove(tab.id, $event)"
          @pointerleave="isFloating(tab.id) && onFloatPointerLeave(tab.id)"
        >
          <!-- Single Merged Solid Auto-Hide Header for Floating Window (Title Left, Controls Right, NO Move Arrow!) -->
          <div
            v-if="isFloating(tab.id)"
            data-reader-bar
            class="absolute top-0 inset-x-0 z-30 h-8 px-2.5 bg-[#111318] border-b border-white/[0.12] flex items-center justify-between gap-2 text-[11px] text-white cursor-move transition-transform duration-150 ease-out"
            :class="
              floatBarsVisible[tab.id] || draggingFloatId === tab.id || childMenuOpen
                ? 'translate-y-0'
                : '-translate-y-full pointer-events-none'
            "
            @pointerdown="startFloatDrag(tab.id, $event)"
          >
            <span class="truncate font-medium min-w-0 flex-1 text-[#eef2f7]" :title="tab.manifest.title">
              {{ tab.manifest.title }}
            </span>
            <div class="flex items-center gap-1 shrink-0">
              <div
                :ref="(el) => setFloatBarEl(tab.id, el)"
                class="flex items-center gap-1 shrink-0"
              />
              <span class="h-3.5 w-px bg-white/[0.14] mx-0.5" aria-hidden="true" />
              <button
                type="button"
                class="p-1 rounded hover:bg-white/[0.12] text-[#cbd5e1] hover:text-white transition-colors"
                title="挂回标签栏（或拖到屏幕顶部）"
                aria-label="挂回标签栏"
                @click.stop="dockTabBack(tab.id)"
              >
                <ArrowDownToLine class="w-3.5 h-3.5" aria-hidden="true" />
              </button>
              <button
                type="button"
                class="p-1 rounded hover:bg-white/[0.12] text-[#cbd5e1] hover:text-white transition-colors"
                :title="floatingMap[tab.id]?.expanded ? '还原大小' : '放大窗口'"
                :aria-label="floatingMap[tab.id]?.expanded ? '还原大小' : '放大窗口'"
                @click.stop="toggleFloatSize(tab.id)"
              >
                <Minimize2 v-if="floatingMap[tab.id]?.expanded" class="w-3.5 h-3.5" aria-hidden="true" />
                <Maximize2 v-else class="w-3.5 h-3.5" aria-hidden="true" />
              </button>
              <button
                type="button"
                class="p-1 rounded hover:bg-rose-500/25 text-[#cbd5e1] hover:text-rose-200 transition-colors"
                title="关闭"
                aria-label="关闭窗口"
                @click.stop="emit('closeTab', tab.id)"
              >
                <X class="w-3.5 h-3.5" aria-hidden="true" />
              </button>
            </div>
          </div>

          <ComicReaderPane
            :manifest="tab.manifest"
            :initial-progress="tab.progress"
            :jump-seq="tab.jumpSeq"
            :active="isFloating(tab.id) ? focusedTabId === tab.id : !minimized && focusedTabId === tab.id"
            :in-split="!isFloating(tab.id) && isSplitActive"
            :is-floating="isFloating(tab.id)"
            :controls-target="
              isFloating(tab.id)
                ? floatBarEls[tab.id] ?? null
                : !isSplitActive && paneTabIds[0] === tab.id
                  ? inlineControlsEl
                  : null
            "
            :auto-hide-bars="isFloating(tab.id) ? true : autoHideBars"
            :bars-visible="isFloating(tab.id) ? Boolean(floatBarsVisible[tab.id] || draggingFloatId === tab.id || childMenuOpen) : barsVisible"
            @menu-open-change="(open) => (childMenuOpen = open)"
            @save-progress="(p) => emit('saveProgress', tab.id, p)"
            @minimize="isFloating(tab.id) ? dockTabBack(tab.id) : isSplitActive ? setPaneCount(1) : emit('minimize')"
            @expand-only="expandOnlyTab(tab.id)"
            @pop-out="popOutTab(tab.id)"
          />

          <!-- Quiet Bottom-Right Resize Grip for Floating Window -->
          <div
            v-if="isFloating(tab.id)"
            class="absolute right-0 bottom-0 w-3.5 h-3.5 cursor-nwse-resize z-30 flex items-end justify-end p-0.5 transition-opacity"
            :class="floatBarsVisible[tab.id] ? 'opacity-60 hover:opacity-100 text-white' : 'opacity-0'"
            title="拖动调整大小"
            @pointerdown="startFloatResize(tab.id, $event)"
          >
            <span class="w-2 h-2 border-r-2 border-b-2 border-current rounded-br-[2px]" />
          </div>
        </div>
      </div>
    </div>

    <!-- Quiet Native Dark-Glass Edge-Snap Frame (NO garish blue dashed boxes!) -->
    <div
      v-if="!minimized && edgeSnapPreview === 'left'"
      class="fixed left-2 top-11 bottom-2 w-[38%] rounded-lg border border-white/25 bg-white/[0.06] pointer-events-none z-[62]"
    />
    <div
      v-if="!minimized && edgeSnapPreview === 'right'"
      class="fixed right-2 top-11 bottom-2 w-[38%] rounded-lg border border-white/25 bg-white/[0.06] pointer-events-none z-[62]"
    />

    <!-- Backdrop for Context Menus -->
    <div v-if="tabMenu || groupMenu" class="fixed inset-0 z-[100] pointer-events-auto" @click="closeMenus" />

    <!-- Tab Right-Click Menu -->
    <div
      v-if="tabMenu && tabMenuTarget"
      class="fixed z-[105] pointer-events-auto w-52 rounded-lg border border-white/[0.14] bg-[#161921] shadow-2xl p-1 text-xs space-y-0.5 text-[#e2e8f0]"
      :style="{ left: `${tabMenu.x}px`, top: `${tabMenu.y}px` }"
    >
      <button
        v-if="!isFloating(tabMenuTarget.id)"
        type="button"
        class="w-full px-2.5 py-1.5 rounded-md text-left flex items-center gap-2 hover:bg-white/[0.08] transition-colors"
        @click="popOutTab(tabMenuTarget.id)"
      >
        <PictureInPicture2 class="w-3.5 h-3.5 text-[#94a3b8]" aria-hidden="true" />
        <span>弹出为悬浮小窗</span>
      </button>
      <button
        v-else
        type="button"
        class="w-full px-2.5 py-1.5 rounded-md text-left flex items-center gap-2 hover:bg-white/[0.08] transition-colors"
        @click="dockTabBack(tabMenuTarget.id)"
      >
        <ArrowDownToLine class="w-3.5 h-3.5 text-[#94a3b8]" aria-hidden="true" />
        <span>挂回标签栏</span>
      </button>

      <template v-if="tabs.length >= 2">
        <div class="my-1 border-t border-white/[0.08]" />
        <button
          type="button"
          class="w-full px-2.5 py-1.5 rounded-md text-left flex items-center gap-2 hover:bg-white/[0.08] transition-colors"
          @click="placeTabInZone(tabMenuTarget.id, 'left')"
        >
          <Columns2 class="w-3.5 h-3.5 text-[#94a3b8]" aria-hidden="true" />
          <span>左侧并排</span>
        </button>
        <button
          type="button"
          class="w-full px-2.5 py-1.5 rounded-md text-left flex items-center gap-2 hover:bg-white/[0.08] transition-colors"
          @click="placeTabInZone(tabMenuTarget.id, 'center')"
        >
          <Columns3 class="w-3.5 h-3.5 text-[#94a3b8]" aria-hidden="true" />
          <span>中间并排</span>
        </button>
        <button
          type="button"
          class="w-full px-2.5 py-1.5 rounded-md text-left flex items-center gap-2 hover:bg-white/[0.08] transition-colors"
          @click="placeTabInZone(tabMenuTarget.id, 'right')"
        >
          <Columns2 class="w-3.5 h-3.5 text-[#94a3b8]" aria-hidden="true" />
          <span>右侧并排</span>
        </button>
      </template>

      <div class="my-1 border-t border-white/[0.08]" />

      <button
        type="button"
        class="w-full px-2.5 py-1.5 rounded-md text-left flex items-center gap-2 hover:bg-white/[0.08] transition-colors"
        @click="handleCreateNewGroupForTab(tabMenuTarget.id)"
      >
        <FolderPlus class="w-3.5 h-3.5 text-[#94a3b8]" aria-hidden="true" />
        <span>加入新组合</span>
      </button>

      <template v-if="groups.length > 0">
        <div class="px-2.5 pt-1 pb-0.5 text-[10px] text-[#94a3b8]">移到组合</div>
        <button
          v-for="g in groups"
          :key="g.id"
          type="button"
          class="w-full px-2.5 py-1.5 rounded-md text-left flex items-center gap-2 hover:bg-white/[0.08] transition-colors"
          @click="emit('assignGroup', tabMenuTarget.id, g.id); closeMenus()"
        >
          <span class="w-2 h-2 rounded-full shrink-0" :class="tabGroupColorMeta(g.color).dotClass" />
          <span class="truncate flex-1">{{ g.name }}</span>
          <span v-if="tabMenuTarget.groupId === g.id" class="text-[10px] text-[#60a5fa]">当前</span>
        </button>
      </template>

      <button
        v-if="tabMenuTarget.groupId"
        type="button"
        class="w-full px-2.5 py-1.5 rounded-md text-left flex items-center gap-2 hover:bg-white/[0.08] transition-colors"
        @click="emit('assignGroup', tabMenuTarget.id, null); closeMenus()"
      >
        <Ungroup class="w-3.5 h-3.5 text-[#94a3b8]" aria-hidden="true" />
        <span>移出组合</span>
      </button>

      <div class="my-1 border-t border-white/[0.08]" />

      <button
        type="button"
        class="w-full px-2.5 py-1.5 rounded-md text-left hover:bg-white/[0.08] disabled:opacity-35 transition-colors"
        :disabled="tabs.length <= 1"
        @click="emit('closeOtherTabs', tabMenuTarget.id); closeMenus()"
      >
        关闭其他标签
      </button>
      <button
        type="button"
        class="w-full px-2.5 py-1.5 rounded-md text-left text-rose-300 hover:bg-rose-500/20 transition-colors"
        @click="emit('closeTab', tabMenuTarget.id); closeMenus()"
      >
        关闭此标签
      </button>
    </div>

    <!-- Group Right-Click Menu -->
    <div
      v-if="groupMenu && groupMenuTarget"
      class="fixed z-[105] pointer-events-auto w-52 rounded-lg border border-white/[0.14] bg-[#161921] shadow-2xl p-2.5 text-xs space-y-2.5 text-[#e2e8f0]"
      :style="{ left: `${groupMenu.x}px`, top: `${groupMenu.y}px` }"
    >
      <div class="space-y-1">
        <div class="text-[10px] text-[#94a3b8]">组合名称</div>
        <input
          v-model="groupNameDraft"
          class="w-full px-2.5 py-1.5 rounded-md border border-white/[0.14] bg-[#0c0e13] text-xs text-white focus:outline-none focus-visible:ring-1 focus-visible:ring-[#3b82f6]"
          @input="commitGroupName"
          @keydown.enter.prevent="commitGroupName(); closeMenus()"
        />
      </div>

      <div class="space-y-1">
        <div class="text-[10px] text-[#94a3b8]">组合颜色</div>
        <div class="flex items-center gap-2">
          <button
            v-for="c in TAB_GROUP_COLORS"
            :key="c.key"
            type="button"
            class="w-4 h-4 rounded-full transition-transform ring-offset-2 ring-offset-[#161921]"
            :class="[c.dotClass, groupMenuTarget.color === c.key ? 'ring-2 ring-white scale-110' : 'opacity-75 hover:opacity-100']"
            :title="c.label"
            @click="emit('updateGroup', groupMenuTarget.id, { color: c.key })"
          />
        </div>
      </div>

      <div class="pt-1 border-t border-white/[0.08] space-y-0.5">
        <button
          type="button"
          class="w-full px-2 py-1.5 rounded-md text-left flex items-center gap-2 hover:bg-white/[0.08] transition-colors"
          @click="emit('ungroup', groupMenuTarget.id); closeMenus()"
        >
          <Ungroup class="w-3.5 h-3.5" aria-hidden="true" />
          <span>解散组合</span>
        </button>
        <button
          type="button"
          class="w-full px-2 py-1.5 rounded-md text-left flex items-center gap-2 text-rose-300 hover:bg-rose-500/20 transition-colors"
          @click="emit('closeGroup', groupMenuTarget.id); closeMenus()"
        >
          <Trash2 class="w-3.5 h-3.5" aria-hidden="true" />
          <span>关闭整组</span>
        </button>
      </div>
    </div>
  </div>
</template>
