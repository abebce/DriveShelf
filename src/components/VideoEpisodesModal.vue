<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { Film, LayoutGrid, List, Play, Search, X } from 'lucide-vue-next'
import type { VideoEpisode, VideoManifest, VideoProgress } from '../types'

const props = defineProps<{
  manifest: VideoManifest
  initialProgress?: VideoProgress | null
}>()

const emit = defineEmits<{
  close: []
  playEpisode: [episode: VideoEpisode]
}>()

const viewMode = ref<'grid' | 'list'>('grid')
const keyword = ref('')
const currentEpisodeIdx = ref<number | null>(props.initialProgress?.episode ?? null)

const filteredEpisodes = computed(() => {
  const kw = keyword.value.trim().toLowerCase()
  if (!kw) return props.manifest.episodes
  return props.manifest.episodes.filter(
    (e) => e.label.toLowerCase().includes(kw) || e.file_name.toLowerCase().includes(kw),
  )
})

const resumeEpisode = computed(() => {
  if (props.manifest.episodes.length === 0) return null
  if (currentEpisodeIdx.value != null && props.manifest.episodes[currentEpisodeIdx.value]) {
    return props.manifest.episodes[currentEpisodeIdx.value]
  }
  return props.manifest.episodes[0]
})

function handlePlay(ep: VideoEpisode) {
  currentEpisodeIdx.value = ep.index
  emit('playEpisode', ep)
}

function handleKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') emit('close')
}

onMounted(() => window.addEventListener('keydown', handleKeydown))
onBeforeUnmount(() => window.removeEventListener('keydown', handleKeydown))
</script>

<template>
  <div
    class="fixed inset-0 z-50 bg-black/70 backdrop-blur-sm flex items-center justify-center p-6"
    @click.self="emit('close')"
  >
    <div
      class="w-full max-w-4xl max-h-[85vh] rounded-2xl border border-ds-subtle bg-ds-surface shadow-2xl flex flex-col overflow-hidden"
    >
      <!-- Header -->
      <header class="px-5 py-4 border-b border-ds-hairline flex items-center gap-3 bg-ds-sidebar/60">
        <div class="w-9 h-9 rounded-lg bg-[var(--accent-soft)] text-ds-accent flex items-center justify-center shrink-0">
          <Film class="w-5 h-5" />
        </div>
        <div class="min-w-0 flex-1">
          <h2 class="text-base font-bold truncate text-ds-primary select-text">{{ manifest.title }}</h2>
          <div class="text-xs text-ds-secondary mt-0.5">
            {{ manifest.category === 'movie' ? '电影' : '电视剧' }} · 共 {{ manifest.episodes.length }} 集
            <span v-if="currentEpisodeIdx != null" class="text-amber-500 dark:text-amber-400 font-medium ml-2">
              上次看到：{{ manifest.episodes[currentEpisodeIdx]?.label ?? `第 ${currentEpisodeIdx + 1} 集` }}
            </span>
          </div>
        </div>

        <button
          v-if="resumeEpisode"
          type="button"
          class="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg bg-ds-accent hover:bg-ds-accent-hover text-white text-xs font-semibold shrink-0 transition"
          @click="handlePlay(resumeEpisode)"
        >
          <Play class="w-3.5 h-3.5 fill-current" />
          {{ currentEpisodeIdx != null ? `继续播放 ${resumeEpisode.label}` : `播放 ${resumeEpisode.label}` }}
        </button>

        <button
          type="button"
          class="p-1.5 rounded-lg hover:bg-ds-hover text-ds-muted hover:text-ds-primary transition"
          title="关闭 (Esc)"
          @click="emit('close')"
        >
          <X class="w-5 h-5" />
        </button>
      </header>

      <!-- Sub Toolbar -->
      <div class="px-5 py-2.5 border-b border-ds-hairline flex items-center gap-3 bg-ds-inset/50">
        <div class="relative flex-1 max-w-xs">
          <Search class="w-3.5 h-3.5 text-ds-muted absolute left-2.5 top-1/2 -translate-y-1/2" />
          <input
            v-model="keyword"
            placeholder="快速定位集数或文件名..."
            class="w-full pl-8 pr-2.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-surface text-xs text-ds-primary placeholder-ds-muted focus:outline-none focus:border-ds-accent"
          />
        </div>
        <div class="ml-auto flex rounded-lg border border-ds-subtle overflow-hidden bg-ds-surface">
          <button
            type="button"
            class="px-2.5 py-1 text-xs inline-flex items-center gap-1 transition"
            :class="viewMode === 'grid' ? 'bg-[var(--accent-soft)] text-ds-accent font-medium' : 'text-ds-secondary hover:bg-ds-hover'"
            @click="viewMode = 'grid'"
          >
            <LayoutGrid class="w-3.5 h-3.5" />
            选集网格
          </button>
          <button
            type="button"
            class="px-2.5 py-1 text-xs inline-flex items-center gap-1 transition"
            :class="viewMode === 'list' ? 'bg-[var(--accent-soft)] text-ds-accent font-medium' : 'text-ds-secondary hover:bg-ds-hover'"
            @click="viewMode = 'list'"
          >
            <List class="w-3.5 h-3.5" />
            文件列表
          </button>
        </div>
      </div>

      <!-- Episodes Body -->
      <div class="flex-1 overflow-y-auto p-5">
        <div v-if="filteredEpisodes.length === 0" class="py-12 text-center text-sm text-ds-muted">
          没有匹配的视频文件
        </div>

        <!-- Compact Episode Grid (No file size) -->
        <div
          v-else-if="viewMode === 'grid'"
          class="grid grid-cols-3 sm:grid-cols-4 md:grid-cols-6 gap-2.5"
        >
          <button
            v-for="ep in filteredEpisodes"
            :key="ep.index"
            type="button"
            class="px-3 py-2.5 rounded-lg border text-left transition flex items-center justify-between gap-1 group"
            :class="
              ep.index === currentEpisodeIdx
                ? 'border-ds-accent bg-[var(--accent-soft)] text-ds-accent font-semibold'
                : currentEpisodeIdx != null && ep.index < currentEpisodeIdx
                  ? 'border-ds-hairline bg-ds-inset/60 text-ds-muted hover:border-ds-subtle hover:text-ds-primary'
                  : 'border-ds-hairline bg-ds-surface text-ds-primary hover:border-ds-accent/60 hover:bg-ds-hover'
            "
            :title="ep.file_name"
            @click="handlePlay(ep)"
          >
            <span class="text-xs truncate">{{ ep.label }}</span>
            <Play class="w-3 h-3 opacity-0 group-hover:opacity-100 text-ds-accent shrink-0 transition" />
          </button>
        </div>

        <!-- Detailed List (No file size) -->
        <div v-else class="divide-y divide-ds-hairline rounded-xl border border-ds-hairline overflow-hidden bg-ds-inset/40">
          <button
            v-for="ep in filteredEpisodes"
            :key="ep.index"
            type="button"
            class="w-full px-3.5 py-2.5 text-left flex items-center gap-3 text-xs transition"
            :class="
              ep.index === currentEpisodeIdx
                ? 'bg-[var(--accent-soft)] text-ds-accent font-medium'
                : 'text-ds-primary hover:bg-ds-hover'
            "
            @click="handlePlay(ep)"
          >
            <span class="w-20 font-medium shrink-0">{{ ep.label }}</span>
            <span class="flex-1 truncate font-mono text-ds-secondary">{{ ep.file_name }}</span>
            <Play class="w-3.5 h-3.5 text-ds-accent shrink-0" />
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
