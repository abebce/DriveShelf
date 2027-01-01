<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { convertFileSrc, invoke } from '@tauri-apps/api/core'
import {
  AlertTriangle,
  Award,
  BookOpen,
  Clock,
  Gamepad2,
  HardDrive,
  Library,
  RefreshCw,
  Star,
} from 'lucide-vue-next'
import { useLibraryStore } from '../stores/library'
import type { CircleQualityStat, LibraryStats, MediaType, ShowcaseItem } from '../types'
import { formatBytes, formatPlayTime, MEDIA_LABELS } from '../utils/format'

const store = useLibraryStore()
const stats = ref<LibraryStats | null>(null)
const loading = ref(false)
const gameCircleRankBy = ref<'rating' | 'playtime' | 'cleared'>('rating')

async function loadStats() {
  loading.value = true
  try {
    stats.value = await invoke<LibraryStats>('get_library_stats')
  } catch (e) {
    store.showToast(`加载统计数据失败：${String(e)}`, 'error')
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  loadStats()
})

// Single-hue blue-slate chart ramp (visual noise reduction, zero rainbow)
const MEDIA_COLORS: Record<MediaType, string> = {
  game: '#2563eb',
  comic: '#4c8dff',
  novel: '#7cb0ff',
  video: '#64748b',
  audio: '#94a3b8',
}

function pct(part: number, whole: number): number {
  if (whole <= 0) return 0
  return Math.round((part / whole) * 100)
}

function formatAvgRating(val: number | null): string {
  if (val == null || !Number.isFinite(val) || val <= 0) return '—'
  return val.toFixed(1)
}

const totalPlayTimeText = computed(() => {
  if (!stats.value || stats.value.total_play_time_sec <= 0) return '0 分钟'
  return formatPlayTime(stats.value.total_play_time_sec) ?? '0 分钟'
})

const gamePlayTimeText = computed(() => {
  if (!stats.value || stats.value.game_stats.play_time_sec <= 0) return '0 分钟'
  return formatPlayTime(stats.value.game_stats.play_time_sec) ?? '0 分钟'
})

const avgItemSizeText = computed(() => {
  if (!stats.value || stats.value.total_cards <= 0) return '0 B'
  return formatBytes(Math.round(stats.value.total_size / stats.value.total_cards))
})

const avgGameTimeText = computed(() => {
  if (!stats.value || stats.value.game_stats.cards <= 0 || stats.value.game_stats.play_time_sec <= 0) {
    return '0 分钟'
  }
  return formatPlayTime(Math.round(stats.value.game_stats.play_time_sec / stats.value.game_stats.cards)) ?? '0 分钟'
})

// SVG Donut Chart geometry
const DONUT_R = 56
const DONUT_C = 2 * Math.PI * DONUT_R

const donutSegments = computed(() => {
  if (!stats.value || stats.value.total_cards <= 0) return []
  const total = stats.value.total_cards
  let acc = 0
  return stats.value.by_media
    .filter((m) => m.cards > 0)
    .map((m) => {
      const frac = m.cards / total
      const dash = frac * DONUT_C
      const offset = -acc * DONUT_C
      acc += frac
      return {
        media_type: m.media_type,
        label: MEDIA_LABELS[m.media_type],
        cards: m.cards,
        percent: Math.round(frac * 100),
        color: MEDIA_COLORS[m.media_type],
        dashArray: `${Math.max(2, dash - 3)} ${DONUT_C}`,
        dashOffset: offset,
      }
    })
})

const gameMaxStar = computed(() =>
  Math.max(1, ...(stats.value?.game_stats.rating_buckets.map((b) => b.count) ?? [1])),
)
const comicMaxStar = computed(() =>
  Math.max(1, ...(stats.value?.comic_stats.rating_buckets.map((b) => b.count) ?? [1])),
)

// Monochromatic blue intensity per star level (1 lowest → 5 highest)
function starBarOpacity(stars: number): number {
  return 0.28 + (stars - 1) * 0.18
}

// Quality-ranked Game Circles (rating / playtime / cleared — never raw count)
const rankedGameCircles = computed<CircleQualityStat[]>(() => {
  if (!stats.value) return []
  const list = [...stats.value.game_stats.quality_circles]
  if (gameCircleRankBy.value === 'playtime') {
    list.sort((a, b) => b.play_time_sec - a.play_time_sec || (b.avg_rating ?? 0) - (a.avg_rating ?? 0))
  } else if (gameCircleRankBy.value === 'cleared') {
    list.sort((a, b) => b.cleared_count - a.cleared_count || (b.avg_rating ?? 0) - (a.avg_rating ?? 0))
  } else {
    list.sort((a, b) => {
      const ar = a.avg_rating ?? -1
      const br = b.avg_rating ?? -1
      if (br !== ar) return br - ar
      if (b.play_time_sec !== a.play_time_sec) return b.play_time_sec - a.play_time_sec
      return b.rated_count - a.rated_count
    })
  }
  return list.slice(0, 8)
})

const maxGameCircleTime = computed(() =>
  Math.max(1, ...rankedGameCircles.value.map((c) => c.play_time_sec)),
)
const maxGameCircleCleared = computed(() =>
  Math.max(1, ...rankedGameCircles.value.map((c) => c.cleared_count)),
)

const rankedComicAuthors = computed<CircleQualityStat[]>(() => {
  if (!stats.value) return []
  const list = [...stats.value.comic_stats.quality_circles]
  list.sort((a, b) => {
    const ar = a.avg_rating ?? -1
    const br = b.avg_rating ?? -1
    if (br !== ar) return br - ar
    return b.rated_count - a.rated_count
  })
  return list.slice(0, 8)
})

function gameCircleBarWidth(c: CircleQualityStat): string {
  if (gameCircleRankBy.value === 'playtime') {
    return c.play_time_sec > 0 ? `${Math.max(8, Math.round((c.play_time_sec / maxGameCircleTime.value) * 100))}%` : '0%'
  }
  if (gameCircleRankBy.value === 'cleared') {
    return c.cleared_count > 0 ? `${Math.max(10, Math.round((c.cleared_count / maxGameCircleCleared.value) * 100))}%` : '0%'
  }
  return c.avg_rating ? `${Math.max(12, Math.round((c.avg_rating / 5) * 100))}%` : '0%'
}

function jumpToCircle(mediaType: MediaType, name: string) {
  store.switchNav(mediaType)
  store.clearFilters()
  store.toggleTagFilter(`circle:${name}`)
}

function jumpToTag(mediaType: MediaType, name: string) {
  store.switchNav(mediaType)
  store.clearFilters()
  store.toggleTagFilter(name)
}

function jumpToItem(item: ShowcaseItem) {
  store.switchNav(item.media_type)
  store.selectedItemId = item.id
}
</script>

<template>
  <div class="flex-1 overflow-y-auto select-text">
    <div class="p-6 space-y-6 max-w-6xl mx-auto">
      <!-- Header -->
      <div class="flex items-center justify-between gap-4">
        <h2 class="text-lg font-semibold tracking-tight text-ds-primary">统计</h2>
        <button
          type="button"
          class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-ds-surface hover:bg-ds-hover text-xs font-medium text-ds-secondary hover:text-ds-primary transition-colors disabled:opacity-50"
          :disabled="loading"
          @click="loadStats"
        >
          <RefreshCw class="w-3.5 h-3.5" :stroke-width="1.75" :class="loading ? 'animate-spin' : ''" aria-hidden="true" />
          {{ loading ? '刷新中…' : '刷新' }}
        </button>
      </div>

      <div v-if="loading && !stats" class="py-24 text-center text-xs text-ds-muted">
        加载中…
      </div>

      <template v-else-if="stats">
        <!-- Missing Warning -->
        <div
          v-if="stats.total_missing > 0"
          class="rounded-xl bg-rose-500/10 px-4 py-3 flex items-center justify-between gap-4 text-xs text-rose-600 dark:text-rose-300"
        >
          <span class="inline-flex items-center gap-2">
            <AlertTriangle class="w-4 h-4 shrink-0" :stroke-width="1.75" aria-hidden="true" />
            <span><strong class="ds-num">{{ stats.total_missing }}</strong> 条失效记录</span>
          </span>
          <button
            type="button"
            class="px-3 py-1 rounded-lg bg-rose-500/15 hover:bg-rose-500/25 font-medium transition-colors"
            @click="store.switchNav('settings')"
          >
            去清理
          </button>
        </div>

        <!-- Upper Half: Global Overview (Borderless tonal elevation, unified 16px grid) -->
        <div class="grid grid-cols-1 lg:grid-cols-12 gap-4">
          <div class="lg:col-span-7 grid grid-cols-2 gap-4">
            <div class="rounded-2xl bg-ds-surface p-5 flex flex-col justify-between gap-4">
              <div class="flex items-center justify-between text-xs text-ds-secondary">
                <span>作品总数</span>
                <Library class="w-4 h-4 text-ds-muted" :stroke-width="1.75" aria-hidden="true" />
              </div>
              <div class="space-y-1">
                <div class="text-3xl font-semibold tracking-tight text-ds-primary ds-num">
                  {{ stats.total_cards }}
                </div>
                <div class="text-[11px] text-ds-muted ds-num">
                  打标 {{ pct(stats.total_tagged, stats.total_cards) }}% · 评分 {{ pct(stats.total_rated, stats.total_cards) }}%
                </div>
              </div>
            </div>

            <div class="rounded-2xl bg-ds-surface p-5 flex flex-col justify-between gap-4">
              <div class="flex items-center justify-between text-xs text-ds-secondary">
                <span>占用空间</span>
                <HardDrive class="w-4 h-4 text-ds-muted" :stroke-width="1.75" aria-hidden="true" />
              </div>
              <div class="space-y-1">
                <div class="text-3xl font-semibold tracking-tight text-ds-primary ds-num">
                  {{ formatBytes(stats.total_size) }}
                </div>
                <div class="text-[11px] text-ds-muted ds-num">
                  均 {{ avgItemSizeText }} / 项
                </div>
              </div>
            </div>

            <div class="rounded-2xl bg-ds-surface p-5 flex flex-col justify-between gap-4">
              <div class="flex items-center justify-between text-xs text-ds-secondary">
                <span>累计时长</span>
                <Clock class="w-4 h-4 text-ds-muted" :stroke-width="1.75" aria-hidden="true" />
              </div>
              <div class="space-y-1">
                <div class="text-3xl font-semibold tracking-tight text-ds-primary ds-num truncate" :title="totalPlayTimeText">
                  {{ totalPlayTimeText }}
                </div>
                <div class="text-[11px] text-ds-muted ds-num">
                  均 {{ avgGameTimeText }} / 款
                </div>
              </div>
            </div>

            <div class="rounded-2xl bg-ds-surface p-5 flex flex-col justify-between gap-4">
              <div class="flex items-center justify-between text-xs text-ds-secondary">
                <span>游戏通关</span>
                <Award class="w-4 h-4 text-ds-muted" :stroke-width="1.75" aria-hidden="true" />
              </div>
              <div class="space-y-1">
                <div class="text-3xl font-semibold tracking-tight text-ds-accent ds-num">
                  {{ stats.total_cleared }}
                </div>
                <div class="text-[11px] text-ds-muted ds-num">
                  {{ stats.game_stats.cleared_count }} / {{ stats.game_stats.cards }} · {{ pct(stats.game_stats.cleared_count, stats.game_stats.cards) }}%
                </div>
              </div>
            </div>
          </div>

          <!-- Single-Hue SVG Donut Chart -->
          <div class="lg:col-span-5 rounded-2xl bg-ds-surface p-5 flex items-center gap-6">
            <div class="relative w-36 h-36 shrink-0">
              <svg viewBox="0 0 140 140" class="w-full h-full -rotate-90" aria-label="分类占比环形图">
                <circle
                  cx="70"
                  cy="70"
                  :r="DONUT_R"
                  fill="none"
                  stroke="currentColor"
                  class="text-ds-inset"
                  stroke-width="14"
                />
                <circle
                  v-for="seg in donutSegments"
                  :key="seg.media_type"
                  cx="70"
                  cy="70"
                  :r="DONUT_R"
                  fill="none"
                  :stroke="seg.color"
                  stroke-width="14"
                  stroke-linecap="round"
                  :stroke-dasharray="seg.dashArray"
                  :stroke-dashoffset="seg.dashOffset"
                />
              </svg>
              <div class="absolute inset-0 flex flex-col items-center justify-center pointer-events-none">
                <span class="text-2xl font-semibold text-ds-primary ds-num">{{ stats.total_cards }}</span>
                <span class="text-[10px] text-ds-muted ds-num">{{ formatBytes(stats.total_size) }}</span>
              </div>
            </div>

            <div class="flex-1 min-w-0 space-y-1.5">
              <button
                v-for="row in stats.by_media"
                :key="row.media_type"
                type="button"
                class="w-full flex items-center justify-between gap-2 text-xs px-2 py-1.5 rounded-lg hover:bg-ds-hover transition-colors"
                @click="store.switchNav(row.media_type)"
              >
                <span class="inline-flex items-center gap-2 min-w-0">
                  <span
                    class="w-2 h-2 rounded-full shrink-0"
                    :style="{ backgroundColor: MEDIA_COLORS[row.media_type] }"
                    aria-hidden="true"
                  />
                  <span class="text-ds-primary truncate">{{ MEDIA_LABELS[row.media_type] }}</span>
                </span>
                <span class="inline-flex items-center gap-3 shrink-0 ds-num">
                  <span class="font-medium text-ds-primary">{{ row.cards }}</span>
                  <span class="text-[11px] text-ds-muted w-8 text-right">{{ pct(row.cards, stats.total_cards) }}%</span>
                </span>
              </button>
            </div>
          </div>
        </div>

        <!-- Lower Half: GAMES SECTION -->
        <section class="rounded-2xl bg-ds-surface p-6 space-y-6">
          <div class="flex flex-wrap items-center justify-between gap-4">
            <div class="flex items-center gap-2.5">
              <Gamepad2 class="w-4 h-4 text-ds-accent" :stroke-width="1.75" aria-hidden="true" />
              <h3 class="text-base font-semibold tracking-tight text-ds-primary">游戏</h3>
            </div>
            <div class="flex flex-wrap items-center gap-5 text-xs ds-num text-ds-secondary">
              <span>数量 <strong class="text-ds-primary font-semibold ml-1">{{ stats.game_stats.cards }}</strong></span>
              <span>通关 <strong class="text-ds-primary font-semibold ml-1">{{ stats.game_stats.cleared_count }}</strong></span>
              <span>时长 <strong class="text-ds-primary font-semibold ml-1">{{ gamePlayTimeText }}</strong></span>
              <span class="inline-flex items-center gap-1">
                <Star class="w-3.5 h-3.5 text-ds-accent fill-current" :stroke-width="1.75" aria-hidden="true" />
                <strong class="text-ds-primary font-semibold">{{ formatAvgRating(stats.game_stats.avg_rating) }}</strong>
                <span class="text-ds-muted">({{ stats.game_stats.rated_count }})</span>
              </span>
            </div>
          </div>

          <div class="grid grid-cols-1 lg:grid-cols-12 gap-6">
            <!-- Left: Favorite Covers + Refined Histogram -->
            <div class="lg:col-span-5 space-y-6">
              <div v-if="stats.game_stats.top_items.length > 0" class="space-y-3">
                <div class="text-xs font-medium text-ds-secondary">精选作品</div>
                <div class="grid grid-cols-2 gap-3">
                  <button
                    v-for="item in stats.game_stats.top_items"
                    :key="item.id"
                    type="button"
                    class="group relative aspect-[16/10] rounded-xl overflow-hidden bg-ds-inset text-left"
                    @click="jumpToItem(item)"
                  >
                    <img
                      v-if="item.cover_abs"
                      :src="`${convertFileSrc(item.cover_abs)}?v=${store.coverVersion}`"
                      :alt="item.title"
                      loading="lazy"
                      class="w-full h-full object-cover group-hover:scale-105 transition-transform duration-300"
                    />
                    <div class="absolute inset-0 bg-gradient-to-t from-black/80 via-black/15 to-transparent" />
                    <span
                      v-if="item.rating"
                      class="absolute top-2 right-2 px-1.5 py-0.5 rounded-md bg-black/65 backdrop-blur-sm text-white text-[10px] font-medium ds-num inline-flex items-center gap-1"
                    >
                      <Star class="w-2.5 h-2.5 fill-current text-blue-300" :stroke-width="1.75" aria-hidden="true" />
                      {{ item.rating.toFixed(0) }}
                    </span>
                    <div class="absolute inset-x-2.5 bottom-2">
                      <div class="text-[11px] font-medium text-white truncate">{{ item.title }}</div>
                      <div v-if="item.play_time_sec > 0" class="text-[10px] text-white/75 ds-num">
                        {{ formatPlayTime(item.play_time_sec) }}
                      </div>
                    </div>
                  </button>
                </div>
              </div>

              <!-- Refined Single-Hue Rating Histogram with Gridlines -->
              <div class="rounded-xl bg-ds-canvas p-4 space-y-3">
                <div class="flex items-center justify-between text-xs">
                  <span class="font-medium text-ds-secondary">评分分布</span>
                  <span class="text-[11px] text-ds-muted ds-num">
                    {{ stats.game_stats.rated_count }} / {{ stats.game_stats.cards }}
                  </span>
                </div>
                <div class="relative h-28 pt-4">
                  <div class="pointer-events-none absolute inset-x-0 top-4 bottom-6 flex flex-col justify-between">
                    <div class="border-t border-dashed border-ds-subtle/70" />
                    <div class="border-t border-dashed border-ds-subtle/50" />
                    <div class="border-t border-ds-hairline" />
                  </div>
                  <div class="relative z-[1] grid grid-cols-5 gap-3 h-full items-end">
                    <div
                      v-for="b in [...stats.game_stats.rating_buckets].reverse()"
                      :key="`g-bar-${b.stars}`"
                      class="h-full flex flex-col items-center justify-end gap-1.5"
                    >
                      <span class="text-[10px] text-ds-muted ds-num">{{ b.count }}</span>
                      <div class="w-full flex-1 flex items-end">
                        <div
                          class="w-full rounded-t-md bg-ds-accent transition-[height] duration-300"
                          :style="{
                            height: b.count > 0 ? `${Math.max(8, Math.round((b.count / gameMaxStar) * 100))}%` : '0%',
                            opacity: starBarOpacity(b.stars),
                          }"
                        />
                      </div>
                      <span class="inline-flex items-center gap-0.5 text-[11px] text-ds-secondary ds-num">
                        {{ b.stars }}
                        <Star class="w-2.5 h-2.5 text-ds-muted" :stroke-width="1.75" aria-hidden="true" />
                      </span>
                    </div>
                  </div>
                </div>
              </div>
            </div>

            <!-- Right: Quality-Ranked Game Circles (Borderless tonal cards + cover thumbs) -->
            <div class="lg:col-span-7 space-y-4">
              <div class="flex items-center justify-between gap-2">
                <span class="text-xs font-medium text-ds-secondary">社团排行</span>
                <div class="inline-flex rounded-lg bg-ds-inset p-0.5 text-[11px]" role="group" aria-label="社团排序方式">
                  <button
                    type="button"
                    class="px-2.5 py-1 rounded-md font-medium transition-colors"
                    :class="gameCircleRankBy === 'rating' ? 'bg-ds-surface text-ds-primary' : 'text-ds-muted hover:text-ds-primary'"
                    @click="gameCircleRankBy = 'rating'"
                  >
                    评分
                  </button>
                  <button
                    type="button"
                    class="px-2.5 py-1 rounded-md font-medium transition-colors"
                    :class="gameCircleRankBy === 'playtime' ? 'bg-ds-surface text-ds-primary' : 'text-ds-muted hover:text-ds-primary'"
                    @click="gameCircleRankBy = 'playtime'"
                  >
                    时长
                  </button>
                  <button
                    type="button"
                    class="px-2.5 py-1 rounded-md font-medium transition-colors"
                    :class="gameCircleRankBy === 'cleared' ? 'bg-ds-surface text-ds-primary' : 'text-ds-muted hover:text-ds-primary'"
                    @click="gameCircleRankBy = 'cleared'"
                  >
                    通关
                  </button>
                </div>
              </div>

              <div v-if="rankedGameCircles.length === 0" class="py-12 text-center text-xs text-ds-muted rounded-xl bg-ds-canvas">
                暂无数据
              </div>
              <div v-else class="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <button
                  v-for="(c, idx) in rankedGameCircles"
                  :key="`gc-${c.name}`"
                  type="button"
                  class="group p-3 rounded-xl bg-ds-canvas hover:bg-ds-hover transition-colors flex items-center gap-3 text-left min-w-0"
                  @click="jumpToCircle('game', c.name)"
                >
                  <div class="relative w-14 h-10 rounded-lg overflow-hidden bg-ds-inset shrink-0">
                    <img
                      v-if="c.cover_abs"
                      :src="`${convertFileSrc(c.cover_abs)}?v=${store.coverVersion}`"
                      alt=""
                      loading="lazy"
                      class="w-full h-full object-cover"
                    />
                    <span class="absolute top-0.5 left-0.5 px-1 rounded text-[9px] font-semibold bg-black/65 text-white ds-num backdrop-blur-sm">
                      {{ idx + 1 }}
                    </span>
                  </div>
                  <div class="flex-1 min-w-0 space-y-1.5">
                    <div class="flex items-center justify-between gap-2">
                      <span class="text-xs font-medium text-ds-primary group-hover:text-ds-accent truncate transition-colors">
                        {{ c.name }}
                      </span>
                      <span class="inline-flex items-center gap-1 text-[11px] font-medium ds-num shrink-0 text-ds-primary">
                        <template v-if="gameCircleRankBy === 'playtime'">
                          {{ formatPlayTime(c.play_time_sec) ?? '0 分钟' }}
                        </template>
                        <template v-else-if="gameCircleRankBy === 'cleared'">
                          {{ c.cleared_count }} / {{ c.item_count }}
                        </template>
                        <template v-else-if="c.avg_rating">
                          <Star class="w-3 h-3 text-ds-accent fill-current" :stroke-width="1.75" aria-hidden="true" />
                          {{ c.avg_rating.toFixed(1) }}
                        </template>
                        <span v-else class="text-ds-muted">—</span>
                      </span>
                    </div>
                    <div class="h-1 rounded-full bg-ds-inset overflow-hidden">
                      <div
                        class="h-full rounded-full bg-ds-accent transition-[width] duration-300"
                        :style="{ width: gameCircleBarWidth(c) }"
                      />
                    </div>
                    <div class="flex items-center gap-2 text-[10px] text-ds-muted ds-num">
                      <span v-if="gameCircleRankBy !== 'rating' && c.avg_rating" class="inline-flex items-center gap-0.5">
                        <Star class="w-2.5 h-2.5" :stroke-width="1.75" aria-hidden="true" />
                        {{ c.avg_rating.toFixed(1) }}
                      </span>
                      <span v-if="gameCircleRankBy !== 'playtime' && c.play_time_sec > 0">{{ formatPlayTime(c.play_time_sec) }}</span>
                      <span v-if="gameCircleRankBy !== 'cleared' && c.cleared_count > 0">{{ c.cleared_count }} 通关</span>
                      <span class="ml-auto">{{ c.item_count }} 款</span>
                    </div>
                  </div>
                </button>
              </div>

              <div v-if="stats.game_stats.top_tags.length > 0" class="flex flex-wrap gap-2">
                <button
                  v-for="t in stats.game_stats.top_tags.slice(0, 10)"
                  :key="`gt-${t.name}`"
                  type="button"
                  class="px-2.5 py-1 rounded-md text-[11px] bg-ds-canvas hover:bg-ds-hover text-ds-secondary hover:text-ds-primary transition-colors ds-num"
                  @click="jumpToTag('game', t.name)"
                >
                  {{ t.name }} <span class="text-ds-muted ml-1">{{ t.count }}</span>
                </button>
              </div>
            </div>
          </div>
        </section>

        <!-- Lower Half: COMICS SECTION -->
        <section class="rounded-2xl bg-ds-surface p-6 space-y-6">
          <div class="flex flex-wrap items-center justify-between gap-4">
            <div class="flex items-center gap-2.5">
              <BookOpen class="w-4 h-4 text-ds-accent" :stroke-width="1.75" aria-hidden="true" />
              <h3 class="text-base font-semibold tracking-tight text-ds-primary">漫画</h3>
            </div>
            <div class="flex flex-wrap items-center gap-5 text-xs ds-num text-ds-secondary">
              <span>卡片 <strong class="text-ds-primary font-semibold ml-1">{{ stats.comic_stats.cards }}</strong></span>
              <span>合集 <strong class="text-ds-primary font-semibold ml-1">{{ stats.comic_stats.collection_count }}</strong> <span class="text-ds-muted">({{ stats.comic_stats.child_volumes }} 卷)</span></span>
              <span>空间 <strong class="text-ds-primary font-semibold ml-1">{{ formatBytes(stats.comic_stats.total_size) }}</strong></span>
              <span class="inline-flex items-center gap-1">
                <Star class="w-3.5 h-3.5 text-ds-accent fill-current" :stroke-width="1.75" aria-hidden="true" />
                <strong class="text-ds-primary font-semibold">{{ formatAvgRating(stats.comic_stats.avg_rating) }}</strong>
                <span class="text-ds-muted">({{ stats.comic_stats.rated_count }})</span>
              </span>
            </div>
          </div>

          <div class="grid grid-cols-1 lg:grid-cols-12 gap-6">
            <!-- Left: High-Rated Covers + Refined Histogram -->
            <div class="lg:col-span-5 space-y-6">
              <div v-if="stats.comic_stats.top_items.length > 0" class="space-y-3">
                <div class="text-xs font-medium text-ds-secondary">高分作品</div>
                <div class="grid grid-cols-4 gap-3">
                  <button
                    v-for="item in stats.comic_stats.top_items"
                    :key="item.id"
                    type="button"
                    class="group relative aspect-[3/4] rounded-xl overflow-hidden bg-ds-inset text-left"
                    :title="item.title"
                    @click="jumpToItem(item)"
                  >
                    <img
                      v-if="item.cover_abs"
                      :src="`${convertFileSrc(item.cover_abs)}?v=${store.coverVersion}`"
                      :alt="item.title"
                      loading="lazy"
                      class="w-full h-full object-cover group-hover:scale-105 transition-transform duration-300"
                    />
                    <div class="absolute inset-x-0 bottom-0 h-1/2 bg-gradient-to-t from-black/80 to-transparent" />
                    <span
                      v-if="item.rating"
                      class="absolute top-1.5 right-1.5 px-1.5 py-0.5 rounded-md bg-black/65 backdrop-blur-sm text-white text-[9px] font-medium ds-num inline-flex items-center gap-0.5"
                    >
                      <Star class="w-2.5 h-2.5 fill-current text-blue-300" :stroke-width="1.75" aria-hidden="true" />
                      {{ item.rating.toFixed(0) }}
                    </span>
                    <div class="absolute inset-x-2 bottom-1.5 text-[10px] font-medium text-white truncate">
                      {{ item.title }}
                    </div>
                  </button>
                </div>
              </div>

              <!-- Refined Single-Hue Rating Histogram with Gridlines -->
              <div class="rounded-xl bg-ds-canvas p-4 space-y-3">
                <div class="flex items-center justify-between text-xs">
                  <span class="font-medium text-ds-secondary">评分分布</span>
                  <span class="text-[11px] text-ds-muted ds-num">
                    {{ stats.comic_stats.rated_count }} / {{ stats.comic_stats.cards }}
                  </span>
                </div>
                <div class="relative h-28 pt-4">
                  <div class="pointer-events-none absolute inset-x-0 top-4 bottom-6 flex flex-col justify-between">
                    <div class="border-t border-dashed border-ds-subtle/70" />
                    <div class="border-t border-dashed border-ds-subtle/50" />
                    <div class="border-t border-ds-hairline" />
                  </div>
                  <div class="relative z-[1] grid grid-cols-5 gap-3 h-full items-end">
                    <div
                      v-for="b in [...stats.comic_stats.rating_buckets].reverse()"
                      :key="`c-bar-${b.stars}`"
                      class="h-full flex flex-col items-center justify-end gap-1.5"
                    >
                      <span class="text-[10px] text-ds-muted ds-num">{{ b.count }}</span>
                      <div class="w-full flex-1 flex items-end">
                        <div
                          class="w-full rounded-t-md bg-ds-accent transition-[height] duration-300"
                          :style="{
                            height: b.count > 0 ? `${Math.max(8, Math.round((b.count / comicMaxStar) * 100))}%` : '0%',
                            opacity: starBarOpacity(b.stars),
                          }"
                        />
                      </div>
                      <span class="inline-flex items-center gap-0.5 text-[11px] text-ds-secondary ds-num">
                        {{ b.stars }}
                        <Star class="w-2.5 h-2.5 text-ds-muted" :stroke-width="1.75" aria-hidden="true" />
                      </span>
                    </div>
                  </div>
                </div>
              </div>
            </div>

            <!-- Right: Quality-Ranked Comic Authors -->
            <div class="lg:col-span-7 space-y-4">
              <div class="flex items-center justify-between text-xs">
                <span class="font-medium text-ds-secondary">作者排行</span>
                <span class="text-[11px] text-ds-muted">按均分</span>
              </div>

              <div v-if="rankedComicAuthors.length === 0" class="py-12 text-center text-xs text-ds-muted rounded-xl bg-ds-canvas">
                暂无数据
              </div>
              <div v-else class="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <button
                  v-for="(c, idx) in rankedComicAuthors"
                  :key="`ca-${c.name}`"
                  type="button"
                  class="group p-3 rounded-xl bg-ds-canvas hover:bg-ds-hover transition-colors flex items-center gap-3 text-left min-w-0"
                  @click="jumpToCircle('comic', c.name)"
                >
                  <div class="relative w-10 h-14 rounded-lg overflow-hidden bg-ds-inset shrink-0">
                    <img
                      v-if="c.cover_abs"
                      :src="`${convertFileSrc(c.cover_abs)}?v=${store.coverVersion}`"
                      alt=""
                      loading="lazy"
                      class="w-full h-full object-cover"
                    />
                    <span class="absolute top-0.5 left-0.5 px-1 rounded text-[9px] font-semibold bg-black/65 text-white ds-num backdrop-blur-sm">
                      {{ idx + 1 }}
                    </span>
                  </div>
                  <div class="flex-1 min-w-0 space-y-1.5">
                    <div class="flex items-center justify-between gap-2">
                      <span class="text-xs font-medium text-ds-primary group-hover:text-ds-accent truncate transition-colors">
                        {{ c.name }}
                      </span>
                      <span class="inline-flex items-center gap-1 text-[11px] font-medium ds-num shrink-0" :class="c.avg_rating ? 'text-ds-primary' : 'text-ds-muted'">
                        <template v-if="c.avg_rating">
                          <Star class="w-3 h-3 text-ds-accent fill-current" :stroke-width="1.75" aria-hidden="true" />
                          {{ c.avg_rating.toFixed(1) }}
                        </template>
                        <template v-else>—</template>
                      </span>
                    </div>
                    <div class="h-1 rounded-full bg-ds-inset overflow-hidden">
                      <div
                        class="h-full rounded-full bg-ds-accent transition-[width] duration-300"
                        :style="{ width: c.avg_rating ? `${Math.max(12, Math.round((c.avg_rating / 5) * 100))}%` : '0%' }"
                      />
                    </div>
                    <div class="flex items-center justify-between text-[10px] text-ds-muted ds-num">
                      <span>已评 {{ c.rated_count }} / {{ c.item_count }}</span>
                      <span>{{ c.item_count }} 部</span>
                    </div>
                  </div>
                </button>
              </div>

              <div v-if="stats.comic_stats.top_tags.length > 0" class="flex flex-wrap gap-2">
                <button
                  v-for="t in stats.comic_stats.top_tags.slice(0, 10)"
                  :key="`ct-${t.name}`"
                  type="button"
                  class="px-2.5 py-1 rounded-md text-[11px] bg-ds-canvas hover:bg-ds-hover text-ds-secondary hover:text-ds-primary transition-colors ds-num"
                  @click="jumpToTag('comic', t.name)"
                >
                  {{ t.name }} <span class="text-ds-muted ml-1">{{ t.count }}</span>
                </button>
              </div>
            </div>
          </div>
        </section>
      </template>
    </div>
  </div>
</template>
