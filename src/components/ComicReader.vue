<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  ArrowLeftRight,
  ChevronLeft,
  ChevronRight,
  Columns2,
  Maximize2,
  ScrollText,
  Square,
  X,
} from 'lucide-vue-next'
import type { ComicManifest, ComicProgress, ComicReadMode } from '../types'
import { comicPageUrl, computeSpreadIndices, stepPage } from '../utils/reader'

const props = defineProps<{
  manifest: ComicManifest
  initialProgress?: ComicProgress | null
}>()

const emit = defineEmits<{
  close: []
  saveProgress: [progress: ComicProgress]
}>()

const totalPages = computed(() => props.manifest.pages.length)
const currentPage = ref(
  Math.max(0, Math.min(props.initialProgress?.page ?? 0, Math.max(0, props.manifest.pages.length - 1))),
)
const mode = ref<ComicReadMode>(props.initialProgress?.mode ?? 'single')
const rtl = ref<boolean>(props.initialProgress?.rtl ?? true)
const fitWidth = ref<boolean>(false)
const webtoonContainer = ref<HTMLElement | null>(null)

const spreadIndices = computed(() =>
  computeSpreadIndices(currentPage.value, totalPages.value, mode.value, rtl.value),
)

let saveTimer: ReturnType<typeof setTimeout> | null = null
let wheelLock = 0

function scheduleSave() {
  if (saveTimer) clearTimeout(saveTimer)
  saveTimer = setTimeout(() => {
    emit('saveProgress', {
      page: currentPage.value,
      total: totalPages.value,
      mode: mode.value,
      rtl: rtl.value,
    })
  }, 400)
}

function flushSave() {
  if (saveTimer) {
    clearTimeout(saveTimer)
    saveTimer = null
  }
  emit('saveProgress', {
    page: currentPage.value,
    total: totalPages.value,
    mode: mode.value,
    rtl: rtl.value,
  })
}

watch([currentPage, mode, rtl], () => {
  scheduleSave()
  preloadAhead()
})

function preloadAhead() {
  if (mode.value === 'webtoon') return
  for (let offset = 1; offset <= 3; offset++) {
    const idx = currentPage.value + offset
    if (idx < totalPages.value) {
      const img = new Image()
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

function goLeftSide() {
  if (rtl.value) goNext()
  else goPrev()
}

function goRightSide() {
  if (rtl.value) goPrev()
  else goNext()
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
  if (relX < 0.35) goLeftSide()
  else if (relX > 0.65) goRightSide()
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

function handleWebtoonScroll() {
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
  if (e.key === 'Escape') {
    handleClose()
    return
  }
  if (mode.value === 'webtoon') return
  if (e.key === 'ArrowRight') {
    e.preventDefault()
    goRightSide()
  } else if (e.key === 'ArrowLeft') {
    e.preventDefault()
    goLeftSide()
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

function handleClose() {
  flushSave()
  emit('close')
}

onMounted(() => {
  window.addEventListener('keydown', handleKeydown)
  preloadAhead()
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
  <div class="fixed inset-0 z-50 bg-[#0d0e11] text-[#edeff3] flex flex-col select-none">
    <!-- Top Bar -->
    <header class="h-12 px-4 bg-[#14161a]/95 border-b border-white/[0.08] flex items-center gap-3 shrink-0">
      <div class="min-w-0 flex items-center gap-2">
        <span class="text-sm font-medium truncate max-w-md">{{ manifest.title }}</span>
        <span
          v-if="manifest.is_archive"
          class="text-[10px] px-1.5 py-0.5 rounded bg-white/[0.07] text-[#989fab] shrink-0"
        >
          免解压直读
        </span>
      </div>

      <div class="ml-auto flex items-center gap-2 text-xs">
        <!-- Mode Switch -->
        <div class="flex rounded-md border border-white/[0.12] overflow-hidden">
          <button
            class="px-2 py-1 inline-flex items-center gap-1 transition"
            :class="mode === 'single' ? 'bg-[#4c8bf5] text-white' : 'hover:bg-white/[0.07] text-[#989fab]'"
            title="单页模式"
            @click="mode = 'single'"
          >
            <Square class="w-3.5 h-3.5" />
            单页
          </button>
          <button
            class="px-2 py-1 inline-flex items-center gap-1 transition"
            :class="mode === 'double' ? 'bg-[#4c8bf5] text-white' : 'hover:bg-white/[0.07] text-[#989fab]'"
            title="双页模式"
            @click="mode = 'double'"
          >
            <Columns2 class="w-3.5 h-3.5" />
            双页
          </button>
          <button
            class="px-2 py-1 inline-flex items-center gap-1 transition"
            :class="mode === 'webtoon' ? 'bg-[#4c8bf5] text-white' : 'hover:bg-white/[0.07] text-[#989fab]'"
            title="条漫垂直滚动"
            @click="mode = 'webtoon'; jumpToPage(currentPage)"
          >
            <ScrollText class="w-3.5 h-3.5" />
            条漫
          </button>
        </div>

        <button
          v-if="mode !== 'webtoon'"
          class="px-2 py-1 rounded-md border transition inline-flex items-center gap-1"
          :class="
            rtl
              ? 'border-[#4c8bf5]/60 bg-[#4c8bf5]/15 text-[#7cb0ff]'
              : 'border-white/[0.12] text-[#989fab] hover:bg-white/[0.07]'
          "
          title="切换阅读方向（日漫 RTL / 常规 LTR）"
          @click="rtl = !rtl"
        >
          <ArrowLeftRight class="w-3.5 h-3.5" />
          {{ rtl ? '日漫 RTL' : '常规 LTR' }}
        </button>

        <button
          v-if="mode !== 'webtoon'"
          class="px-2 py-1 rounded-md border transition inline-flex items-center gap-1"
          :class="
            fitWidth
              ? 'border-[#4c8bf5]/60 bg-[#4c8bf5]/15 text-[#7cb0ff]'
              : 'border-white/[0.12] text-[#989fab] hover:bg-white/[0.07]'
          "
          title="切换适应高度/适应宽度"
          @click="fitWidth = !fitWidth"
        >
          <Maximize2 class="w-3.5 h-3.5" />
          {{ fitWidth ? '适应宽' : '适应高' }}
        </button>

        <span class="font-mono text-[#989fab] px-2">
          {{ totalPages > 0 ? currentPage + 1 : 0 }} / {{ totalPages }}
        </span>

        <button
          class="p-1.5 rounded-md hover:bg-white/[0.08] text-[#989fab] hover:text-white"
          title="关闭阅读器 (Esc)"
          @click="handleClose"
        >
          <X class="w-4 h-4" />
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
      class="flex-1 overflow-y-auto flex flex-col items-center py-4 gap-1 bg-zinc-950"
      @scroll.passive="handleWebtoonScroll"
    >
      <img
        v-for="p in manifest.pages"
        :key="p.index"
        :data-page="p.index"
        :src="comicPageUrl(manifest.item_id, p.index)"
        :alt="p.name"
        loading="lazy"
        class="max-w-3xl w-full h-auto block select-none"
      />
    </div>

    <!-- Single / Double Page Canvas -->
    <div
      v-else
      class="flex-1 relative min-h-0 flex items-center justify-center cursor-pointer"
      :class="fitWidth ? 'overflow-y-auto items-start py-4' : 'overflow-hidden'"
      @click="handleCanvasClick"
      @wheel="handleWheel"
    >
      <div class="flex items-center justify-center gap-1 max-w-full" :class="fitWidth ? 'w-full px-6' : 'h-full px-10'">
        <img
          v-for="idx in spreadIndices"
          :key="idx"
          :src="comicPageUrl(manifest.item_id, idx)"
          :alt="manifest.pages[idx]?.name"
          draggable="false"
          :class="
            fitWidth
              ? mode === 'double' && spreadIndices.length === 2
                ? 'w-1/2 h-auto object-contain'
                : 'max-w-5xl w-full h-auto object-contain'
              : mode === 'double' && spreadIndices.length === 2
                ? 'max-h-full max-w-[49vw] object-contain'
                : 'max-h-full max-w-full object-contain'
          "
        />
      </div>

      <!-- Subtle Prev/Next Buttons -->
      <button
        class="absolute left-2 top-1/2 -translate-y-1/2 p-2 rounded-full bg-black/40 hover:bg-black/70 text-zinc-200 transition"
        :title="rtl ? '下一页' : '上一页'"
        @click.stop="goLeftSide"
      >
        <ChevronLeft class="w-5 h-5" />
      </button>
      <button
        class="absolute right-2 top-1/2 -translate-y-1/2 p-2 rounded-full bg-black/40 hover:bg-black/70 text-zinc-200 transition"
        :title="rtl ? '上一页' : '下一页'"
        @click.stop="goRightSide"
      >
        <ChevronRight class="w-5 h-5" />
      </button>
    </div>

    <!-- Bottom Progress Bar -->
    <footer
      v-if="totalPages > 1"
      class="h-10 px-4 bg-[#14161a]/95 border-t border-white/[0.08] flex items-center gap-3 shrink-0 text-xs"
    >
      <span class="font-mono text-[#989fab] truncate max-w-[200px]">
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
      <span class="font-mono text-[#989fab] w-16 text-right">
        {{ currentPage + 1 }} / {{ totalPages }}
      </span>
    </footer>
  </div>
</template>
