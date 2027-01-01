<script setup lang="ts">
import { ChevronLeft, ChevronRight } from 'lucide-vue-next'
import { computed, ref, watch } from 'vue'
import type { CircleGroup } from '../utils/format'

const props = defineProps<{
  group: CircleGroup
  unitLabel: string
  visibleCols: number
}>()

const emit = defineEmits<{
  filterTag: [rawTag: string]
}>()

const stripEl = ref<HTMLElement | null>(null)
const scrollLeftVal = ref(0)
const atEndByScroll = ref(false)

// 纯数学判断是否溢出，完全消除 100+ 行同时挂载时的 ResizeObserver 与强制回流
const hasOverflow = computed(() => props.group.items.length > props.visibleCols)
const canScrollLeft = computed(() => hasOverflow.value && scrollLeftVal.value > 2)
const canScrollRight = computed(() => hasOverflow.value && !atEndByScroll.value)

watch(
  () => [props.group.items.length, props.visibleCols],
  () => {
    atEndByScroll.value = false
    if (!hasOverflow.value) {
      scrollLeftVal.value = 0
    }
  },
)

function syncScrollState() {
  const el = stripEl.value
  if (!el || !hasOverflow.value) {
    scrollLeftVal.value = 0
    atEndByScroll.value = true
    return
  }
  scrollLeftVal.value = el.scrollLeft
  atEndByScroll.value = el.scrollLeft + el.clientWidth >= el.scrollWidth - 2
}

function scrollByStep(direction: -1 | 1) {
  const el = stripEl.value
  if (!el) return
  const step = Math.max(260, el.clientWidth * 0.72)
  el.scrollBy({ left: direction * step, behavior: 'smooth' })
}

function onRowWheel(e: WheelEvent) {
  if (!hasOverflow.value) return
  const el = stripEl.value
  if (!el) return
  // 原生横滚或 Shift+滚轮直接放行
  if (Math.abs(e.deltaX) > Math.abs(e.deltaY) || e.shiftKey) return
  const atStart = el.scrollLeft <= 1
  const atEnd = el.scrollLeft + el.clientWidth >= el.scrollWidth - 1
  if ((e.deltaY > 0 && atEnd) || (e.deltaY < 0 && atStart)) {
    return
  }
  e.preventDefault()
  el.scrollLeft += e.deltaY * 1.2
  syncScrollState()
}
</script>

<template>
  <section class="flex flex-col gap-1.5">
    <div class="flex items-center gap-2 min-w-0">
      <button
        v-if="group.filterTag"
        type="button"
        class="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full border border-sky-500/25 bg-sky-500/10 text-sky-700 dark:text-sky-300 hover:bg-sky-500/18 text-xs font-semibold transition shrink-0 max-w-[320px]"
        :title="`点击仅筛选「${group.label}」`"
        @click="emit('filterTag', group.filterTag)"
      >
        <span class="w-1.5 h-1.5 rounded-full bg-sky-400 shrink-0" />
        <span class="truncate">{{ group.label }}</span>
      </button>
      <span
        v-else
        class="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full border border-ds-hairline bg-ds-inset text-ds-muted text-xs font-medium shrink-0"
      >
        {{ group.label }}
      </span>
      <span class="text-[11px] font-mono text-ds-muted shrink-0">
        {{ group.items.length }} {{ unitLabel }}
      </span>
      <span class="flex-1 h-px bg-ds-hairline/75 min-w-[16px]" />
    </div>

    <div class="relative group/row">
      <div
        v-if="canScrollLeft"
        class="pointer-events-none absolute inset-y-0 left-0 w-12 bg-gradient-to-r from-ds-canvas via-ds-canvas/75 to-transparent z-[4]"
      />
      <div
        v-if="canScrollRight"
        class="pointer-events-none absolute inset-y-0 right-0 w-12 bg-gradient-to-l from-ds-canvas via-ds-canvas/75 to-transparent z-[4]"
      />

      <button
        v-if="canScrollLeft"
        type="button"
        class="absolute left-2 top-1/2 -translate-y-1/2 z-[5] w-8 h-8 rounded-full border border-ds-subtle bg-ds-surface/90 hover:bg-ds-surface text-ds-primary shadow-md backdrop-blur-sm flex items-center justify-center opacity-55 group-hover/row:opacity-95 hover:!opacity-100 hover:scale-105 transition"
        title="向左滚动"
        aria-label="向左滚动"
        @click.stop="scrollByStep(-1)"
      >
        <ChevronLeft class="w-4 h-4" />
      </button>

      <button
        v-if="canScrollRight"
        type="button"
        class="absolute right-2 top-1/2 -translate-y-1/2 z-[5] w-8 h-8 rounded-full border border-ds-subtle bg-ds-surface/90 hover:bg-ds-surface text-ds-primary shadow-md backdrop-blur-sm flex items-center justify-center opacity-55 group-hover/row:opacity-95 hover:!opacity-100 hover:scale-105 transition"
        title="向右滚动（也可在此行直接滚轮横向滑动）"
        aria-label="向右滚动"
        @click.stop="scrollByStep(1)"
      >
        <ChevronRight class="w-4 h-4" />
      </button>

      <div
        ref="stripEl"
        class="ds-shelf-strip py-0.5 ds-row-scroll"
        @scroll.passive="syncScrollState"
        @wheel="onRowWheel"
      >
        <slot />
      </div>
    </div>
  </section>
</template>
