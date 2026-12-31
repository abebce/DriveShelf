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

const props = defineProps<{
  manifest: ComicManifest
  initialProgress?: ComicProgress | null
  jumpSeq?: number
  active: boolean
  inSplit?: boolean
  controlsTarget?: HTMLElement | null
}>()

const emit = defineEmits<{
  saveProgress: [progress: ComicProgress]
  minimize: []
  expandOnly: []
}>()

const totalPages = computed(() => props.manifest.pages.length)
const volumes = computed(() => props.manifest.volumes ?? [])
const hasMultiVolumes = computed(() => volumes.value.length > 1)
const showVolumeMenu = ref(false)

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

const spreadIndices = computed(() =>
  computeSpreadIndices(currentPage.value, totalPages.value, mode.value, false),
)

// Track loaded page indices so images fade in cleanly instead of popping/stretching from a tiny box
const loadedPages = ref<Set<number>>(new Set())
const useInlineControls = computed(() => !props.inSplit && Boolean(props.controlsTarget))

function markPageLoaded(idx: number) {
  if (loadedPages.value.has(idx)) return
  const next = new Set(loadedPages.value)
  next.add(idx)
  loadedPages.value = next
}

function isPageLoaded(idx: number): boolean {
  return loadedPages.value.has(idx)
}

function syncLoadedFromImg(idx: number, el: HTMLImageElement | null) {
  if (el && el.complete && el.naturalWidth > 0) {
    markPageLoaded(idx)
  }
}

watch(
  () => props.manifest.item_id,
  () => {
    loadedPages.value = new Set()
  },
)

let saveTimer: ReturnType<typeof setTimeout> | null = null
let wheelLock = 0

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

watch([currentPage, mode], () => {
  scheduleSave()
  if (props.active) preloadAhead()
})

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
      preloadAhead()
    }
  },
)

function preloadAhead() {
  if (mode.value === 'webtoon') return
  const offsets = [1, 2, 3, 4, -1, -2]
  for (const offset of offsets) {
    const idx = currentPage.value + offset
    if (idx >= 0 && idx < totalPages.value) {
      const img = new Image()
      img.onload = () => markPageLoaded(idx)
      img.src = comicPageUrl(props.manifest.item_id, idx)
    }
  }
}

function goNext() {
  currentPage.value = stepPage(currentPage.value, totalPages.value, 1, mode.value)
}

function goPrev() {
  currentPage.value = stepPage(currentPage.value, totalPages.value, -1, mode.value)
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
  else if (relX > 0.65) goNext()
  else goNext()
}

function handleWheel(e: WheelEvent) {
  if (mode.value === 'webtoon') return
  if (fitWidth.value) return
  const now = Date.now()
  if (now - wheelLock < 140) return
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
    goNext()
  } else if (e.key === 'ArrowLeft') {
    e.preventDefault()
    goPrev()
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
  if (props.active) preloadAhead()
  if (mode.value === 'webtoon' && currentPage.value > 0) {
    jumpToPage(currentPage.value)
  }
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', handleKeydown)
  flushSave()
})
</script>

<template>
  <div class="flex-1 min-h-0 flex flex-col">
    <!-- Inline Controls Teleported into Single Top Bar (reclaims full 36px vertical reading area!) -->
    <Teleport v-if="useInlineControls && controlsTarget" :to="controlsTarget">
      <div class="flex items-center gap-1.5 text-[11px] shrink-0">
        <!-- Multi-Volume Exact Jump Selector -->
        <div v-if="hasMultiVolumes" class="relative shrink-0">
          <button
            type="button"
            class="inline-flex items-center gap-1 text-[11px] px-2 h-7 rounded-md border border-white/[0.12] bg-white/[0.05] hover:bg-white/[0.11] text-[#dce2ee] transition max-w-[140px]"
            title="选择分卷直接跳转阅读"
            @click="showVolumeMenu = !showVolumeMenu"
          >
            <List class="w-3 h-3 text-[#7cb0ff] shrink-0" />
            <span class="truncate">{{ currentVolumeIndex + 1 }}/{{ volumes.length }} 卷</span>
            <ChevronDown class="w-3 h-3 opacity-70 shrink-0" />
          </button>

          <div v-if="showVolumeMenu" class="fixed inset-0 z-10" @click="showVolumeMenu = false" />

          <div
            v-if="showVolumeMenu"
            class="absolute right-0 top-full mt-1.5 z-40 w-72 max-h-80 overflow-y-auto rounded-xl border border-white/[0.12] bg-[#1a1d23] shadow-2xl p-1.5 space-y-0.5"
          >
            <div class="px-2.5 py-1.5 text-[11px] text-[#8d96a5] border-b border-white/[0.07] mb-1">
              选择分卷直接跳转（共 {{ volumes.length }} 卷 · {{ totalPages }} 页）
            </div>
            <button
              v-for="v in volumes"
              :key="v.index"
              type="button"
              class="w-full px-2.5 py-2 rounded-lg text-left text-xs flex items-center justify-between gap-2 transition"
              :class="
                v.index === currentVolumeIndex
                  ? 'bg-[#4c8bf5]/20 text-[#9dc4ff] font-medium'
                  : 'text-[#d0d5df] hover:bg-white/[0.07]'
              "
              @click="jumpToVolume(v.index)"
            >
              <span class="truncate flex-1 min-w-0">
                <span class="font-mono opacity-65 mr-1.5">{{ v.index + 1 }}.</span>{{ v.name }}
              </span>
              <span class="text-[10px] font-mono text-[#8d96a5] shrink-0">{{ v.page_count }} 页</span>
            </button>
          </div>
        </div>

        <div class="flex rounded-md border border-white/[0.12] overflow-hidden h-7">
          <button
            class="px-2 inline-flex items-center gap-1 transition whitespace-nowrap"
            :class="mode === 'single' ? 'bg-[#4c8bf5] text-white' : 'hover:bg-white/[0.07] text-[#a7b0be]'"
            title="单页模式"
            @click="mode = 'single'"
          >
            <Square class="w-3 h-3" />
            <span>单页</span>
          </button>
          <button
            class="px-2 inline-flex items-center gap-1 transition whitespace-nowrap"
            :class="mode === 'double' ? 'bg-[#4c8bf5] text-white' : 'hover:bg-white/[0.07] text-[#a7b0be]'"
            title="双页模式"
            @click="mode = 'double'"
          >
            <Columns2 class="w-3 h-3" />
            <span>双页</span>
          </button>
          <button
            class="px-2 inline-flex items-center gap-1 transition whitespace-nowrap"
            :class="mode === 'webtoon' ? 'bg-[#4c8bf5] text-white' : 'hover:bg-white/[0.07] text-[#a7b0be]'"
            title="滚动模式（垂直连续阅读，支持缩放）"
            @click="mode = 'webtoon'; jumpToPage(currentPage)"
          >
            <ScrollText class="w-3 h-3" />
            <span>滚动</span>
          </button>
        </div>

        <div
          v-if="mode === 'webtoon'"
          class="flex items-center rounded-md border border-white/[0.12] overflow-hidden h-7"
          title="调整页面宽度缩放（也支持 Ctrl + 滚轮）"
        >
          <button
            type="button"
            class="px-1.5 h-full hover:bg-white/[0.08] text-[#989fab] hover:text-white disabled:opacity-35 transition"
            :disabled="webtoonZoom <= MIN_ZOOM"
            title="缩小 (Ctrl -)"
            @click="zoomOut"
          >
            <Minus class="w-3 h-3" />
          </button>
          <button
            type="button"
            class="px-1.5 h-full font-mono text-[10px] text-[#dce2ee] hover:bg-white/[0.08] min-w-[38px] text-center transition"
            title="点击重置为 100% (Ctrl 0)"
            @click="resetZoom"
          >
            {{ webtoonZoom }}%
          </button>
          <button
            type="button"
            class="px-1.5 h-full hover:bg-white/[0.08] text-[#989fab] hover:text-white disabled:opacity-35 transition"
            :disabled="webtoonZoom >= MAX_ZOOM"
            title="放大 (Ctrl +)"
            @click="zoomIn"
          >
            <Plus class="w-3 h-3" />
          </button>
        </div>

        <button
          v-else
          class="px-2 h-7 rounded-md border transition inline-flex items-center gap-1 whitespace-nowrap"
          :class="
            fitWidth
              ? 'border-[#4c8bf5]/60 bg-[#4c8bf5]/15 text-[#7cb0ff]'
              : 'border-white/[0.12] text-[#a7b0be] hover:bg-white/[0.07]'
          "
          :title="fitWidth ? '当前：适应宽度（点击切换适应高度）' : '当前：适应高度（点击切换适应宽度）'"
          @click="fitWidth = !fitWidth"
        >
          <Maximize2 class="w-3 h-3" />
          <span>{{ fitWidth ? '适应宽' : '适应高' }}</span>
        </button>

        <span class="font-mono text-[#989fab] px-0.5 whitespace-nowrap tabular-nums">
          {{ totalPages > 0 ? currentPage + 1 : 0 }}/{{ totalPages }}
        </span>
      </div>
    </Teleport>

    <!-- Slim Per-Pane Controls Bar (ONLY shown in Split View!) -->
    <header
      v-if="inSplit"
      class="h-8 px-2.5 bg-[#14161a]/95 border-b border-white/[0.08] flex items-center gap-2 shrink-0 relative z-20 min-w-0"
    >
      <div class="min-w-0 flex-1 flex items-center gap-1.5">
        <!-- Subtle active-pane focus indicator dot -->
        <span
          class="w-1.5 h-1.5 rounded-full shrink-0 transition"
          :class="active ? 'bg-sky-400' : 'bg-white/25'"
          :title="active ? '当前键盘控制此侧' : '点击此侧切换键盘控制'"
        />

        <!-- Multi-Volume Exact Jump Selector -->
        <div v-if="hasMultiVolumes" class="relative shrink-0">
          <button
            type="button"
            class="inline-flex items-center gap-1 text-[11px] px-2 py-0.5 rounded-md border border-white/[0.12] bg-white/[0.05] hover:bg-white/[0.11] text-[#dce2ee] transition max-w-[140px]"
            title="选择分卷直接跳转阅读"
            @click="showVolumeMenu = !showVolumeMenu"
          >
            <List class="w-3 h-3 text-[#7cb0ff] shrink-0" />
            <span class="truncate">{{ currentVolumeIndex + 1 }}/{{ volumes.length }} 卷</span>
            <ChevronDown class="w-3 h-3 opacity-70 shrink-0" />
          </button>

          <div v-if="showVolumeMenu" class="fixed inset-0 z-10" @click="showVolumeMenu = false" />

          <div
            v-if="showVolumeMenu"
            class="absolute left-0 top-full mt-1.5 z-20 w-72 max-h-80 overflow-y-auto rounded-xl border border-white/[0.12] bg-[#1a1d23] shadow-2xl p-1.5 space-y-0.5"
          >
            <div class="px-2.5 py-1.5 text-[11px] text-[#8d96a5] border-b border-white/[0.07] mb-1">
              选择分卷直接跳转（共 {{ volumes.length }} 卷 · {{ totalPages }} 页）
            </div>
            <button
              v-for="v in volumes"
              :key="v.index"
              type="button"
              class="w-full px-2.5 py-2 rounded-lg text-left text-xs flex items-center justify-between gap-2 transition"
              :class="
                v.index === currentVolumeIndex
                  ? 'bg-[#4c8bf5]/20 text-[#9dc4ff] font-medium'
                  : 'text-[#d0d5df] hover:bg-white/[0.07]'
              "
              @click="jumpToVolume(v.index)"
            >
              <span class="truncate flex-1 min-w-0">
                <span class="font-mono opacity-65 mr-1.5">{{ v.index + 1 }}.</span>{{ v.name }}
              </span>
              <span class="text-[10px] font-mono text-[#8d96a5] shrink-0">{{ v.page_count }} 页</span>
            </button>
          </div>
        </div>
      </div>

      <div class="ml-auto flex items-center gap-1.5 text-[11px] shrink-0">
        <div class="flex rounded-md border border-white/[0.12] overflow-hidden">
          <button
            class="px-1.5 py-0.5 inline-flex items-center gap-1 transition whitespace-nowrap"
            :class="mode === 'single' ? 'bg-[#4c8bf5] text-white' : 'hover:bg-white/[0.07] text-[#989fab]'"
            title="单页模式"
            @click="mode = 'single'"
          >
            <Square class="w-3 h-3" />
          </button>
          <button
            class="px-1.5 py-0.5 inline-flex items-center gap-1 transition whitespace-nowrap"
            :class="mode === 'double' ? 'bg-[#4c8bf5] text-white' : 'hover:bg-white/[0.07] text-[#989fab]'"
            title="双页模式"
            @click="mode = 'double'"
          >
            <Columns2 class="w-3 h-3" />
          </button>
          <button
            class="px-1.5 py-0.5 inline-flex items-center gap-1 transition whitespace-nowrap"
            :class="mode === 'webtoon' ? 'bg-[#4c8bf5] text-white' : 'hover:bg-white/[0.07] text-[#989fab]'"
            title="滚动模式（垂直连续阅读，支持缩放）"
            @click="mode = 'webtoon'; jumpToPage(currentPage)"
          >
            <ScrollText class="w-3 h-3" />
          </button>
        </div>

        <div
          v-if="mode === 'webtoon'"
          class="flex items-center rounded-md border border-white/[0.12] overflow-hidden"
          title="调整页面宽度缩放（也支持 Ctrl + 滚轮）"
        >
          <button
            type="button"
            class="px-1 py-0.5 hover:bg-white/[0.08] text-[#989fab] hover:text-white disabled:opacity-35 transition"
            :disabled="webtoonZoom <= MIN_ZOOM"
            title="缩小 (Ctrl -)"
            @click="zoomOut"
          >
            <Minus class="w-3 h-3" />
          </button>
          <button
            type="button"
            class="px-1.5 py-0.5 font-mono text-[10px] text-[#dce2ee] hover:bg-white/[0.08] min-w-[38px] text-center transition"
            title="点击重置为 100% (Ctrl 0)"
            @click="resetZoom"
          >
            {{ webtoonZoom }}%
          </button>
          <button
            type="button"
            class="px-1 py-0.5 hover:bg-white/[0.08] text-[#989fab] hover:text-white disabled:opacity-35 transition"
            :disabled="webtoonZoom >= MAX_ZOOM"
            title="放大 (Ctrl +)"
            @click="zoomIn"
          >
            <Plus class="w-3 h-3" />
          </button>
        </div>

        <button
          v-else
          class="px-1.5 py-0.5 rounded-md border transition inline-flex items-center gap-1 whitespace-nowrap"
          :class="
            fitWidth
              ? 'border-[#4c8bf5]/60 bg-[#4c8bf5]/15 text-[#7cb0ff]'
              : 'border-white/[0.12] text-[#989fab] hover:bg-white/[0.07]'
          "
          :title="fitWidth ? '当前：适应宽度（点击切换适应高度）' : '当前：适应高度（点击切换适应宽度）'"
          @click="fitWidth = !fitWidth"
        >
          <Maximize2 class="w-3 h-3" />
        </button>

        <span class="font-mono text-[#989fab] px-1 whitespace-nowrap tabular-nums">
          {{ totalPages > 0 ? currentPage + 1 : 0 }}/{{ totalPages }}
        </span>

        <button
          type="button"
          class="p-1 rounded hover:bg-white/[0.1] text-[#8d96a5] hover:text-white transition"
          title="仅展开此漫画"
          @click.stop="emit('expandOnly')"
        >
          <Maximize2 class="w-3 h-3" />
        </button>
      </div>
    </header>

    <!-- Empty state -->
    <div v-if="totalPages === 0" class="flex-1 flex items-center justify-center text-zinc-400 text-sm">
      该漫画资源中未发现可读取的图片页面
    </div>

    <!-- Webtoon Vertical Scroll -->
    <div
      v-else-if="mode === 'webtoon'"
      ref="webtoonContainer"
      class="flex-1 overflow-auto flex flex-col items-center py-2 gap-1 bg-zinc-950"
      @scroll.passive="handleWebtoonScroll"
      @wheel="handleWebtoonWheel"
    >
      <template v-for="p in manifest.pages" :key="p.index">
        <div
          v-if="volumeStartMap.has(p.index)"
          :style="webtoonContentStyle"
          class="py-2 px-4 my-1.5 rounded-lg bg-white/[0.06] border border-white/[0.09] text-xs text-[#b7c0d0] flex items-center justify-between gap-2"
        >
          <span class="truncate font-medium">
            第 {{ volumeStartMap.get(p.index)!.index + 1 }} 卷 · {{ volumeStartMap.get(p.index)!.name }}
          </span>
          <span class="font-mono text-[11px] text-[#8d96a5] shrink-0">
            {{ volumeStartMap.get(p.index)!.page_count }} 页
          </span>
        </div>
        <img
          :ref="(el) => syncLoadedFromImg(p.index, el as HTMLImageElement | null)"
          :data-page="p.index"
          :src="comicPageUrl(manifest.item_id, p.index)"
          :alt="p.name"
          loading="lazy"
          decoding="async"
          :style="webtoonContentStyle"
          class="h-auto block select-none transition-opacity duration-150"
          :class="isPageLoaded(p.index) ? 'opacity-100' : 'opacity-0 min-h-[320px] bg-white/[0.02]'"
          @load="markPageLoaded(p.index)"
        />
      </template>
    </div>

    <!-- Single / Double Page Canvas (edge-to-edge fit height with true book spine!) -->
    <div
      v-else
      class="flex-1 relative min-h-0 flex justify-center cursor-pointer group/canvas"
      :class="fitWidth ? 'overflow-y-auto items-start py-1 px-1' : 'overflow-hidden items-center p-1'"
      @click="handleCanvasClick"
      @wheel="handleWheel"
    >
      <div
        class="flex items-center justify-center max-w-full"
        :class="[
          fitWidth ? 'w-full' : 'w-full h-full',
          spreadIndices.length === 2 ? 'gap-0.5' : '',
        ]"
      >
        <div
          v-for="(idx, pos) in spreadIndices"
          :key="idx"
          class="flex items-center min-w-0"
          :class="[
            fitWidth
              ? spreadIndices.length === 2
                ? 'w-1/2'
                : 'w-full justify-center'
              : spreadIndices.length === 2
                ? 'flex-1 h-full'
                : 'w-full h-full justify-center',
            spreadIndices.length === 2 ? (pos === 0 ? 'justify-end' : 'justify-start') : '',
          ]"
        >
          <img
            :ref="(el) => syncLoadedFromImg(idx, el as HTMLImageElement | null)"
            :src="comicPageUrl(manifest.item_id, idx)"
            :alt="manifest.pages[idx]?.name"
            draggable="false"
            decoding="sync"
            class="select-none transition-opacity duration-150"
            :class="[
              isPageLoaded(idx) ? 'opacity-100' : 'opacity-0',
              fitWidth
                ? spreadIndices.length === 2
                  ? 'w-full h-auto object-contain'
                  : 'max-w-6xl w-full h-auto object-contain'
                : spreadIndices.length === 2
                  ? pos === 0
                    ? 'h-full w-auto max-w-full max-h-full object-contain object-right'
                    : 'h-full w-auto max-w-full max-h-full object-contain object-left'
                  : 'h-full w-auto max-w-full max-h-full object-contain',
            ]"
            @load="markPageLoaded(idx)"
          />
        </div>
      </div>

      <button
        class="absolute left-2 top-1/2 -translate-y-1/2 p-2 rounded-full bg-black/45 hover:bg-black/75 text-zinc-200 opacity-30 group-hover/canvas:opacity-90 transition"
        title="上一页"
        @click.stop="goPrev"
      >
        <ChevronLeft class="w-5 h-5" />
      </button>
      <button
        class="absolute right-2 top-1/2 -translate-y-1/2 p-2 rounded-full bg-black/45 hover:bg-black/75 text-zinc-200 opacity-30 group-hover/canvas:opacity-90 transition"
        title="下一页"
        @click.stop="goNext"
      >
        <ChevronRight class="w-5 h-5" />
      </button>
    </div>

    <!-- Slim Bottom Progress Bar -->
    <footer
      v-if="totalPages > 1"
      class="h-8 px-3.5 bg-[#14161a]/95 border-t border-white/[0.08] flex items-center gap-3 shrink-0 text-[11px]"
    >
      <span
        v-if="hasMultiVolumes && currentVolume"
        class="font-mono text-[#7cb0ff] truncate max-w-[260px]"
        :title="currentVolume.name"
      >
        第{{ currentVolumeIndex + 1 }}卷 ({{ currentVolumeLocalPage + 1 }}/{{ currentVolume.page_count }}) · {{ currentVolume.name }}
      </span>
      <span v-else class="font-mono text-[#989fab] truncate max-w-[200px]">
        {{ manifest.pages[currentPage]?.name }}
      </span>
      <input
        type="range"
        min="0"
        :max="totalPages - 1"
        :value="currentPage"
        class="flex-1 accent-[#4c8bf5] cursor-pointer"
        @input="jumpToPage(Number(($event.target as HTMLInputElement).value))"
      />
      <span class="font-mono text-[#989fab] w-16 text-right tabular-nums">
        {{ currentPage + 1 }}/{{ totalPages }}
      </span>
    </footer>
  </div>
</template>
