<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Columns2,
  List,
  Maximize2,
  Minus,
  PictureInPicture2,
  Plus,
  ScrollText,
  Square,
} from 'lucide-vue-next'
import type { ComicManifest, ComicProgress, ComicReadMode } from '../types'
import {
  comicPageUrl,
  computeSpreadIndices,
  findVolumeIndexForPage,
  stepPage,
} from '../utils/reader'
import {
  ensurePageDecoded,
  getPageRatio,
  isPageReady,
  preloadComicUrls,
} from '../utils/comicImageCache'

const props = defineProps<{
  manifest: ComicManifest
  initialProgress?: ComicProgress | null
  jumpSeq?: number
  active: boolean
  inSplit?: boolean
  isFloating?: boolean
  controlsTarget?: HTMLElement | null
  autoHideBars?: boolean
  barsVisible?: boolean
}>()

const emit = defineEmits<{
  saveProgress: [progress: ComicProgress]
  minimize: []
  expandOnly: []
  popOut: []
  menuOpenChange: [open: boolean]
}>()

const totalPages = computed(() => props.manifest.pages.length)
const volumes = computed(() => props.manifest.volumes ?? [])
const hasMultiVolumes = computed(() => volumes.value.length > 1)
const showVolumeMenu = ref(false)

watch(showVolumeMenu, (open) => {
  emit('menuOpenChange', open)
})

function resolvePageFromProgress(p?: ComicProgress | null): number {
  const maxPage = Math.max(0, props.manifest.pages.length - 1)
  if (!p) return 0
  if (volumes.value.length > 1 && p.volume_name) {
    const matched = volumes.value.find((v) => v.name === p.volume_name)
    if (matched) {
      const local = Math.max(0, Math.min(p.volume_page ?? 0, Math.max(0, matched.page_count - 1)))
      return Math.max(0, Math.min(matched.start_page + local, maxPage))
    }
  }
  return Math.max(0, Math.min(p.page ?? 0, maxPage))
}

const ZOOM_STORAGE_KEY = 'driveshelf_comic_zoom'
const BASE_WEBTOON_WIDTH = 768
const MIN_ZOOM = 50
const MAX_ZOOM = 200
const ZOOM_STEP = 15
const WIDE_RATIO_THRESHOLD = 1.15
const DEFAULT_PAGE_RATIO = 0.707

function loadSavedZoom(): number {
  try {
    const raw = Number(localStorage.getItem(ZOOM_STORAGE_KEY))
    if (Number.isFinite(raw) && raw >= MIN_ZOOM && raw <= MAX_ZOOM) {
      return Math.round(raw)
    }
  } catch {
    // ignore storage errors
  }
  return 100
}

const currentPage = ref(resolvePageFromProgress(props.initialProgress))
const mode = ref<ComicReadMode>(props.initialProgress?.mode ?? 'single')
const fitWidth = ref<boolean>(false)
const webtoonZoom = ref<number>(loadSavedZoom())
const webtoonContainer = ref<HTMLElement | null>(null)
const canvasEl = ref<HTMLElement | null>(null)
const canvasSize = ref<{ w: number; h: number }>({ w: 0, h: 0 })

// --- Double-Buffered Display State (ZERO black frames on page turn!) ---
const displayedIndices = ref<number[]>([])
const pageRatios = ref<Record<number, number>>({})
const isColdLoading = ref(false)
let renderSeq = 0
let coldSpinnerTimer: ReturnType<typeof setTimeout> | null = null

// Per-pane hover reveal for split-view compact controls
const splitTopHover = ref(false)
const paneHoverBottom = ref(false)

const useInlineControls = computed(() => !props.inSplit && Boolean(props.controlsTarget))
const footerVisible = computed(() => {
  if (props.isFloating) return Boolean(props.barsVisible)
  if (!props.autoHideBars) return true
  return Boolean(props.barsVisible || paneHoverBottom.value)
})

const webtoonContentStyle = computed(() => ({
  width: `${Math.round((BASE_WEBTOON_WIDTH * webtoonZoom.value) / 100)}px`,
  maxWidth: '100%',
}))

function setWebtoonZoom(next: number) {
  const clamped = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, Math.round(next)))
  webtoonZoom.value = clamped
  try {
    localStorage.setItem(ZOOM_STORAGE_KEY, String(clamped))
  } catch {
    // ignore storage errors
  }
}

function zoomIn() {
  setWebtoonZoom(webtoonZoom.value + ZOOM_STEP)
}

function zoomOut() {
  setWebtoonZoom(webtoonZoom.value - ZOOM_STEP)
}

function resetZoom() {
  setWebtoonZoom(100)
}

const currentVolumeIndex = computed(() =>
  findVolumeIndexForPage(volumes.value, currentPage.value),
)
const currentVolume = computed(() => volumes.value[currentVolumeIndex.value] ?? null)
const currentVolumeLocalPage = computed(() => {
  const v = currentVolume.value
  if (!v) return currentPage.value
  return Math.max(0, currentPage.value - v.start_page)
})

const volumeStartMap = computed(() => {
  const map = new Map<number, { index: number; name: string; page_count: number }>()
  if (volumes.value.length > 1) {
    for (const v of volumes.value) {
      map.set(v.start_page, v)
    }
  }
  return map
})

function ratioForPage(idx: number): number | undefined {
  const cached = getPageRatio(comicPageUrl(props.manifest.item_id, idx))
  if (cached != null) return cached
  return pageRatios.value[idx]
}

function isWidePage(idx: number): boolean {
  const r = ratioForPage(idx)
  return r != null && r >= WIDE_RATIO_THRESHOLD
}

function resolveSpreadWithWideSolo(page: number, readMode: ComicReadMode): number[] {
  const base = computeSpreadIndices(page, totalPages.value, readMode, false)
  if (readMode !== 'double' || base.length <= 1) return base
  if (isWidePage(page)) return [page]
  const out: number[] = []
  for (const idx of base) {
    if (isWidePage(idx)) {
      if (out.length > 0) break
      return [idx]
    }
    out.push(idx)
  }
  return out.length > 0 ? out : [page]
}

function clearColdSpinner() {
  if (coldSpinnerTimer) {
    clearTimeout(coldSpinnerTimer)
    coldSpinnerTimer = null
  }
  isColdLoading.value = false
}

/**
 * Commit target spread atomically ONLY after its GPU textures are 100% decoded.
 * - Preloaded pages hit the synchronous fast-path (0ms swap, zero black flash).
 * - Cold jumps keep the previous spread visible until decode finishes.
 */
function commitSpreadFor(page: number, readMode: ComicReadMode) {
  if (totalPages.value === 0 || readMode === 'webtoon') {
    clearColdSpinner()
    return
  }
  const mySeq = ++renderSeq
  const itemId = props.manifest.item_id
  const rawTargets = computeSpreadIndices(page, totalPages.value, readMode, false)
  const urls = rawTargets.map((i) => comicPageUrl(itemId, i))

  const allReady = urls.every((u) => isPageReady(u))
  if (allReady) {
    clearColdSpinner()
    const nextRatios = { ...pageRatios.value }
    for (let i = 0; i < rawTargets.length; i++) {
      const r = getPageRatio(urls[i])
      if (r != null) nextRatios[rawTargets[i]] = r
    }
    pageRatios.value = nextRatios
    displayedIndices.value = resolveSpreadWithWideSolo(page, readMode)
    preloadNeighbors(page)
    return
  }

  // First load ever (no previous frame yet): show quiet spinner after 180ms only
  clearColdSpinner()
  coldSpinnerTimer = setTimeout(() => {
    if (mySeq === renderSeq) isColdLoading.value = true
  }, 180)

  Promise.all(urls.map((u) => ensurePageDecoded(u))).then((entries) => {
    if (mySeq !== renderSeq) return
    clearColdSpinner()
    const nextRatios = { ...pageRatios.value }
    for (let i = 0; i < rawTargets.length; i++) {
      if (entries[i].ratio > 0) {
        nextRatios[rawTargets[i]] = entries[i].ratio
      }
    }
    pageRatios.value = nextRatios
    displayedIndices.value = resolveSpreadWithWideSolo(page, readMode)
    preloadNeighbors(page)
  })
}

function preloadNeighbors(centerPage: number) {
  if (mode.value === 'webtoon' || totalPages.value <= 1) return
  const itemId = props.manifest.item_id
  const offsets = [1, 2, 3, 4, 5, 6, -1, -2]
  const urls: string[] = []
  for (const off of offsets) {
    const idx = centerPage + off
    if (idx >= 0 && idx < totalPages.value) {
      urls.push(comicPageUrl(itemId, idx))
    }
  }
  preloadComicUrls(urls)
}

// Pixel-exact seamless spread dimensions (0px seam, handles differing aspect ratios cleanly)
const multiPageStyles = computed<Record<number, Record<string, string>>>(() => {
  const indices = displayedIndices.value
  if (indices.length < 2 || canvasSize.value.w <= 0 || canvasSize.value.h <= 0) {
    return {}
  }
  const ratios = indices.map((i) => ratioForPage(i) ?? DEFAULT_PAGE_RATIO)
  const totalRatio = ratios.reduce((sum, r) => sum + r, 0)
  if (totalRatio <= 0) return {}

  const targetH = fitWidth.value
    ? canvasSize.value.w / totalRatio
    : Math.min(canvasSize.value.h, canvasSize.value.w / totalRatio)

  const out: Record<number, Record<string, string>> = {}
  for (let i = 0; i < indices.length; i++) {
    out[indices[i]] = {
      width: `${(targetH * ratios[i]).toFixed(2)}px`,
      height: `${targetH.toFixed(2)}px`,
    }
  }
  return out
})

let saveTimer: ReturnType<typeof setTimeout> | null = null
let wheelLock = 0
let canvasObserver: ResizeObserver | null = null

function updateCanvasObserver() {
  canvasObserver?.disconnect()
  const el = canvasEl.value
  if (!el) return
  canvasSize.value = { w: el.clientWidth, h: el.clientHeight }
  canvasObserver = new ResizeObserver((entries) => {
    const rect = entries[0]?.contentRect
    if (rect) {
      canvasSize.value = { w: rect.width, h: rect.height }
    }
  })
  canvasObserver.observe(el)
}

watch(canvasEl, () => {
  updateCanvasObserver()
})

watch(
  () => props.manifest.item_id,
  () => {
    pageRatios.value = {}
    displayedIndices.value = []
    commitSpreadFor(currentPage.value, mode.value)
  },
)

watch(
  [currentPage, mode],
  ([p, m]) => {
    scheduleSave()
    commitSpreadFor(p, m)
  },
  { immediate: true },
)

watch(
  () => props.jumpSeq,
  (seq, prev) => {
    if (seq != null && seq !== prev && seq > 0) {
      jumpToPage(resolvePageFromProgress(props.initialProgress))
    }
  },
)

watch(
  () => props.active,
  (isActive) => {
    if (!isActive) {
      showVolumeMenu.value = false
      flushSave()
    } else {
      preloadNeighbors(currentPage.value)
    }
  },
)

function buildProgressPayload(): ComicProgress {
  const payload: ComicProgress = {
    page: currentPage.value,
    total: totalPages.value,
    mode: mode.value,
    rtl: false,
  }
  if (hasMultiVolumes.value && currentVolume.value) {
    payload.volume_index = currentVolume.value.index
    payload.volume_page = currentVolumeLocalPage.value
    payload.volume_name = currentVolume.value.name
  }
  return payload
}

function scheduleSave() {
  if (saveTimer) clearTimeout(saveTimer)
  saveTimer = setTimeout(() => {
    emit('saveProgress', buildProgressPayload())
  }, 400)
}

function flushSave() {
  if (saveTimer) {
    clearTimeout(saveTimer)
    saveTimer = null
  }
  emit('saveProgress', buildProgressPayload())
}

function jumpToVolume(volIdx: number) {
  const vol = volumes.value[volIdx]
  if (!vol) return
  showVolumeMenu.value = false
  jumpToPage(vol.start_page)
}

defineExpose({
  jumpToPage,
  jumpToVolume,
  flushSave,
})

function goNext() {
  const maxIdx = Math.max(0, totalPages.value - 1)
  if (mode.value === 'double' && displayedIndices.value.length > 0) {
    const lastShown = Math.max(...displayedIndices.value)
    currentPage.value = Math.min(lastShown + 1, maxIdx)
    return
  }
  currentPage.value = stepPage(currentPage.value, totalPages.value, 1, mode.value)
}

function goPrev() {
  if (mode.value === 'double' && currentPage.value > 0) {
    const prevIdx = currentPage.value - 1
    if (isWidePage(prevIdx)) {
      currentPage.value = prevIdx
      return
    }
  }
  currentPage.value = stepPage(currentPage.value, totalPages.value, -1, mode.value)
}

function nudgePage(delta: 1 | -1) {
  const maxIdx = Math.max(0, totalPages.value - 1)
  currentPage.value = Math.max(0, Math.min(currentPage.value + delta, maxIdx))
}

function jumpToPage(pageIdx: number) {
  const clamped = Math.max(0, Math.min(pageIdx, Math.max(0, totalPages.value - 1)))
  currentPage.value = clamped
  if (mode.value === 'webtoon') {
    nextTick(() => {
      const el = webtoonContainer.value?.querySelector(`[data-page="${clamped}"]`)
      el?.scrollIntoView({ behavior: 'instant' as ScrollBehavior, block: 'start' })
    })
  }
}

function handleCanvasClick(e: MouseEvent) {
  if (mode.value === 'webtoon') return
  const target = e.currentTarget as HTMLElement
  const rect = target.getBoundingClientRect()
  const relX = (e.clientX - rect.left) / rect.width
  if (relX < 0.35) goPrev()
  else goNext()
}

function handleWheel(e: WheelEvent) {
  if (mode.value === 'webtoon') return
  if (fitWidth.value) return
  const now = Date.now()
  if (now - wheelLock < 110) return
  wheelLock = now
  if (e.deltaY > 0) goNext()
  else if (e.deltaY < 0) goPrev()
}

function handleWebtoonWheel(e: WheelEvent) {
  if (!(e.ctrlKey || e.metaKey)) return
  e.preventDefault()
  if (e.deltaY < 0) zoomIn()
  else if (e.deltaY > 0) zoomOut()
}

function handleWebtoonScroll() {
  if (!props.active) return
  const container = webtoonContainer.value
  if (!container) return
  const imgs = container.querySelectorAll<HTMLElement>('[data-page]')
  const containerTop = container.getBoundingClientRect().top
  let best = currentPage.value
  let bestDist = Infinity
  for (const el of imgs) {
    const dist = Math.abs(el.getBoundingClientRect().top - containerTop)
    if (dist < bestDist) {
      bestDist = dist
      best = Number(el.dataset.page ?? 0)
    }
  }
  if (best !== currentPage.value) {
    currentPage.value = best
  }
}

function onPanePointerMove(e: PointerEvent) {
  if (props.isFloating) return
  const el = e.currentTarget as HTMLElement | null
  if (!el) return
  const rect = el.getBoundingClientRect()
  const localY = e.clientY - rect.top
  paneHoverBottom.value = localY >= rect.height - 38
  if (props.inSplit) {
    splitTopHover.value = localY <= 48 || showVolumeMenu.value
  }
}

function onPanePointerLeave() {
  paneHoverBottom.value = false
  if (!showVolumeMenu.value) splitTopHover.value = false
}

function handleKeydown(e: KeyboardEvent) {
  if (!props.active) return
  const target = e.target as HTMLElement | null
  if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA')) return

  if (e.key === 'Escape') {
    if (showVolumeMenu.value) {
      showVolumeMenu.value = false
      return
    }
    flushSave()
    emit('minimize')
    return
  }
  if (mode.value === 'webtoon') {
    if (e.ctrlKey || e.metaKey) {
      if (e.key === '=' || e.key === '+') {
        e.preventDefault()
        zoomIn()
      } else if (e.key === '-') {
        e.preventDefault()
        zoomOut()
      } else if (e.key === '0') {
        e.preventDefault()
        resetZoom()
      }
    }
    return
  }
  if (e.key === 'ArrowRight') {
    e.preventDefault()
    if (e.shiftKey) nudgePage(1)
    else goNext()
  } else if (e.key === 'ArrowLeft') {
    e.preventDefault()
    if (e.shiftKey) nudgePage(-1)
    else goPrev()
  } else if (e.key === ' ' || e.key === 'PageDown') {
    e.preventDefault()
    goNext()
  } else if (e.key === 'PageUp') {
    e.preventDefault()
    goPrev()
  } else if (e.key === 'Home') {
    e.preventDefault()
    jumpToPage(0)
  } else if (e.key === 'End') {
    e.preventDefault()
    jumpToPage(totalPages.value - 1)
  }
}

onMounted(() => {
  window.addEventListener('keydown', handleKeydown)
  updateCanvasObserver()
  if (props.active) preloadNeighbors(currentPage.value)
  if (mode.value === 'webtoon' && currentPage.value > 0) {
    jumpToPage(currentPage.value)
  }
})

onBeforeUnmount(() => {
  clearColdSpinner()
  canvasObserver?.disconnect()
  canvasObserver = null
  window.removeEventListener('keydown', handleKeydown)
  emit('menuOpenChange', false)
  flushSave()
})
</script>

<template>
  <div
    class="flex-1 min-h-0 flex flex-col relative bg-[#090a0d] overflow-hidden"
    @pointermove="onPanePointerMove"
    @pointerleave="onPanePointerLeave"
  >
    <!-- Active Pane Hairline Accent (quiet, unmistakable focus cue in split view) -->
    <div
      v-if="inSplit && !isFloating"
      class="pointer-events-none absolute top-0 inset-x-0 h-[2px] z-20 transition-colors duration-150"
      :class="active ? 'bg-[#3b82f6]' : 'bg-transparent'"
    />

    <!-- Teleported Inline Controls (Single-Pane Top Bar OR Single Floating-Window Header Bar) -->
    <Teleport v-if="useInlineControls && controlsTarget" :to="controlsTarget">
      <div class="flex items-center gap-1 text-[11px] shrink-0">
        <!-- Multi-Volume Selector -->
        <div v-if="hasMultiVolumes" class="relative shrink-0">
          <button
            type="button"
            class="inline-flex items-center gap-1 text-[11px] px-1.5 h-6 rounded border border-white/[0.12] bg-white/[0.04] hover:bg-white/[0.1] text-[#e2e8f0] transition-colors max-w-[116px]"
            title="选择分卷"
            @click.stop="showVolumeMenu = !showVolumeMenu"
          >
            <List class="w-3 h-3 text-[#7db4ff] shrink-0" aria-hidden="true" />
            <span class="truncate ds-num">{{ currentVolumeIndex + 1 }}/{{ volumes.length }}卷</span>
            <ChevronDown class="w-3 h-3 opacity-65 shrink-0" aria-hidden="true" />
          </button>

          <div v-if="showVolumeMenu" class="fixed inset-0 z-10" @click.stop="showVolumeMenu = false" />

          <div
            v-if="showVolumeMenu"
            class="absolute right-0 top-full mt-1.5 z-40 w-68 max-h-80 overflow-y-auto rounded-lg border border-white/[0.14] bg-[#161921] shadow-2xl p-1 space-y-0.5"
            style="overscroll-behavior: contain"
          >
            <div class="px-2 py-1 text-[10px] text-[#94a3b8] border-b border-white/[0.08] mb-0.5 ds-num">
              分卷目录（{{ volumes.length }} 卷 · {{ totalPages }} 页）
            </div>
            <button
              v-for="v in volumes"
              :key="v.index"
              type="button"
              class="w-full px-2 py-1.5 rounded-md text-left text-xs flex items-center justify-between gap-2 transition-colors"
              :class="
                v.index === currentVolumeIndex
                  ? 'bg-[#3b82f6]/20 text-[#93c5fd] font-medium'
                  : 'text-[#e2e8f0] hover:bg-white/[0.07]'
              "
              @click.stop="jumpToVolume(v.index)"
            >
              <span class="truncate flex-1 min-w-0">
                <span class="ds-num opacity-60 mr-1">{{ v.index + 1 }}.</span>{{ v.name }}
              </span>
              <span class="text-[10px] ds-num text-[#94a3b8] shrink-0">{{ v.page_count }} 页</span>
            </button>
          </div>
        </div>

        <!-- Read Mode Segmented Control -->
        <div class="inline-flex rounded border border-white/[0.12] bg-[#0a0c10] overflow-hidden h-6 text-[10px]">
          <button
            type="button"
            class="inline-flex items-center gap-1 transition-colors whitespace-nowrap"
            :class="[
              isFloating ? 'px-1.5' : 'px-2',
              mode === 'single' ? 'bg-[#3b82f6] text-white' : 'hover:bg-white/[0.08] text-[#cbd5e1]',
            ]"
            title="单页"
            aria-label="单页模式"
            @click.stop="mode = 'single'"
          >
            <Square class="w-3 h-3" aria-hidden="true" />
            <span v-if="!isFloating">单页</span>
          </button>
          <button
            type="button"
            class="inline-flex items-center gap-1 transition-colors whitespace-nowrap"
            :class="[
              isFloating ? 'px-1.5' : 'px-2',
              mode === 'double' ? 'bg-[#3b82f6] text-white' : 'hover:bg-white/[0.08] text-[#cbd5e1]',
            ]"
            title="双页无缝拼页"
            aria-label="双页模式"
            @click.stop="mode = 'double'"
          >
            <Columns2 class="w-3 h-3" aria-hidden="true" />
            <span v-if="!isFloating">双页</span>
          </button>
          <button
            type="button"
            class="inline-flex items-center gap-1 transition-colors whitespace-nowrap"
            :class="[
              isFloating ? 'px-1.5' : 'px-2',
              mode === 'webtoon' ? 'bg-[#3b82f6] text-white' : 'hover:bg-white/[0.08] text-[#cbd5e1]',
            ]"
            title="滚动阅读"
            aria-label="滚动模式"
            @click.stop="mode = 'webtoon'; jumpToPage(currentPage)"
          >
            <ScrollText class="w-3 h-3" aria-hidden="true" />
            <span v-if="!isFloating">滚动</span>
          </button>
        </div>

        <!-- Zoom (Webtoon) or Fit Height/Width -->
        <div
          v-if="mode === 'webtoon'"
          class="inline-flex items-center rounded border border-white/[0.12] bg-[#0a0c10] overflow-hidden h-6"
          title="页面宽度缩放（Ctrl + 滚轮）"
        >
          <button
            type="button"
            aria-label="缩小页面"
            class="px-1 h-full hover:bg-white/[0.08] text-[#cbd5e1] disabled:opacity-35 transition-colors"
            :disabled="webtoonZoom <= MIN_ZOOM"
            @click.stop="zoomOut"
          >
            <Minus class="w-3 h-3" aria-hidden="true" />
          </button>
          <button
            type="button"
            class="px-1 h-full ds-num text-[10px] text-[#e2e8f0] hover:bg-white/[0.08] min-w-[34px] text-center"
            @click.stop="resetZoom"
          >
            {{ webtoonZoom }}%
          </button>
          <button
            type="button"
            aria-label="放大页面"
            class="px-1 h-full hover:bg-white/[0.08] text-[#cbd5e1] disabled:opacity-35 transition-colors"
            :disabled="webtoonZoom >= MAX_ZOOM"
            @click.stop="zoomIn"
          >
            <Plus class="w-3 h-3" aria-hidden="true" />
          </button>
        </div>

        <button
          v-else
          type="button"
          class="h-6 rounded border transition-colors inline-flex items-center gap-1 whitespace-nowrap"
          :class="[
            isFloating ? 'px-1.5' : 'px-2',
            fitWidth
              ? 'border-[#3b82f6]/60 bg-[#3b82f6]/18 text-[#93c5fd]'
              : 'border-white/[0.12] text-[#cbd5e1] hover:bg-white/[0.08]',
          ]"
          :title="fitWidth ? '适应宽（点击切换适应高）' : '适应高（点击切换适应宽）'"
          :aria-label="fitWidth ? '切换为适应高度' : '切换为适应宽度'"
          @click.stop="fitWidth = !fitWidth"
        >
          <Maximize2 class="w-3 h-3" aria-hidden="true" />
          <span v-if="!isFloating">{{ fitWidth ? '适应宽' : '适应高' }}</span>
        </button>

        <span class="ds-num text-[#cbd5e1] px-0.5 whitespace-nowrap">
          {{ totalPages > 0 ? currentPage + 1 : 0 }}/{{ totalPages }}
        </span>
      </div>
    </Teleport>

    <!-- Quiet Hover Pill for Multi-Pane Split View (ZERO extra stacked second bar!) -->
    <div
      v-if="inSplit && !isFloating"
      data-reader-bar
      class="absolute right-2.5 z-20 flex items-center gap-1 px-1.5 h-7 rounded-md bg-[#111318] border border-white/[0.14] shadow-xl text-[11px] transition-[transform,opacity] duration-150"
      :class="[
        autoHideBars && !barsVisible ? 'top-2.5' : 'top-12',
        splitTopHover || barsVisible || showVolumeMenu ? 'opacity-100 translate-y-0' : 'opacity-0 -translate-y-2 pointer-events-none',
      ]"
    >
      <div v-if="hasMultiVolumes" class="relative">
        <button
          type="button"
          class="inline-flex items-center gap-1 px-1.5 h-5 rounded hover:bg-white/[0.1] text-[#e2e8f0] transition-colors"
          title="选择分卷"
          @click.stop="showVolumeMenu = !showVolumeMenu"
        >
          <List class="w-3 h-3 text-[#7db4ff]" aria-hidden="true" />
          <span class="ds-num text-[10px]">{{ currentVolumeIndex + 1 }}/{{ volumes.length }}</span>
        </button>
        <div v-if="showVolumeMenu" class="fixed inset-0 z-10" @click.stop="showVolumeMenu = false" />
        <div
          v-if="showVolumeMenu"
          class="absolute right-0 top-full mt-1.5 z-40 w-64 max-h-72 overflow-y-auto rounded-lg border border-white/[0.14] bg-[#161921] shadow-2xl p-1 space-y-0.5"
          style="overscroll-behavior: contain"
        >
          <button
            v-for="v in volumes"
            :key="v.index"
            type="button"
            class="w-full px-2 py-1.5 rounded text-left text-xs flex items-center justify-between gap-2 transition-colors"
            :class="v.index === currentVolumeIndex ? 'bg-[#3b82f6]/20 text-[#93c5fd]' : 'text-[#e2e8f0] hover:bg-white/[0.07]'"
            @click.stop="jumpToVolume(v.index)"
          >
            <span class="truncate">{{ v.index + 1 }}. {{ v.name }}</span>
            <span class="text-[10px] ds-num text-[#94a3b8] shrink-0">{{ v.page_count }}页</span>
          </button>
        </div>
      </div>

      <button
        type="button"
        class="p-1 rounded transition-colors"
        :class="mode === 'single' ? 'bg-[#3b82f6] text-white' : 'text-[#cbd5e1] hover:bg-white/[0.1]'"
        title="单页"
        aria-label="单页"
        @click.stop="mode = 'single'"
      >
        <Square class="w-3 h-3" aria-hidden="true" />
      </button>
      <button
        type="button"
        class="p-1 rounded transition-colors"
        :class="mode === 'double' ? 'bg-[#3b82f6] text-white' : 'text-[#cbd5e1] hover:bg-white/[0.1]'"
        title="双页"
        aria-label="双页"
        @click.stop="mode = 'double'"
      >
        <Columns2 class="w-3 h-3" aria-hidden="true" />
      </button>
      <button
        type="button"
        class="p-1 rounded transition-colors"
        :class="mode === 'webtoon' ? 'bg-[#3b82f6] text-white' : 'text-[#cbd5e1] hover:bg-white/[0.1]'"
        title="滚动"
        aria-label="滚动"
        @click.stop="mode = 'webtoon'; jumpToPage(currentPage)"
      >
        <ScrollText class="w-3 h-3" aria-hidden="true" />
      </button>

      <span class="h-3.5 w-px bg-white/[0.14] mx-0.5" aria-hidden="true" />

      <button
        type="button"
        class="p-1 rounded text-[#cbd5e1] hover:text-white hover:bg-white/[0.1] transition-colors"
        title="弹出为悬浮小窗"
        aria-label="弹出为悬浮小窗"
        @click.stop="emit('popOut')"
      >
        <PictureInPicture2 class="w-3 h-3" aria-hidden="true" />
      </button>
      <button
        type="button"
        class="p-1 rounded text-[#cbd5e1] hover:text-white hover:bg-white/[0.1] transition-colors"
        title="独显此漫画"
        aria-label="独显此漫画"
        @click.stop="emit('expandOnly')"
      >
        <Maximize2 class="w-3 h-3" aria-hidden="true" />
      </button>
    </div>

    <!-- Empty state -->
    <div v-if="totalPages === 0" class="flex-1 flex items-center justify-center text-[#94a3b8] text-sm">
      该漫画资源中未发现可读取的图片页面
    </div>

    <!-- Webtoon Vertical Scroll -->
    <div
      v-else-if="mode === 'webtoon'"
      ref="webtoonContainer"
      class="flex-1 overflow-auto flex flex-col items-center py-2 gap-1 bg-[#090a0d]"
      @scroll.passive="handleWebtoonScroll"
      @wheel="handleWebtoonWheel"
    >
      <template v-for="p in manifest.pages" :key="p.index">
        <div
          v-if="volumeStartMap.has(p.index)"
          :style="webtoonContentStyle"
          class="py-1.5 px-3.5 my-1 rounded-md bg-[#111318] border border-white/[0.08] text-xs text-[#cbd5e1] flex items-center justify-between gap-2"
        >
          <span class="truncate font-medium">
            第 {{ volumeStartMap.get(p.index)!.index + 1 }} 卷 · {{ volumeStartMap.get(p.index)!.name }}
          </span>
          <span class="ds-num text-[11px] text-[#94a3b8] shrink-0">
            {{ volumeStartMap.get(p.index)!.page_count }} 页
          </span>
        </div>
        <img
          :data-page="p.index"
          :src="comicPageUrl(manifest.item_id, p.index)"
          :alt="p.name"
          loading="lazy"
          decoding="async"
          :style="webtoonContentStyle"
          class="h-auto block select-none"
        />
      </template>
    </div>

    <!-- Zero-Flicker Double-Buffered Canvas (0ms swap, 0px black seam, NO opacity-0!) -->
    <div
      v-else
      ref="canvasEl"
      class="flex-1 relative min-h-0 flex justify-center cursor-pointer group/canvas p-0 bg-[#090a0d]"
      :class="fitWidth ? 'overflow-y-auto items-start' : 'overflow-hidden items-center'"
      @click="handleCanvasClick"
      @wheel="handleWheel"
    >
      <div
        class="flex flex-nowrap items-center justify-center gap-0 max-w-full"
        :class="fitWidth ? 'w-full' : 'h-full'"
      >
        <img
          v-for="idx in displayedIndices"
          :key="`${manifest.item_id}:${idx}`"
          :src="comicPageUrl(manifest.item_id, idx)"
          :alt="manifest.pages[idx]?.name"
          draggable="false"
          decoding="sync"
          :style="displayedIndices.length >= 2 ? multiPageStyles[idx] : undefined"
          class="block shrink-0 select-none"
          :class="
            displayedIndices.length === 1
              ? fitWidth
                ? 'max-w-6xl w-full h-auto object-contain'
                : 'h-full w-auto max-w-full max-h-full object-contain'
              : 'object-contain'
          "
        />
      </div>

      <!-- Subtle non-blocking cold-load indicator (never blanks previous page) -->
      <div
        v-if="isColdLoading"
        class="pointer-events-none absolute right-3 bottom-3 px-2 py-1 rounded bg-[#111318] border border-white/[0.12] text-[10px] text-[#cbd5e1] ds-num"
      >
        加载中…
      </div>

      <!-- Quiet edge nav arrows (only subtle on canvas hover, hidden in narrow floating windows) -->
      <button
        v-if="!isFloating"
        type="button"
        aria-label="上一页"
        class="absolute left-2.5 top-1/2 -translate-y-1/2 p-1.5 rounded-full bg-[#111318]/90 hover:bg-[#1a1e28] border border-white/[0.12] text-[#e2e8f0] opacity-0 group-hover/canvas:opacity-75 hover:!opacity-100 transition-opacity"
        title="上一页"
        @click.stop="goPrev"
      >
        <ChevronLeft class="w-4 h-4" aria-hidden="true" />
      </button>
      <button
        v-if="!isFloating"
        type="button"
        aria-label="下一页"
        class="absolute right-2.5 top-1/2 -translate-y-1/2 p-1.5 rounded-full bg-[#111318]/90 hover:bg-[#1a1e28] border border-white/[0.12] text-[#e2e8f0] opacity-0 group-hover/canvas:opacity-75 hover:!opacity-100 transition-opacity"
        title="下一页"
        @click.stop="goNext"
      >
        <ChevronRight class="w-4 h-4" aria-hidden="true" />
      </button>
    </div>

    <!-- Solid Matte Bottom Scrubber (auto-hides cleanly to 0px!) -->
    <footer
      v-if="totalPages > 1"
      data-reader-bar
      class="h-7 px-3 bg-[#111318] border-t border-white/[0.1] flex items-center gap-2.5 shrink-0 text-[11px] z-20 transition-transform duration-150 ease-out"
      :class="[
        autoHideBars || isFloating ? 'absolute bottom-0 inset-x-0' : 'relative',
        (autoHideBars || isFloating) && !footerVisible ? 'translate-y-full pointer-events-none' : 'translate-y-0',
      ]"
    >
      <span
        v-if="inSplit && !isFloating"
        class="text-[#e2e8f0] font-medium truncate max-w-[160px]"
        :title="manifest.title"
      >
        {{ manifest.title }}
      </span>
      <span
        v-else-if="hasMultiVolumes && currentVolume"
        class="ds-num text-[#93c5fd] truncate max-w-[220px]"
        :title="currentVolume.name"
      >
        第{{ currentVolumeIndex + 1 }}卷 ({{ currentVolumeLocalPage + 1 }}/{{ currentVolume.page_count }})
      </span>
      <input
        type="range"
        aria-label="阅读进度"
        min="0"
        :max="totalPages - 1"
        :value="currentPage"
        class="flex-1 h-1 accent-[#3b82f6] cursor-pointer"
        @input="jumpToPage(Number(($event.target as HTMLInputElement).value))"
      />
      <span class="ds-num text-[#e2e8f0] w-14 text-right">
        {{ currentPage + 1 }}/{{ totalPages }}
      </span>
    </footer>
  </div>
</template>
