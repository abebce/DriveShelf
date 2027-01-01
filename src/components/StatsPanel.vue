<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import {
  AlertTriangle,
  Award,
  BarChart3,
  Clock,
  HardDrive,
  Library,
  RefreshCw,
  Star,
  Tag as TagIcon,
  Users,
} from 'lucide-vue-next'
import { useLibraryStore } from '../stores/library'
import type { LibraryStats, MediaType } from '../types'
import { formatBytes, formatPlayTime, MEDIA_LABELS, tagPillClass } from '../utils/format'

const store = useLibraryStore()
const stats = ref<LibraryStats | null>(null)
const loading = ref(false)

async function loadStats() {
  loading.value = true
  try {
    stats.value = await invoke<LibraryStats>('get_library_stats')
  } catch (e) {
    store.showToast(`加载统计数据失败: ${String(e)}`, 'error')
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  loadStats()
})

const totalPlayTimeText = computed(() => {
  if (!stats.value || stats.value.total_play_time_sec <= 0) return '0 分钟'
  return formatPlayTime(stats.value.total_play_time_sec) ?? '0 分钟'
})

const ratedPercent = computed(() => {
  if (!stats.value || stats.value.total_cards <= 0) return 0
  return Math.round((stats.value.total_rated / stats.value.total_cards) * 100)
})

const taggedPercent = computed(() => {
  if (!stats.value || stats.value.total_cards <= 0) return 0
  return Math.round((stats.value.total_tagged / stats.value.total_cards) * 100)
})

const maxRatingCount = computed(() => {
  if (!stats.value) return 1
  return Math.max(1, ...stats.value.rating_buckets.map((b) => b.count))
})

const maxMediaCards = computed(() => {
  if (!stats.value) return 1
  return Math.max(1, ...stats.value.by_media.map((m) => m.cards))
})

const maxCircleCount = computed(() => {
  if (!stats.value) return 1
  return Math.max(1, ...stats.value.top_circles.map((c) => c.count))
})

function pct(part: number, whole: number): number {
  if (whole <= 0) return 0
  return Math.round((part / whole) * 100)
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
</script>

<template>
  <div class="flex-1 overflow-y-auto select-text">
    <div class="p-6 space-y-6 max-w-5xl">
      <div class="flex items-center justify-between gap-4">
        <div class="space-y-0.5">
          <h2 class="text-base font-semibold text-ds-primary flex items-center gap-2">
            <BarChart3 class="w-4 h-4 text-ds-accent" />
            个人资源库看板
          </h2>
          <p class="text-xs text-ds-muted">汇总各分类作品数、磁盘占用、游玩时长、评分分布与高频社团/作者</p>
        </div>
        <button
          type="button"
          class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-ds-subtle bg-ds-surface hover:bg-ds-hover text-xs font-medium text-ds-primary transition disabled:opacity-55"
          :disabled="loading"
          @click="loadStats"
        >
          <RefreshCw class="w-3.5 h-3.5" :class="loading ? 'animate-spin' : ''" />
          刷新统计
        </button>
      </div>

      <div v-if="loading && !stats" class="py-20 text-center text-xs text-ds-muted">
        正在汇总资源库数据...
      </div>

      <template v-else-if="stats">
        <!-- Missing Records Banner -->
        <div
          v-if="stats.total_missing > 0"
          class="rounded-xl border border-amber-500/35 bg-amber-500/10 px-4 py-3 flex items-center justify-between gap-3"
        >
          <div class="flex items-center gap-2.5 text-xs text-amber-700 dark:text-amber-300">
            <AlertTriangle class="w-4 h-4 shrink-0" />
            <span>
              当前数据库中有 <strong>{{ stats.total_missing }}</strong> 条找不到原文件的失效记录（已在列表隐藏）
            </span>
          </div>
          <button
            type="button"
            class="px-3 py-1 rounded-lg bg-amber-500/20 hover:bg-amber-500/30 text-xs font-medium text-amber-800 dark:text-amber-200 transition shrink-0"
            @click="store.switchNav('settings')"
          >
            前往设置清理
          </button>
        </div>

        <!-- KPI Summary Cards -->
        <div class="grid grid-cols-2 lg:grid-cols-4 gap-3.5">
          <div class="rounded-xl border border-ds-hairline bg-ds-surface p-4 space-y-1.5">
            <div class="flex items-center justify-between text-xs text-ds-muted">
              <span>作品卡片总数</span>
              <Library class="w-4 h-4 text-ds-accent" />
            </div>
            <div class="text-2xl font-bold text-ds-primary tabular-nums">
              {{ stats.total_cards }}
            </div>
            <div class="text-[11px] text-ds-muted">
              已打标 {{ taggedPercent }}% · 已评分 {{ ratedPercent }}%
            </div>
          </div>

          <div class="rounded-xl border border-ds-hairline bg-ds-surface p-4 space-y-1.5">
            <div class="flex items-center justify-between text-xs text-ds-muted">
              <span>总占用空间</span>
              <HardDrive class="w-4 h-4 text-sky-500" />
            </div>
            <div class="text-2xl font-bold text-ds-primary tabular-nums">
              {{ formatBytes(stats.total_size) }}
            </div>
            <div class="text-[11px] text-ds-muted">仅统计当前可访问的作品</div>
          </div>

          <div class="rounded-xl border border-ds-hairline bg-ds-surface p-4 space-y-1.5">
            <div class="flex items-center justify-between text-xs text-ds-muted">
              <span>累计游玩时长</span>
              <Clock class="w-4 h-4 text-emerald-500" />
            </div>
            <div class="text-2xl font-bold text-ds-primary tabular-nums">
              {{ totalPlayTimeText }}
            </div>
            <div class="text-[11px] text-ds-muted">自动进程计时 + 手动补录</div>
          </div>

          <div class="rounded-xl border border-ds-hairline bg-ds-surface p-4 space-y-1.5">
            <div class="flex items-center justify-between text-xs text-ds-muted">
              <span>已通关作品</span>
              <Award class="w-4 h-4 text-amber-500" />
            </div>
            <div class="text-2xl font-bold text-ds-primary tabular-nums">
              {{ stats.total_cleared }}
            </div>
            <div class="text-[11px] text-ds-muted">
              已打星 {{ stats.total_rated }} 部 · 已打标 {{ stats.total_tagged }} 部
            </div>
          </div>
        </div>

        <!-- Category Breakdown + Rating Distribution -->
        <div class="grid grid-cols-1 lg:grid-cols-3 gap-4">
          <section class="lg:col-span-2 rounded-xl border border-ds-hairline bg-ds-surface p-4 space-y-3.5">
            <h3 class="text-sm font-semibold text-ds-primary">分类概览</h3>
            <div class="space-y-3">
              <div
                v-for="row in stats.by_media"
                :key="row.media_type"
                class="space-y-1"
              >
                <div class="flex items-center justify-between gap-2 text-xs">
                  <button
                    type="button"
                    class="font-medium text-ds-primary hover:text-ds-accent transition flex items-center gap-1.5"
                    @click="store.switchNav(row.media_type)"
                  >
                    <span>{{ MEDIA_LABELS[row.media_type] }}</span>
                    <span class="font-mono text-ds-muted">{{ row.cards }} 项</span>
                    <span v-if="row.child_volumes > 0" class="text-[11px] text-ds-muted">
                      (含 {{ row.child_volumes }} 卷合集子项)
                    </span>
                  </button>
                  <div class="flex items-center gap-3 text-[11px] text-ds-muted tabular-nums shrink-0">
                    <span>{{ formatBytes(row.total_size) }}</span>
                    <span>打标 {{ pct(row.tagged_count, row.cards) }}%</span>
                    <span>评分 {{ pct(row.rated_count, row.cards) }}%</span>
                  </div>
                </div>
                <div class="h-2 rounded-full bg-ds-inset overflow-hidden">
                  <div
                    class="h-full rounded-full bg-ds-accent/80 transition-all duration-300"
                    :style="{ width: `${row.cards > 0 ? Math.max(2, Math.round((row.cards / maxMediaCards) * 100)) : 0}%` }"
                  />
                </div>
              </div>
            </div>
          </section>

          <section class="rounded-xl border border-ds-hairline bg-ds-surface p-4 space-y-3.5">
            <h3 class="text-sm font-semibold text-ds-primary flex items-center gap-1.5">
              <Star class="w-4 h-4 text-amber-400" />
              星级分布
            </h3>
            <div class="space-y-2.5">
              <div
                v-for="b in stats.rating_buckets"
                :key="b.stars"
                class="flex items-center gap-2.5 text-xs"
              >
                <span class="w-9 text-ds-secondary font-medium tabular-nums shrink-0">{{ b.stars }} 星</span>
                <div class="flex-1 h-2.5 rounded-full bg-ds-inset overflow-hidden">
                  <div
                    class="h-full rounded-full bg-amber-400 transition-all duration-300"
                    :style="{ width: `${b.count > 0 ? Math.max(3, Math.round((b.count / maxRatingCount) * 100)) : 0}%` }"
                  />
                </div>
                <span class="w-8 text-right font-mono text-ds-muted tabular-nums shrink-0">{{ b.count }}</span>
              </div>
            </div>
          </section>
        </div>

        <!-- Top Circles & Top Tags -->
        <div class="grid grid-cols-1 lg:grid-cols-2 gap-4">
          <section class="rounded-xl border border-ds-hairline bg-ds-surface p-4 space-y-3">
            <h3 class="text-sm font-semibold text-ds-primary flex items-center gap-1.5">
              <Users class="w-4 h-4 text-sky-500" />
              作品最多的社团 / 作者
            </h3>
            <div v-if="stats.top_circles.length === 0" class="text-xs text-ds-muted py-4 text-center">
              暂无社团或作者数据
            </div>
            <div v-else class="space-y-2">
              <button
                v-for="(c, idx) in stats.top_circles"
                :key="`${c.media_type}-${c.name}`"
                type="button"
                class="w-full text-left group space-y-1"
                @click="jumpToCircle(c.media_type, c.name)"
              >
                <div class="flex items-center justify-between gap-2 text-xs">
                  <span class="truncate text-ds-primary group-hover:text-ds-accent transition">
                    <span class="inline-block w-4 font-mono text-ds-muted">{{ idx + 1 }}</span>
                    {{ c.name }}
                    <span class="ml-1.5 text-[10px] px-1.5 py-0.5 rounded bg-ds-inset text-ds-muted">
                      {{ MEDIA_LABELS[c.media_type] }}
                    </span>
                  </span>
                  <span class="font-mono text-ds-muted tabular-nums shrink-0">{{ c.count }}</span>
                </div>
                <div class="h-1.5 rounded-full bg-ds-inset overflow-hidden">
                  <div
                    class="h-full rounded-full bg-sky-500/75 transition-all duration-300"
                    :style="{ width: `${Math.max(4, Math.round((c.count / maxCircleCount) * 100))}%` }"
                  />
                </div>
              </button>
            </div>
          </section>

          <section class="rounded-xl border border-ds-hairline bg-ds-surface p-4 space-y-3">
            <h3 class="text-sm font-semibold text-ds-primary flex items-center gap-1.5">
              <TagIcon class="w-4 h-4 text-amber-500" />
              常用标签 Top 12
            </h3>
            <div v-if="stats.top_tags.length === 0" class="text-xs text-ds-muted py-4 text-center">
              暂无自定义标签数据
            </div>
            <div v-else class="flex flex-wrap gap-2">
              <button
                v-for="t in stats.top_tags"
                :key="`${t.media_type}-${t.name}`"
                type="button"
                class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg border text-xs transition hover:opacity-85"
                :class="tagPillClass('tag')"
                @click="jumpToTag(t.media_type, t.name)"
              >
                <span>{{ t.name }}</span>
                <span class="text-[10px] opacity-70">{{ MEDIA_LABELS[t.media_type] }}</span>
                <span class="font-mono text-[10px] opacity-80">{{ t.count }}</span>
              </button>
            </div>
          </section>
        </div>
      </template>
    </div>
  </div>
</template>
