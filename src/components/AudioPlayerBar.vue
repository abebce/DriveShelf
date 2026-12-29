<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { convertFileSrc } from '@tauri-apps/api/core'
import {
  Captions,
  ExternalLink,
  ListMusic,
  Pause,
  Play,
  Repeat,
  Repeat1,
  SkipBack,
  SkipForward,
  Volume2,
  VolumeX,
  X,
} from 'lucide-vue-next'
import type { AudioManifest, AudioProgress } from '../types'
import { findActiveCueIndex, formatDuration } from '../utils/reader'

const props = defineProps<{
  manifest: AudioManifest
  initialProgress?: AudioProgress | null
  coverVersion?: number
}>()

const emit = defineEmits<{
  close: []
  saveProgress: [progress: AudioProgress]
  openExternal: [absPath: string]
}>()

const audioEl = ref<HTMLAudioElement | null>(null)
const currentTrackIdx = ref(
  Math.max(0, Math.min(props.initialProgress?.track ?? 0, Math.max(0, props.manifest.tracks.length - 1))),
)
const isPlaying = ref(false)
const currentTime = ref(props.initialProgress?.time ?? 0)
const duration = ref(0)
const volume = ref(0.9)
const muted = ref(false)
const rates = [0.75, 1, 1.25, 1.5, 2]
const rateIdx = ref(1)
const loopOne = ref(false)
const showTracks = ref(false)
const showSubtitles = ref(false)
const subtitleListEl = ref<HTMLElement | null>(null)

const currentTrack = computed(() => props.manifest.tracks[currentTrackIdx.value] ?? null)
const currentSrc = computed(() =>
  currentTrack.value ? convertFileSrc(currentTrack.value.abs_path) : '',
)
const activeCueIndex = computed(() =>
  currentTrack.value ? findActiveCueIndex(currentTrack.value.subtitles, currentTime.value * 1000) : -1,
)
const activeCueText = computed(() =>
  activeCueIndex.value >= 0 ? currentTrack.value?.subtitles[activeCueIndex.value]?.text ?? '' : '',
)

let lastSavedAt = 0
let pendingSeekTime: number | null = props.initialProgress?.time ?? null

watch(
  () => props.manifest.item_id,
  () => {
    currentTrackIdx.value = Math.max(
      0,
      Math.min(props.initialProgress?.track ?? 0, Math.max(0, props.manifest.tracks.length - 1)),
    )
    pendingSeekTime = props.initialProgress?.time ?? null
    nextTick(() => {
      if (audioEl.value) {
        audioEl.value.playbackRate = rates[rateIdx.value]
        audioEl.value.volume = muted.value ? 0 : volume.value
        audioEl.value.play().catch(() => {})
      }
    })
  },
  { immediate: true },
)

watch(activeCueIndex, (idx) => {
  if (!showSubtitles.value || idx < 0) return
  nextTick(() => {
    const el = subtitleListEl.value?.querySelector(`[data-cue="${idx}"]`)
    el?.scrollIntoView({ behavior: 'smooth', block: 'center' })
  })
})

function persistProgress(force = false) {
  const now = Date.now()
  if (!force && now - lastSavedAt < 4000) return
  lastSavedAt = now
  emit('saveProgress', {
    track: currentTrackIdx.value,
    total: props.manifest.tracks.length,
    time: Math.floor(currentTime.value),
  })
}

function onLoadedMetadata() {
  const el = audioEl.value
  if (!el) return
  duration.value = el.duration || 0
  el.playbackRate = rates[rateIdx.value]
  el.volume = muted.value ? 0 : volume.value
  if (pendingSeekTime != null && pendingSeekTime > 0 && pendingSeekTime < duration.value - 2) {
    el.currentTime = pendingSeekTime
  }
  pendingSeekTime = null
  el.play().catch(() => {})
}

function onTimeUpdate() {
  if (!audioEl.value) return
  currentTime.value = audioEl.value.currentTime
  persistProgress(false)
}

function onEnded() {
  if (loopOne.value && audioEl.value) {
    audioEl.value.currentTime = 0
    audioEl.value.play().catch(() => {})
    return
  }
  if (currentTrackIdx.value + 1 < props.manifest.tracks.length) {
    selectTrack(currentTrackIdx.value + 1)
  } else {
    isPlaying.value = false
    persistProgress(true)
  }
}

function togglePlay() {
  const el = audioEl.value
  if (!el) return
  if (el.paused) el.play().catch(() => {})
  else el.pause()
}

function selectTrack(idx: number) {
  if (idx < 0 || idx >= props.manifest.tracks.length) return
  pendingSeekTime = null
  currentTrackIdx.value = idx
  currentTime.value = 0
  persistProgress(true)
  nextTick(() => {
    if (audioEl.value) {
      audioEl.value.load()
      audioEl.value.play().catch(() => {})
    }
  })
}

function seekTo(sec: number) {
  if (!audioEl.value) return
  audioEl.value.currentTime = Math.max(0, Math.min(sec, duration.value || sec))
  currentTime.value = audioEl.value.currentTime
}

function cycleRate() {
  rateIdx.value = (rateIdx.value + 1) % rates.length
  if (audioEl.value) audioEl.value.playbackRate = rates[rateIdx.value]
}

function onVolumeInput(val: number) {
  volume.value = val
  muted.value = val === 0
  if (audioEl.value) audioEl.value.volume = val
}

function toggleMute() {
  muted.value = !muted.value
  if (audioEl.value) audioEl.value.volume = muted.value ? 0 : volume.value
}

function handleClose() {
  persistProgress(true)
  emit('close')
}

onBeforeUnmount(() => {
  persistProgress(true)
})
</script>

<template>
  <div class="shrink-0 border-t border-ds-hairline bg-ds-surface relative z-30">
    <!-- Expandable Tracks / Subtitles Panel -->
    <div
      v-if="showTracks || showSubtitles"
      class="absolute bottom-full right-4 mb-2 w-96 max-h-80 rounded-xl border border-ds-subtle bg-ds-surface shadow-2xl flex flex-col overflow-hidden"
    >
      <div class="px-3.5 py-2.5 border-b border-ds-hairline flex items-center justify-between text-xs font-medium text-ds-primary">
        <span>
          {{ showSubtitles ? `台本字幕 (${currentTrack?.subtitles.length ?? 0} 行)` : `分轨列表 (${manifest.tracks.length} 轨)` }}
        </span>
        <button
          type="button"
          class="p-1 rounded hover:bg-ds-hover text-ds-muted hover:text-ds-primary transition"
          @click="showTracks = false; showSubtitles = false"
        >
          <X class="w-3.5 h-3.5" />
        </button>
      </div>

      <!-- Subtitle View -->
      <div
        v-if="showSubtitles"
        ref="subtitleListEl"
        class="flex-1 overflow-y-auto p-2 space-y-1 text-xs"
      >
        <div
          v-if="!currentTrack || currentTrack.subtitles.length === 0"
          class="py-8 text-center text-ds-muted"
        >
          当前音轨未匹配到 .lrc / .vtt / .srt 台本文件
        </div>
        <button
          v-for="(cue, idx) in currentTrack?.subtitles ?? []"
          :key="idx"
          :data-cue="idx"
          type="button"
          class="w-full text-left px-2.5 py-1.5 rounded-lg transition flex gap-2"
          :class="
            idx === activeCueIndex
              ? 'bg-[var(--accent-soft)] text-ds-accent font-medium'
              : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'
          "
          @click="seekTo(cue.start_ms / 1000)"
        >
          <span class="font-mono text-[10px] opacity-60 shrink-0 pt-0.5">
            {{ formatDuration(cue.start_ms / 1000) }}
          </span>
          <span class="whitespace-pre-line select-text">{{ cue.text }}</span>
        </button>
      </div>

      <!-- Track List View -->
      <div v-else class="flex-1 overflow-y-auto divide-y divide-ds-hairline text-xs">
        <button
          v-for="t in manifest.tracks"
          :key="t.index"
          type="button"
          class="w-full text-left px-3 py-2 flex items-center justify-between gap-2 transition"
          :class="
            t.index === currentTrackIdx
              ? 'bg-[var(--accent-soft)] text-ds-accent font-medium'
              : 'hover:bg-ds-hover text-ds-secondary hover:text-ds-primary'
          "
          @click="selectTrack(t.index)"
        >
          <span class="truncate">{{ t.index + 1 }}. {{ t.name }}</span>
          <span
            v-if="t.subtitles.length > 0"
            class="text-[10px] px-1.5 py-0.5 rounded bg-ds-inset text-ds-muted border border-ds-hairline shrink-0"
          >
            字幕
          </span>
        </button>
      </div>
    </div>

    <!-- Live Single-line Subtitle Ticker -->
    <div
      v-if="activeCueText"
      class="px-4 py-1 text-center text-xs bg-ds-inset border-b border-ds-hairline text-ds-accent truncate select-text"
    >
      {{ activeCueText }}
    </div>

    <!-- Main Mini Bar -->
    <div class="h-16 px-4 flex items-center gap-4">
      <audio
        ref="audioEl"
        :src="currentSrc"
        @loadedmetadata="onLoadedMetadata"
        @timeupdate="onTimeUpdate"
        @play="isPlaying = true"
        @pause="isPlaying = false"
        @ended="onEnded"
      />

      <!-- Cover & Track Info -->
      <div class="flex items-center gap-3 w-64 min-w-0">
        <div class="w-12 h-9 rounded-lg overflow-hidden bg-ds-inset border border-ds-hairline shrink-0 flex items-center justify-center text-[10px] text-ds-muted">
          <img
            v-if="manifest.cover_abs"
            :src="`${convertFileSrc(manifest.cover_abs)}?v=${props.coverVersion ?? 0}`"
            :alt="manifest.title"
            class="w-full h-full object-contain"
          />
          <span v-else>ASMR</span>
        </div>
        <div class="min-w-0">
          <div class="text-xs font-medium truncate text-ds-primary">{{ currentTrack?.name ?? manifest.title }}</div>
          <div class="text-[11px] text-ds-muted truncate">
            {{ manifest.title }} · {{ currentTrackIdx + 1 }}/{{ manifest.tracks.length }}
          </div>
        </div>
      </div>

      <!-- Playback Controls & Scrubber -->
      <div class="flex-1 flex flex-col items-center gap-1 min-w-0">
        <div class="flex items-center gap-2">
          <button
            type="button"
            class="p-1 rounded hover:bg-ds-hover text-ds-secondary disabled:opacity-35 transition"
            :disabled="currentTrackIdx <= 0"
            @click="selectTrack(currentTrackIdx - 1)"
          >
            <SkipBack class="w-4 h-4" />
          </button>
          <button
            type="button"
            class="w-8 h-8 rounded-full bg-ds-accent hover:bg-ds-accent-hover text-white flex items-center justify-center transition"
            @click="togglePlay"
          >
            <Pause v-if="isPlaying" class="w-4 h-4" />
            <Play v-else class="w-4 h-4 ml-0.5 fill-current" />
          </button>
          <button
            type="button"
            class="p-1 rounded hover:bg-ds-hover text-ds-secondary disabled:opacity-35 transition"
            :disabled="currentTrackIdx >= manifest.tracks.length - 1"
            @click="selectTrack(currentTrackIdx + 1)"
          >
            <SkipForward class="w-4 h-4" />
          </button>
        </div>

        <div class="w-full max-w-xl flex items-center gap-2 text-[11px] font-mono text-ds-muted">
          <span class="w-11 text-right">{{ formatDuration(currentTime) }}</span>
          <input
            type="range"
            min="0"
            :max="duration || 100"
            step="0.5"
            :value="currentTime"
            class="flex-1 h-1 accent-[var(--accent)] cursor-pointer"
            @input="seekTo(Number(($event.target as HTMLInputElement).value))"
          />
          <span class="w-11">{{ formatDuration(duration) }}</span>
        </div>
      </div>

      <!-- Right Utility Controls -->
      <div class="flex items-center gap-1.5 text-xs shrink-0">
        <button
          type="button"
          class="px-2 py-1 rounded-md border border-ds-subtle hover:bg-ds-hover text-ds-secondary font-mono text-[11px] transition"
          title="切换倍速"
          @click="cycleRate"
        >
          {{ rates[rateIdx] }}x
        </button>

        <button
          type="button"
          class="p-1.5 rounded-md hover:bg-ds-hover transition"
          :class="loopOne ? 'text-ds-accent' : 'text-ds-secondary'"
          :title="loopOne ? '单轨循环' : '顺序播放'"
          @click="loopOne = !loopOne"
        >
          <Repeat1 v-if="loopOne" class="w-4 h-4" />
          <Repeat v-else class="w-4 h-4" />
        </button>

        <button
          type="button"
          class="p-1.5 rounded-md hover:bg-ds-hover transition"
          :class="showSubtitles ? 'text-ds-accent bg-[var(--accent-soft)]' : 'text-ds-secondary'"
          title="同步台本字幕"
          @click="showSubtitles = !showSubtitles; if (showSubtitles) showTracks = false"
        >
          <Captions class="w-4 h-4" />
        </button>

        <button
          type="button"
          class="p-1.5 rounded-md hover:bg-ds-hover transition"
          :class="showTracks ? 'text-ds-accent bg-[var(--accent-soft)]' : 'text-ds-secondary'"
          title="分轨列表"
          @click="showTracks = !showTracks; if (showTracks) showSubtitles = false"
        >
          <ListMusic class="w-4 h-4" />
        </button>

        <div class="flex items-center gap-1 pl-1">
          <button type="button" class="p-1 text-ds-secondary hover:text-ds-primary" @click="toggleMute">
            <VolumeX v-if="muted || volume === 0" class="w-4 h-4" />
            <Volume2 v-else class="w-4 h-4" />
          </button>
          <input
            type="range"
            min="0"
            max="1"
            step="0.05"
            :value="muted ? 0 : volume"
            class="w-16 h-1 accent-[var(--accent)] cursor-pointer"
            @input="onVolumeInput(Number(($event.target as HTMLInputElement).value))"
          />
        </div>

        <button
          v-if="currentTrack"
          type="button"
          class="p-1.5 rounded-md hover:bg-ds-hover text-ds-secondary transition"
          title="用外部播放器打开当前音轨"
          @click="emit('openExternal', currentTrack.abs_path)"
        >
          <ExternalLink class="w-4 h-4" />
        </button>

        <button
          type="button"
          class="p-1.5 rounded-md hover:bg-ds-hover text-ds-muted hover:text-ds-primary transition"
          title="关闭播放条"
          @click="handleClose"
        >
          <X class="w-4 h-4" />
        </button>
      </div>
    </div>
  </div>
</template>
