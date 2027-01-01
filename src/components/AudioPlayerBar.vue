<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { convertFileSrc } from '@tauri-apps/api/core'
import {
  Captions,
  ChevronLeft,
  ChevronRight,
  ExternalLink,
  Film,
  Headphones,
  Image as ImageIcon,
  ListMusic,
  Maximize2,
  Minimize2,
  PanelRight,
  Pause,
  Play,
  Repeat,
  Repeat1,
  SkipBack,
  SkipForward,
  Timer,
  Volume2,
  VolumeX,
  X,
} from 'lucide-vue-next'
import type { AudioManifest, AudioProgress, AudioTrack } from '../types'
import { findActiveCueIndex, formatDuration } from '../utils/reader'

const props = defineProps<{
  manifest: AudioManifest
  initialProgress?: AudioProgress | null
  coverVersion?: number
  minimized?: boolean
}>()

const emit = defineEmits<{
  close: []
  'update:minimized': [value: boolean]
  saveProgress: [progress: AudioProgress]
  openExternal: [absPath: string]
}>()

const INLINE_VIDEO_EXTS = new Set(['mp4', 'm4v', 'webm'])
const EXTERNAL_VIDEO_EXTS = new Set(['mkv', 'mov', 'avi', 'wmv', 'flv', 'ts'])
const SLEEP_PRESETS = [15, 30, 60] as const

const audioEl = ref<HTMLAudioElement | null>(null)
const videoEl = ref<HTMLVideoElement | null>(null)
const stageEl = ref<HTMLElement | null>(null)
const scriptListEl = ref<HTMLElement | null>(null)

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
const videoError = ref(false)
const isFullscreen = ref(false)

// Theater UI state
const showSidebar = ref(true)
const sidebarTab = ref<'tracks' | 'gallery'>('tracks')
const activeImageIdx = ref<number | null>(null)
const showSleepMenu = ref(false)
const sleepRemainingSec = ref(0)
const sleepNotice = ref('')
let sleepInterval: ReturnType<typeof setInterval> | null = null

const isMinimized = computed(() => Boolean(props.minimized))
const galleryImages = computed(() => props.manifest.images ?? [])
const hasGallery = computed(() => galleryImages.value.length > 0)

function trackExt(track: AudioTrack | null): string {
  if (!track) return ''
  if (track.ext) return track.ext.toLowerCase()
  const dot = track.abs_path.lastIndexOf('.')
  return dot >= 0 ? track.abs_path.slice(dot + 1).toLowerCase() : ''
}

const currentTrack = computed(() => props.manifest.tracks[currentTrackIdx.value] ?? null)
const currentExt = computed(() => trackExt(currentTrack.value))
const currentSrc = computed(() =>
  currentTrack.value ? convertFileSrc(currentTrack.value.abs_path) : '',
)

const isInlineVideo = computed(() => INLINE_VIDEO_EXTS.has(currentExt.value))
const isExternalOnlyVideo = computed(() => EXTERNAL_VIDEO_EXTS.has(currentExt.value))
const hasExternalSubs = computed(() => (currentTrack.value?.subtitles.length ?? 0) > 0)

const formatBadge = computed(() => {
  if (isInlineVideo.value || isExternalOnlyVideo.value) return '视频字幕'
  if (hasExternalSubs.value) return '同步台本'
  return '音频'
})

const activeMediaEl = computed<HTMLMediaElement | null>(() => {
  if (isExternalOnlyVideo.value) return null
  return isInlineVideo.value ? videoEl.value : audioEl.value
})

const activeCueIndex = computed(() =>
  currentTrack.value ? findActiveCueIndex(currentTrack.value.subtitles, currentTime.value * 1000) : -1,
)
const activeCueText = computed(() =>
  activeCueIndex.value >= 0 ? currentTrack.value?.subtitles[activeCueIndex.value]?.text ?? '' : '',
)
const sleepLabel = computed(() =>
  sleepRemainingSec.value > 0 ? formatDuration(sleepRemainingSec.value) : '',
)

const activeImageUrl = computed(() =>
  activeImageIdx.value != null && galleryImages.value[activeImageIdx.value]
    ? convertFileSrc(galleryImages.value[activeImageIdx.value])
    : '',
)

let lastSavedAt = 0
let pendingSeekTime: number | null = props.initialProgress?.time ?? null

function applyMediaPrefs(el: HTMLMediaElement | null) {
  if (!el) return
  el.playbackRate = rates[rateIdx.value]
  el.volume = muted.value ? 0 : volume.value
}

watch(
  () => props.manifest.item_id,
  () => {
    currentTrackIdx.value = Math.max(
      0,
      Math.min(props.initialProgress?.track ?? 0, Math.max(0, props.manifest.tracks.length - 1)),
    )
    pendingSeekTime = props.initialProgress?.time ?? null
    currentTime.value = pendingSeekTime ?? 0
    duration.value = 0
    videoError.value = false
    sleepNotice.value = ''
    activeImageIdx.value = null
    sidebarTab.value = 'tracks'
    nextTick(() => {
      const el = activeMediaEl.value
      applyMediaPrefs(el)
      el?.play().catch(() => {})
    })
  },
  { immediate: true },
)

watch(activeCueIndex, (idx) => {
  if (isMinimized.value || idx < 0) return
  nextTick(() => {
    const el = scriptListEl.value?.querySelector(`[data-cue="${idx}"]`)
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
  const el = activeMediaEl.value
  if (!el) return
  videoError.value = false
  duration.value = el.duration || 0
  applyMediaPrefs(el)
  if (pendingSeekTime != null && pendingSeekTime > 0 && pendingSeekTime < duration.value - 2) {
    el.currentTime = pendingSeekTime
  }
  pendingSeekTime = null
  el.play().catch(() => {})
}

function onMediaError() {
  if (isInlineVideo.value) {
    videoError.value = true
    isPlaying.value = false
  }
}

function onTimeUpdate() {
  const el = activeMediaEl.value
  if (!el) return
  currentTime.value = el.currentTime
  persistProgress(false)
}

function onPlay() {
  isPlaying.value = true
  sleepNotice.value = ''
}

function onPause() {
  isPlaying.value = false
}

function onEnded() {
  if (loopOne.value && activeMediaEl.value) {
    activeMediaEl.value.currentTime = 0
    activeMediaEl.value.play().catch(() => {})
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
  const el = activeMediaEl.value
  if (!el) {
    if (currentTrack.value && isExternalOnlyVideo.value) {
      openTrackExternal(currentTrack.value)
    }
    return
  }
  if (el.paused) el.play().catch(() => {})
  else el.pause()
}

function selectTrack(idx: number) {
  if (idx < 0 || idx >= props.manifest.tracks.length) return
  pendingSeekTime = null
  currentTrackIdx.value = idx
  currentTime.value = 0
  duration.value = 0
  videoError.value = false
  sleepNotice.value = ''
  persistProgress(true)
  nextTick(() => {
    const el = activeMediaEl.value
    if (el) {
      el.load()
      applyMediaPrefs(el)
      el.play().catch(() => {})
    }
  })
}

function openTrackExternal(track: AudioTrack) {
  // Pause internal playback so audio does not double up with PotPlayer/mpv
  activeMediaEl.value?.pause()
  currentTrackIdx.value = track.index
  persistProgress(true)
  emit('openExternal', track.abs_path)
}

function seekTo(sec: number) {
  const el = activeMediaEl.value
  if (!el) return
  el.currentTime = Math.max(0, Math.min(sec, duration.value || sec))
  currentTime.value = el.currentTime
}

function skipBy(deltaSec: number) {
  seekTo(currentTime.value + deltaSec)
}

function cycleRate() {
  rateIdx.value = (rateIdx.value + 1) % rates.length
  applyMediaPrefs(activeMediaEl.value)
}

function onVolumeInput(val: number) {
  volume.value = Math.max(0, Math.min(1, val))
  muted.value = volume.value === 0
  applyMediaPrefs(activeMediaEl.value)
}

function toggleMute() {
  muted.value = !muted.value
  applyMediaPrefs(activeMediaEl.value)
}

function setMinimized(val: boolean) {
  showSleepMenu.value = false
  if (val && document.fullscreenElement) {
    document.exitFullscreen().catch(() => {})
  }
  emit('update:minimized', val)
}

async function toggleFullscreen() {
  const target = stageEl.value
  if (!target) return
  if (document.fullscreenElement) {
    await document.exitFullscreen().catch(() => {})
  } else {
    await target.requestFullscreen().catch(() => {})
  }
}

function onFullscreenChange() {
  isFullscreen.value = document.fullscreenElement === stageEl.value
}

function stepGallery(delta: -1 | 1) {
  if (activeImageIdx.value == null || galleryImages.value.length === 0) return
  const next = activeImageIdx.value + delta
  if (next >= 0 && next < galleryImages.value.length) {
    activeImageIdx.value = next
  }
}

// --- Sleep Timer ---
function clearSleepTimer() {
  if (sleepInterval) {
    clearInterval(sleepInterval)
    sleepInterval = null
  }
  sleepRemainingSec.value = 0
}

function setSleepMinutes(minutes: number) {
  clearSleepTimer()
  showSleepMenu.value = false
  sleepNotice.value = ''
  if (minutes <= 0) return
  sleepRemainingSec.value = minutes * 60
  sleepInterval = setInterval(() => {
    sleepRemainingSec.value -= 1
    if (sleepRemainingSec.value <= 0) {
      clearSleepTimer()
      activeMediaEl.value?.pause()
      persistProgress(true)
      sleepNotice.value = '睡眠定时已到，已暂停播放'
    }
  }, 1000)
}

function handleKeydown(e: KeyboardEvent) {
  if (isMinimized.value) return
  const target = e.target as HTMLElement | null
  if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA')) return

  if (e.key === 'Escape') {
    if (activeImageIdx.value != null) {
      activeImageIdx.value = null
      return
    }
    if (showSleepMenu.value) {
      showSleepMenu.value = false
      return
    }
    setMinimized(true)
    return
  }

  if (activeImageIdx.value != null) {
    if (e.key === 'ArrowLeft') {
      e.preventDefault()
      stepGallery(-1)
    } else if (e.key === 'ArrowRight') {
      e.preventDefault()
      stepGallery(1)
    }
    return
  }

  if (e.key === ' ') {
    e.preventDefault()
    togglePlay()
  } else if (e.key === 'ArrowLeft') {
    e.preventDefault()
    skipBy(-5)
  } else if (e.key === 'ArrowRight') {
    e.preventDefault()
    skipBy(5)
  } else if (e.key === 'ArrowUp') {
    e.preventDefault()
    onVolumeInput(volume.value + 0.05)
  } else if (e.key === 'ArrowDown') {
    e.preventDefault()
    onVolumeInput(volume.value - 0.05)
  }
}

function handleClose() {
  clearSleepTimer()
  if (document.fullscreenElement) {
    document.exitFullscreen().catch(() => {})
  }
  persistProgress(true)
  emit('close')
}

onMounted(() => {
  document.addEventListener('fullscreenchange', onFullscreenChange)
  window.addEventListener('keydown', handleKeydown)
})

onBeforeUnmount(() => {
  clearSleepTimer()
  document.removeEventListener('fullscreenchange', onFullscreenChange)
  window.removeEventListener('keydown', handleKeydown)
  persistProgress(true)
})
</script>

<template>
  <!-- Pure Audio Element (when track is audio-only; kept mounted across minimize/expand!) -->
  <audio
    v-if="!isInlineVideo && !isExternalOnlyVideo"
    ref="audioEl"
    :src="currentSrc"
    @loadedmetadata="onLoadedMetadata"
    @timeupdate="onTimeUpdate"
    @play="onPlay"
    @pause="onPause"
    @ended="onEnded"
  />

  <!-- Full ASMR Theater Overlay (kept mounted off-layout when minimized so <video> NEVER stops or reloads!) -->
  <div
    :class="
      isMinimized
        ? 'fixed right-0 bottom-0 w-px h-px opacity-0 pointer-events-none overflow-hidden'
        : 'fixed inset-0 z-[55] bg-[#090a0d] text-[#e2e8f0] flex flex-col select-none'
    "
  >
    <!-- Top Solid Header Bar -->
    <header class="h-11 px-4 bg-[#111318] border-b border-white/[0.1] flex items-center justify-between gap-3 shrink-0">
      <div class="flex items-center gap-2.5 min-w-0">
        <Film v-if="isInlineVideo || isExternalOnlyVideo" class="w-4 h-4 text-[#60a5fa] shrink-0" aria-hidden="true" />
        <Headphones v-else class="w-4 h-4 text-[#60a5fa] shrink-0" aria-hidden="true" />
        <h2 class="text-sm font-medium text-white truncate">{{ manifest.title }}</h2>
        <span class="px-1.5 py-0.5 rounded bg-white/[0.08] text-[10px] text-[#cbd5e1] shrink-0">
          {{ formatBadge }}
        </span>
        <span class="text-xs text-[#94a3b8] ds-num shrink-0">
          {{ currentTrackIdx + 1 }}/{{ manifest.tracks.length }}
        </span>
      </div>

      <div class="flex items-center gap-1 shrink-0">
        <button
          v-if="currentTrack"
          type="button"
          class="inline-flex items-center gap-1.5 px-2.5 h-7 rounded-md bg-white/[0.07] hover:bg-white/[0.13] text-xs text-[#e2e8f0] transition-colors"
          title="使用 PotPlayer / 外部播放器打开当前文件"
          @click="openTrackExternal(currentTrack)"
        >
          <ExternalLink class="w-3.5 h-3.5" aria-hidden="true" />
          <span>外部播放</span>
        </button>

        <button
          type="button"
          class="p-1.5 rounded-md transition-colors"
          :class="showSidebar ? 'bg-white/[0.1] text-white' : 'text-[#94a3b8] hover:text-white hover:bg-white/[0.08]'"
          :title="showSidebar ? '收起侧栏' : '展开分轨与图集'"
          :aria-label="showSidebar ? '收起侧栏' : '展开侧栏'"
          @click="showSidebar = !showSidebar"
        >
          <PanelRight class="w-4 h-4" aria-hidden="true" />
        </button>

        <button
          type="button"
          class="inline-flex items-center gap-1 px-2.5 h-7 rounded-md text-xs text-[#cbd5e1] hover:text-white hover:bg-white/[0.08] transition-colors"
          title="收起到后台播放（Esc），声音不中断"
          @click="setMinimized(true)"
        >
          <Minimize2 class="w-3.5 h-3.5" aria-hidden="true" />
          <span>后台播放</span>
        </button>

        <button
          type="button"
          class="p-1.5 rounded-md text-[#94a3b8] hover:text-rose-300 hover:bg-rose-500/20 transition-colors"
          title="关闭 ASMR 播放器"
          aria-label="关闭播放器"
          @click="handleClose"
        >
          <X class="w-4 h-4" aria-hidden="true" />
        </button>
      </div>
    </header>

    <!-- Main Body: Stage + Right Sidebar -->
    <div class="flex-1 min-h-0 flex overflow-hidden">
      <!-- Primary Stage -->
      <div
        ref="stageEl"
        class="flex-1 min-w-0 relative bg-[#090a0d] flex flex-col items-center justify-center overflow-hidden"
      >
        <!-- Inline Video Surface (stays mounted when minimized so playback never drops!) -->
        <video
          v-if="isInlineVideo"
          ref="videoEl"
          :src="currentSrc"
          playsinline
          :class="
            activeImageIdx != null || videoError
              ? 'w-px h-px opacity-0 pointer-events-none absolute'
              : 'w-full h-full object-contain cursor-pointer bg-black'
          "
          @loadedmetadata="onLoadedMetadata"
          @error="onMediaError"
          @timeupdate="onTimeUpdate"
          @play="onPlay"
          @pause="onPause"
          @ended="onEnded"
          @click="togglePlay"
          @dblclick="toggleFullscreen"
        />

        <!-- Bundled CG Lightbox Overlay (watch CGs while ASMR plays!) -->
        <div
          v-if="activeImageIdx != null && activeImageUrl"
          class="absolute inset-0 z-20 bg-[#090a0d] flex flex-col items-center justify-center"
        >
          <img
            :src="activeImageUrl"
            :alt="`附带图集 ${activeImageIdx + 1}`"
            class="max-w-full max-h-full object-contain select-none"
          />
          <button
            type="button"
            class="absolute top-3 right-3 px-2.5 py-1 rounded-md bg-[#111318] border border-white/[0.14] text-xs text-white hover:bg-[#1a1f2b] transition-colors"
            @click="activeImageIdx = null"
          >
            返回画面
          </button>
          <button
            v-if="activeImageIdx > 0"
            type="button"
            aria-label="上一张图"
            class="absolute left-3 top-1/2 -translate-y-1/2 p-2 rounded-full bg-[#111318]/90 border border-white/[0.14] text-white hover:bg-[#1a1f2b] transition-colors"
            @click="stepGallery(-1)"
          >
            <ChevronLeft class="w-4 h-4" aria-hidden="true" />
          </button>
          <button
            v-if="activeImageIdx < galleryImages.length - 1"
            type="button"
            aria-label="下一张图"
            class="absolute right-3 top-1/2 -translate-y-1/2 p-2 rounded-full bg-[#111318]/90 border border-white/[0.14] text-white hover:bg-[#1a1f2b] transition-colors"
            @click="stepGallery(1)"
          >
            <ChevronRight class="w-4 h-4" aria-hidden="true" />
          </button>
          <div class="absolute bottom-3 px-2.5 py-0.5 rounded bg-[#111318] border border-white/[0.12] text-[11px] ds-num text-[#cbd5e1]">
            {{ activeImageIdx + 1 }} / {{ galleryImages.length }}
          </div>
        </div>

        <!-- External-Only Video OR Codec Error Fallback -->
        <div
          v-else-if="isExternalOnlyVideo || videoError"
          class="max-w-md px-6 text-center space-y-4"
        >
          <div class="w-48 aspect-video mx-auto rounded-lg overflow-hidden bg-[#111318] border border-white/[0.1] flex items-center justify-center">
            <img
              v-if="manifest.cover_abs"
              :src="`${convertFileSrc(manifest.cover_abs)}?v=${props.coverVersion ?? 0}`"
              :alt="manifest.title"
              class="w-full h-full object-contain"
            />
            <Film v-else class="w-10 h-10 text-[#64748b]" aria-hidden="true" />
          </div>
          <div class="space-y-1">
            <p class="text-sm font-medium text-white truncate">{{ currentTrack?.name }}</p>
            <p class="text-xs text-[#94a3b8]">
              {{ videoError ? '内置播放器不支持该视频编码，请直接用外部播放器观看。' : '当前为外部视频格式，建议用 PotPlayer / mpv 观看字幕。' }}
            </p>
          </div>
          <button
            v-if="currentTrack"
            type="button"
            class="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg bg-[#3b82f6] hover:bg-[#2563eb] text-white text-xs font-medium transition-colors"
            @click="openTrackExternal(currentTrack)"
          >
            <ExternalLink class="w-3.5 h-3.5" aria-hidden="true" />
            <span>用 PotPlayer / 外部播放器打开</span>
          </button>
        </div>

        <!-- Pure Audio + Synchronized Script Theater -->
        <div
          v-else-if="!isInlineVideo && hasExternalSubs"
          class="w-full h-full flex flex-col items-center overflow-hidden"
        >
          <div
            ref="scriptListEl"
            class="w-full max-w-2xl flex-1 overflow-y-auto px-8 py-14 space-y-4"
          >
            <button
              v-for="(cue, idx) in currentTrack?.subtitles ?? []"
              :key="idx"
              :data-cue="idx"
              type="button"
              class="w-full text-left px-4 py-2.5 rounded-lg transition-colors flex items-baseline gap-4"
              :class="
                idx === activeCueIndex
                  ? 'bg-white/[0.08] text-white'
                  : 'text-[#64748b] hover:text-[#cbd5e1] hover:bg-white/[0.04]'
              "
              @click="seekTo(cue.start_ms / 1000)"
            >
              <span class="ds-num text-[11px] opacity-60 shrink-0 w-12">
                {{ formatDuration(cue.start_ms / 1000) }}
              </span>
              <span
                class="whitespace-pre-line leading-relaxed select-text"
                :class="idx === activeCueIndex ? 'text-base font-medium' : 'text-sm'"
              >
                {{ cue.text }}
              </span>
            </button>
          </div>
        </div>

        <!-- Pure Audio Without Subtitles Stage -->
        <div
          v-else-if="!isInlineVideo"
          class="max-w-lg px-6 text-center space-y-5"
        >
          <div class="w-72 aspect-[4/3] mx-auto rounded-xl overflow-hidden bg-[#111318] border border-white/[0.1] shadow-2xl flex items-center justify-center">
            <img
              v-if="manifest.cover_abs"
              :src="`${convertFileSrc(manifest.cover_abs)}?v=${props.coverVersion ?? 0}`"
              :alt="manifest.title"
              class="w-full h-full object-contain"
            />
            <Headphones v-else class="w-12 h-12 text-[#64748b]" aria-hidden="true" />
          </div>
          <div class="space-y-1">
            <p class="text-sm font-medium text-white">{{ currentTrack?.name ?? manifest.title }}</p>
            <p class="text-xs text-[#94a3b8]">未检测到外挂台本（.lrc / .vtt / .srt）</p>
          </div>
          <div class="flex items-center justify-center gap-2">
            <button
              v-if="hasGallery"
              type="button"
              class="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-white/[0.08] hover:bg-white/[0.14] text-xs text-white transition-colors"
              @click="showSidebar = true; sidebarTab = 'gallery'; activeImageIdx = 0"
            >
              <ImageIcon class="w-3.5 h-3.5" aria-hidden="true" />
              <span>浏览附带图集（{{ galleryImages.length }}）</span>
            </button>
            <button
              type="button"
              class="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-white/[0.08] hover:bg-white/[0.14] text-xs text-[#e2e8f0] transition-colors"
              @click="setMinimized(true)"
            >
              <Minimize2 class="w-3.5 h-3.5" aria-hidden="true" />
              <span>收起到后台听</span>
            </button>
          </div>
        </div>

        <!-- External Subtitle Overlay on Inline Video (when both mp4 AND .lrc/.srt exist) -->
        <div
          v-if="isInlineVideo && !videoError && activeImageIdx == null && activeCueText"
          class="pointer-events-none absolute inset-x-8 bottom-5 flex justify-center"
        >
          <span class="px-4 py-1.5 rounded-md bg-black/80 text-white text-sm leading-relaxed text-center max-w-3xl">
            {{ activeCueText }}
          </span>
        </div>

        <!-- Sleep Notice Toast Inside Stage -->
        <div
          v-if="sleepNotice"
          role="status"
          aria-live="polite"
          class="absolute top-3 px-3 py-1 rounded-md bg-[#111318] border border-white/[0.14] text-xs text-[#e2e8f0]"
        >
          {{ sleepNotice }}
        </div>
      </div>

      <!-- Right Sidebar: Tracks & Bundled CG Gallery -->
      <aside
        v-if="showSidebar"
        class="w-72 shrink-0 bg-[#111318] border-l border-white/[0.1] flex flex-col overflow-hidden"
      >
        <div class="px-3 py-2 border-b border-white/[0.08] flex items-center gap-1 shrink-0">
          <button
            type="button"
            class="flex-1 py-1.5 rounded-md text-xs font-medium inline-flex items-center justify-center gap-1.5 transition-colors"
            :class="sidebarTab === 'tracks' ? 'bg-white/[0.1] text-white' : 'text-[#94a3b8] hover:text-white hover:bg-white/[0.05]'"
            @click="sidebarTab = 'tracks'"
          >
            <ListMusic class="w-3.5 h-3.5" aria-hidden="true" />
            <span>分轨 <span class="ds-num opacity-75">{{ manifest.tracks.length }}</span></span>
          </button>
          <button
            v-if="hasGallery"
            type="button"
            class="flex-1 py-1.5 rounded-md text-xs font-medium inline-flex items-center justify-center gap-1.5 transition-colors"
            :class="sidebarTab === 'gallery' ? 'bg-white/[0.1] text-white' : 'text-[#94a3b8] hover:text-white hover:bg-white/[0.05]'"
            @click="sidebarTab = 'gallery'"
          >
            <ImageIcon class="w-3.5 h-3.5" aria-hidden="true" />
            <span>图集 <span class="ds-num opacity-75">{{ galleryImages.length }}</span></span>
          </button>
        </div>

        <!-- Track List -->
        <div v-if="sidebarTab === 'tracks'" class="flex-1 overflow-y-auto p-1.5 space-y-0.5">
          <div
            v-for="t in manifest.tracks"
            :key="t.index"
            class="group flex items-center gap-1 rounded-lg transition-colors"
            :class="t.index === currentTrackIdx ? 'bg-[#3b82f6]/18 text-white' : 'text-[#cbd5e1] hover:bg-white/[0.06]'"
          >
            <button
              type="button"
              class="flex-1 min-w-0 px-2.5 py-2 text-left flex items-center gap-2 text-xs"
              :title="t.name"
              @click="selectTrack(t.index)"
            >
              <span
                class="ds-num text-[10px] w-4 shrink-0 text-right"
                :class="t.index === currentTrackIdx ? 'text-[#60a5fa] font-semibold' : 'text-[#64748b]'"
              >
                {{ t.index + 1 }}
              </span>
              <span class="truncate flex-1">{{ t.name }}</span>
              <span
                v-if="t.subtitles.length > 0"
                class="text-[9px] px-1 py-0.5 rounded bg-white/[0.08] text-[#93c5fd] shrink-0"
              >
                台本
              </span>
              <span
                v-else-if="t.ext"
                class="text-[9px] uppercase ds-num px-1 py-0.5 rounded bg-white/[0.06] text-[#94a3b8] shrink-0"
              >
                {{ t.ext }}
              </span>
            </button>
            <button
              type="button"
              class="p-1.5 mr-1 rounded text-[#64748b] opacity-0 group-hover:opacity-100 hover:text-white hover:bg-white/[0.1] transition-opacity shrink-0"
              title="用外部播放器打开此轨"
              aria-label="用外部播放器打开此轨"
              @click.stop="openTrackExternal(t)"
            >
              <ExternalLink class="w-3 h-3" aria-hidden="true" />
            </button>
          </div>
        </div>

        <!-- Bundled CG Gallery Grid -->
        <div v-else class="flex-1 overflow-y-auto p-2 grid grid-cols-2 gap-2 content-start">
          <button
            v-for="(imgPath, idx) in galleryImages"
            :key="imgPath"
            type="button"
            class="aspect-square rounded-lg overflow-hidden bg-[#090a0d] border transition-colors"
            :class="activeImageIdx === idx ? 'border-[#3b82f6] ring-1 ring-[#3b82f6]' : 'border-white/[0.08] hover:border-white/25'"
            @click="activeImageIdx = idx"
          >
            <img
              :src="convertFileSrc(imgPath)"
              :alt="`CG ${idx + 1}`"
              loading="lazy"
              class="w-full h-full object-cover"
            />
          </button>
        </div>
      </aside>
    </div>

    <!-- Bottom Theater Control Deck -->
    <footer class="h-16 px-4 bg-[#111318] border-t border-white/[0.1] flex items-center gap-4 shrink-0 relative">
      <!-- Sleep Timer Popover -->
      <div
        v-if="showSleepMenu"
        class="absolute bottom-full right-24 mb-2 w-40 rounded-lg border border-white/[0.14] bg-[#161921] shadow-2xl p-1 space-y-0.5 text-xs z-30"
        role="menu"
        aria-label="睡眠定时"
      >
        <div class="px-2 py-1 text-[11px] text-[#94a3b8] flex items-center justify-between">
          <span>睡眠定时</span>
          <span v-if="sleepRemainingSec > 0" class="ds-num text-[#60a5fa]">{{ sleepLabel }}</span>
        </div>
        <button
          v-for="min in SLEEP_PRESETS"
          :key="min"
          type="button"
          role="menuitem"
          class="w-full px-2.5 py-1.5 rounded text-left text-[#e2e8f0] hover:bg-white/[0.08] transition-colors"
          @click="setSleepMinutes(min)"
        >
          {{ min }} 分钟后暂停
        </button>
        <button
          v-if="sleepRemainingSec > 0"
          type="button"
          role="menuitem"
          class="w-full px-2.5 py-1.5 rounded text-left text-rose-300 hover:bg-rose-500/20 transition-colors"
          @click="setSleepMinutes(0)"
        >
          取消定时
        </button>
      </div>

      <!-- Left: Current Track Name -->
      <div class="w-56 min-w-0">
        <div class="text-xs font-medium text-white truncate">{{ currentTrack?.name ?? manifest.title }}</div>
        <div class="text-[11px] text-[#94a3b8] ds-num">
          第 {{ currentTrackIdx + 1 }} / {{ manifest.tracks.length }} 轨
        </div>
      </div>

      <!-- Center: Transport & Scrubber -->
      <div class="flex-1 flex flex-col items-center gap-1 min-w-0">
        <div class="flex items-center gap-2">
          <button
            type="button"
            aria-label="上一轨"
            class="p-1 rounded hover:bg-white/[0.1] text-[#cbd5e1] disabled:opacity-35 transition-colors"
            :disabled="currentTrackIdx <= 0"
            @click="selectTrack(currentTrackIdx - 1)"
          >
            <SkipBack class="w-4 h-4" aria-hidden="true" />
          </button>
          <button
            type="button"
            :aria-label="isPlaying ? '暂停' : '播放'"
            class="w-8 h-8 rounded-full bg-[#3b82f6] hover:bg-[#2563eb] text-white flex items-center justify-center transition-colors"
            @click="togglePlay"
          >
            <Pause v-if="isPlaying" class="w-4 h-4" aria-hidden="true" />
            <Play v-else class="w-4 h-4 ml-0.5 fill-current" aria-hidden="true" />
          </button>
          <button
            type="button"
            aria-label="下一轨"
            class="p-1 rounded hover:bg-white/[0.1] text-[#cbd5e1] disabled:opacity-35 transition-colors"
            :disabled="currentTrackIdx >= manifest.tracks.length - 1"
            @click="selectTrack(currentTrackIdx + 1)"
          >
            <SkipForward class="w-4 h-4" aria-hidden="true" />
          </button>
        </div>

        <div class="w-full max-w-2xl flex items-center gap-2 text-[11px] ds-num text-[#94a3b8]">
          <span class="w-11 text-right">{{ formatDuration(currentTime) }}</span>
          <input
            type="range"
            aria-label="播放进度"
            min="0"
            :max="duration || 100"
            step="0.5"
            :value="currentTime"
            class="flex-1 h-1 accent-[#3b82f6] cursor-pointer"
            @input="seekTo(Number(($event.target as HTMLInputElement).value))"
          />
          <span class="w-11">{{ formatDuration(duration) }}</span>
        </div>
      </div>

      <!-- Right: Rate, Loop, Sleep Timer, Volume, Fullscreen -->
      <div class="flex items-center gap-1.5 shrink-0">
        <button
          type="button"
          class="px-2 py-1 rounded border border-white/[0.14] hover:bg-white/[0.08] text-[#e2e8f0] ds-num text-[11px] transition-colors"
          title="切换倍速"
          @click="cycleRate"
        >
          {{ rates[rateIdx] }}x
        </button>

        <button
          type="button"
          class="p-1.5 rounded hover:bg-white/[0.08] transition-colors"
          :class="loopOne ? 'text-[#60a5fa]' : 'text-[#cbd5e1]'"
          :title="loopOne ? '单轨循环' : '顺序连播'"
          :aria-label="loopOne ? '单轨循环' : '顺序连播'"
          @click="loopOne = !loopOne"
        >
          <Repeat1 v-if="loopOne" class="w-4 h-4" aria-hidden="true" />
          <Repeat v-else class="w-4 h-4" aria-hidden="true" />
        </button>

        <button
          type="button"
          class="px-1.5 py-1 rounded hover:bg-white/[0.08] transition-colors inline-flex items-center gap-1"
          :class="sleepRemainingSec > 0 || showSleepMenu ? 'text-[#60a5fa] bg-white/[0.08]' : 'text-[#cbd5e1]'"
          title="睡眠定时"
          aria-label="睡眠定时"
          @click="showSleepMenu = !showSleepMenu"
        >
          <Timer class="w-4 h-4" aria-hidden="true" />
          <span v-if="sleepRemainingSec > 0" class="ds-num text-[11px]">{{ sleepLabel }}</span>
        </button>

        <div class="flex items-center gap-1 pl-0.5">
          <button
            type="button"
            class="p-1 text-[#cbd5e1] hover:text-white transition-colors"
            :aria-label="muted || volume === 0 ? '取消静音' : '静音'"
            @click="toggleMute"
          >
            <VolumeX v-if="muted || volume === 0" class="w-4 h-4" aria-hidden="true" />
            <Volume2 v-else class="w-4 h-4" aria-hidden="true" />
          </button>
          <input
            type="range"
            aria-label="音量"
            min="0"
            max="1"
            step="0.05"
            :value="muted ? 0 : volume"
            class="w-16 h-1 accent-[#3b82f6] cursor-pointer"
            @input="onVolumeInput(Number(($event.target as HTMLInputElement).value))"
          />
        </div>

        <button
          v-if="isInlineVideo && !videoError"
          type="button"
          class="p-1.5 rounded hover:bg-white/[0.08] text-[#cbd5e1] hover:text-white transition-colors"
          :title="isFullscreen ? '退出全屏' : '全屏观看'"
          :aria-label="isFullscreen ? '退出全屏' : '全屏观看'"
          @click="toggleFullscreen"
        >
          <Minimize2 v-if="isFullscreen" class="w-4 h-4" aria-hidden="true" />
          <Maximize2 v-else class="w-4 h-4" aria-hidden="true" />
        </button>
      </div>
    </footer>
  </div>

  <!-- Minimized Compact Background Bar (ONLY shown when user clicks 后台播放) -->
  <div v-if="isMinimized" class="shrink-0 border-t border-ds-hairline bg-ds-surface relative z-30">
    <div
      v-if="activeCueText || sleepNotice"
      class="px-4 py-1 text-center text-xs bg-ds-inset border-b border-ds-hairline truncate select-text"
      :class="activeCueText ? 'text-ds-accent' : 'text-ds-secondary'"
      role="status"
      aria-live="polite"
    >
      {{ activeCueText || sleepNotice }}
    </div>

    <div class="h-14 px-4 flex items-center gap-4">
      <button
        type="button"
        class="flex items-center gap-3 w-64 min-w-0 text-left rounded-lg hover:bg-ds-hover/70 p-1 -ml-1 transition-colors"
        title="点击回到 ASMR 播放界面"
        @click="setMinimized(false)"
      >
        <div class="w-11 h-8 rounded-md overflow-hidden bg-ds-inset border border-ds-hairline shrink-0 flex items-center justify-center text-[10px] text-ds-muted">
          <img
            v-if="manifest.cover_abs"
            :src="`${convertFileSrc(manifest.cover_abs)}?v=${props.coverVersion ?? 0}`"
            :alt="manifest.title"
            width="44"
            height="32"
            class="w-full h-full object-contain"
          />
          <span v-else>ASMR</span>
        </div>
        <div class="min-w-0">
          <div class="text-xs font-medium truncate text-ds-primary">{{ currentTrack?.name ?? manifest.title }}</div>
          <div class="text-[11px] text-ds-muted truncate">
            {{ manifest.title }} · <span class="ds-num">{{ currentTrackIdx + 1 }}/{{ manifest.tracks.length }}</span>
          </div>
        </div>
      </button>

      <div class="flex-1 flex items-center gap-3 min-w-0">
        <div class="flex items-center gap-1 shrink-0">
          <button
            type="button"
            aria-label="上一轨"
            class="p-1 rounded hover:bg-ds-hover text-ds-secondary disabled:opacity-35 transition-colors"
            :disabled="currentTrackIdx <= 0"
            @click="selectTrack(currentTrackIdx - 1)"
          >
            <SkipBack class="w-4 h-4" aria-hidden="true" />
          </button>
          <button
            type="button"
            :aria-label="isPlaying ? '暂停' : '播放'"
            class="w-7 h-7 rounded-full bg-ds-accent hover:bg-ds-accent-hover text-white flex items-center justify-center transition-colors"
            @click="togglePlay"
          >
            <Pause v-if="isPlaying" class="w-3.5 h-3.5" aria-hidden="true" />
            <Play v-else class="w-3.5 h-3.5 ml-0.5 fill-current" aria-hidden="true" />
          </button>
          <button
            type="button"
            aria-label="下一轨"
            class="p-1 rounded hover:bg-ds-hover text-ds-secondary disabled:opacity-35 transition-colors"
            :disabled="currentTrackIdx >= manifest.tracks.length - 1"
            @click="selectTrack(currentTrackIdx + 1)"
          >
            <SkipForward class="w-4 h-4" aria-hidden="true" />
          </button>
        </div>

        <div class="flex-1 max-w-xl flex items-center gap-2 text-[11px] ds-num text-ds-muted">
          <span class="w-11 text-right">{{ formatDuration(currentTime) }}</span>
          <input
            type="range"
            aria-label="播放进度"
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

      <div class="flex items-center gap-1.5 shrink-0">
        <span v-if="sleepRemainingSec > 0" class="text-[11px] ds-num text-ds-accent inline-flex items-center gap-1">
          <Timer class="w-3.5 h-3.5" aria-hidden="true" />
          {{ sleepLabel }}
        </span>

        <button
          type="button"
          class="inline-flex items-center gap-1 px-2.5 py-1 rounded-md bg-[var(--accent-soft)] text-ds-accent text-xs font-medium hover:opacity-90 transition-opacity"
          @click="setMinimized(false)"
        >
          <Captions v-if="!isInlineVideo && hasExternalSubs" class="w-3.5 h-3.5" aria-hidden="true" />
          <Maximize2 v-else class="w-3.5 h-3.5" aria-hidden="true" />
          <span>展开观看</span>
        </button>

        <button
          v-if="currentTrack"
          type="button"
          class="p-1.5 rounded-md hover:bg-ds-hover text-ds-secondary transition-colors"
          title="用外部播放器打开"
          aria-label="用外部播放器打开"
          @click="openTrackExternal(currentTrack)"
        >
          <ExternalLink class="w-4 h-4" aria-hidden="true" />
        </button>

        <button
          type="button"
          class="p-1.5 rounded-md hover:bg-ds-hover text-ds-muted hover:text-ds-primary transition-colors"
          title="关闭"
          aria-label="关闭播放条"
          @click="handleClose"
        >
          <X class="w-4 h-4" aria-hidden="true" />
        </button>
      </div>
    </div>
  </div>
</template>
