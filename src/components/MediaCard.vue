<script setup lang="ts">
import { computed } from 'vue'
import { convertFileSrc } from '@tauri-apps/api/core'
import {
  BookOpen,
  BookText,
  Check,
  Clock,
  Film,
  Gamepad2,
  Headphones,
  Layers,
} from 'lucide-vue-next'
import StarRating from './StarRating.vue'
import ClearedStamp from './ClearedStamp.vue'
import type { Item, MediaType } from '../types'
import { getCoverFrameSpec } from '../utils/cover'
import { formatPlayTime, tagDotClass, tagPillClass } from '../utils/format'

const props = defineProps<{
  item: Item
  isDark: boolean
  batchMode: boolean
  batchSelected: boolean
  isSelected: boolean
  isRunning: boolean
  isComicReading: boolean
  coverVersion: number
  coverBroken: boolean
  coverContained: boolean
  showBackdrop: boolean
  progressBadge: string | null
  episodeBadge: string | null
  novelBadge: string | null
  extraClass?: string
}>()

const emit = defineEmits<{
  cardClick: [item: Item]
  cardDblClick: [item: Item]
  comicCoverClick: [item: Item]
  coverLoad: [itemId: string, event: Event]
  coverError: [itemId: string]
  setRating: [itemId: string, rating: number | null]
}>()

function coverAspectClass(type: MediaType): string {
  return getCoverFrameSpec(type).aspectClass
}

function maxCardTags(type: MediaType): number {
  return type === 'game' ? 6 : 2
}

const placeholderIcon = computed(() => {
  switch (props.item.media_type) {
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
})

const isGameCleared = computed(
  () => props.item.media_type === 'game' && Boolean(props.item.is_cleared),
)
</script>

<template>
  <article
    role="button"
    tabindex="0"
    class="group relative rounded-xl overflow-hidden border bg-ds-surface flex flex-col cursor-pointer transition-all duration-150 hover:-translate-y-0.5 hover:shadow-lg hover:shadow-black/20"
    :class="[
      extraClass,
      batchSelected
        ? 'border-ds-accent ring-2 ring-[var(--accent-ring)]'
        : isRunning
          ? 'border-emerald-500/75 ring-2 ring-emerald-500/40'
          : isSelected
            ? 'border-ds-accent/80 ring-1 ring-[var(--accent-ring)]'
            : 'border-ds-hairline hover:border-ds-subtle',
    ]"
    @click="emit('cardClick', item)"
    @dblclick="emit('cardDblClick', item)"
  >
    <!-- Aspect-Aware Zero-Crop Cover Frame -->
    <div
      class="w-full relative overflow-hidden bg-ds-inset"
      :class="coverAspectClass(item.media_type)"
      :title="
        item.media_type === 'comic' && !batchMode
          ? '点击封面直接阅读 · 点击下方文字查看详情'
          : undefined
      "
      @click="
        item.media_type === 'comic'
          ? ($event.stopPropagation(), emit('comicCoverClick', item))
          : undefined
      "
    >
      <template v-if="item.cover_abs && !coverBroken">
        <img
          v-if="showBackdrop"
          :src="`${convertFileSrc(item.cover_abs)}?v=${coverVersion}`"
          alt=""
          aria-hidden="true"
          loading="lazy"
          class="absolute inset-0 w-full h-full object-cover scale-125 blur-xl opacity-30 dark:opacity-35 brightness-95 dark:brightness-75 pointer-events-none select-none"
        />
        <img
          :src="`${convertFileSrc(item.cover_abs)}?v=${coverVersion}`"
          :alt="item.title"
          loading="lazy"
          class="relative z-[1] w-full h-full transition-transform duration-300"
          :class="
            coverContained
              ? 'object-contain group-hover:scale-[1.02] drop-shadow-[0_2px_8px_rgba(0,0,0,0.22)] dark:drop-shadow-[0_4px_12px_rgba(0,0,0,0.45)]'
              : 'object-cover group-hover:scale-[1.03]'
          "
          @load="emit('coverLoad', item.id, $event)"
          @error="emit('coverError', item.id)"
        />
      </template>
      <div
        v-else
        class="w-full h-full flex flex-col items-center justify-center gap-2 text-ds-muted/50 bg-gradient-to-b from-ds-surface to-ds-inset"
      >
        <component :is="placeholderIcon" class="w-8 h-8 opacity-40" />
        <span class="text-[10px] opacity-0 group-hover:opacity-80 transition">
          点开添加封面
        </span>
      </div>

      <!-- Batch Selection Checkbox -->
      <div
        v-if="batchMode"
        class="absolute top-2 left-2 z-[2] w-5 h-5 rounded-md border flex items-center justify-center transition shadow-sm"
        :class="
          batchSelected
            ? 'bg-ds-accent border-ds-accent text-white'
            : 'bg-black/55 border-white/50 text-transparent'
        "
      >
        <Check class="w-3.5 h-3.5" />
      </div>

      <!-- Live Steam-Style Running Game Badge -->
      <span
        v-if="item.media_type === 'game' && isRunning && !batchMode"
        class="absolute top-2 left-2 z-[3] text-[10px] font-semibold px-2 py-0.5 rounded-full bg-emerald-600/95 text-white backdrop-blur-sm inline-flex items-center gap-1.5 shadow-md"
      >
        <span class="w-1.5 h-1.5 rounded-full bg-emerald-200 animate-pulse" />
        运行中
      </span>

      <!-- Video Episode Count (Only when multi-episode series) -->
      <span
        v-if="episodeBadge && !batchMode"
        class="absolute top-2 left-2 z-[2] text-[10px] font-medium px-1.5 py-0.5 rounded bg-black/65 text-white/90 backdrop-blur-sm"
      >
        {{ episodeBadge }}
      </span>

      <!-- Comic Multi-Volume Count Badge -->
      <span
        v-if="item.media_type === 'comic' && (item.volume_count ?? 0) > 1 && !batchMode"
        class="absolute top-2 left-2 z-[2] text-[10px] font-medium px-1.5 py-0.5 rounded bg-black/70 text-white/95 backdrop-blur-sm inline-flex items-center gap-1"
      >
        <Layers class="w-3 h-3 text-sky-300" />
        {{ item.volume_count }} 卷
      </span>

      <!-- Open Comic Tab Indicator -->
      <span
        v-if="item.media_type === 'comic' && isComicReading && !batchMode"
        class="absolute bottom-2 left-2 z-[2] text-[10px] font-medium px-1.5 py-0.5 rounded bg-sky-500/90 text-white backdrop-blur-sm inline-flex items-center gap-1 shadow-sm"
      >
        <BookOpen class="w-2.5 h-2.5" />
        阅读中
      </span>

      <!-- Comic Cover Click-to-Read Hover Hint -->
      <div
        v-if="item.media_type === 'comic' && !batchMode"
        class="absolute inset-0 z-[2] flex items-center justify-center bg-black/0 group-hover:bg-black/25 opacity-0 group-hover:opacity-100 transition pointer-events-none"
      >
        <span class="px-2.5 py-1 rounded-full bg-black/75 text-white text-[11px] font-medium backdrop-blur-sm inline-flex items-center gap-1 shadow-md">
          <BookOpen class="w-3 h-3 text-sky-300" />
          点击阅读
        </span>
      </div>

      <!-- Novel Format Badge (TXT / EPUB / MD / PDF) -->
      <span
        v-if="novelBadge && !batchMode"
        class="absolute top-2 left-2 z-[2] text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded bg-black/65 text-white/90 backdrop-blur-sm"
      >
        {{ novelBadge }}
      </span>

      <!-- Progress Badge -->
      <span
        v-if="progressBadge"
        class="absolute top-2 right-2 z-[2] text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded bg-amber-500/95 text-neutral-950"
      >
        {{ progressBadge }}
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

      <!-- Footer: Pure 5-Star Rating + Game Play Time -->
      <div class="mt-auto pt-1.5 border-t border-ds-hairline flex items-center justify-between gap-2">
        <StarRating
          :model-value="item.rating"
          size="xs"
          @change="(val) => emit('setRating', item.id, val)"
        />
        <span
          v-if="item.media_type === 'game' && (isRunning || formatPlayTime(item.play_time_sec))"
          class="inline-flex items-center gap-1 text-[11px] font-mono shrink-0"
          :class="isRunning ? 'text-emerald-600 dark:text-emerald-400 font-semibold' : 'text-ds-muted'"
          :title="isRunning ? '正在运行中' : `已游玩 ${formatPlayTime(item.play_time_sec)}`"
        >
          <Clock class="w-3 h-3 opacity-80" />
          {{ isRunning ? (formatPlayTime(item.play_time_sec) ?? '运行中') : formatPlayTime(item.play_time_sec) }}
        </span>
      </div>
    </div>

    <ClearedStamp v-if="isGameCleared" :is-dark="isDark" />
  </article>
</template>
