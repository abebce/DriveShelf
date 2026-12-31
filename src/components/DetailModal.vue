<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { convertFileSrc } from '@tauri-apps/api/core'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { open } from '@tauri-apps/plugin-dialog'
import {
  BookOpen,
  BookText,
  Check,
  ChevronDown,
  ChevronRight,
  Clock,
  Crop,
  Film,
  FolderOpen,
  Gamepad2,
  GripVertical,
  Headphones,
  ImagePlus,
  Layers,
  ListVideo,
  MessageSquareText,
  Play,
  Plus,
  RefreshCw,
  Settings2,
  Tag as TagIcon,
  Trash2,
  Unlink,
  X,
} from 'lucide-vue-next'
import StarRating from './StarRating.vue'
import type { Item, ItemUpdate, Tag, TagNamespace } from '../types'
import {
  formatLastPlayed,
  formatPlayTime,
  formatTag,
  getTagCategoriesForMedia,
  normalizeNamespace,
  reorderWithinList,
  tagDotClass,
  tagPillClass,
} from '../utils/format'
import { computeDetailCoverBox, getCoverFrameSpec, type CoverDimensions } from '../utils/cover'
import {
  parseAudioProgress,
  parseComicProgress,
  parseNovelProgress,
  parseVideoProgress,
} from '../utils/reader'

const IMAGE_EXT_RE = /\.(png|jpe?g|webp|gif|bmp)$/i

const props = defineProps<{
  item: Item
  allTags: Tag[]
  coverVersion: number
  initialCoverSize?: CoverDimensions | null
  localeEmulatorConfigured: boolean
  suppressed?: boolean
  isRunning?: boolean
  loadExecutables: (itemId: string) => Promise<string[]>
  loadComicVolumes?: (itemId: string) => Promise<Item[]>
  loadComicFolderVolumes?: (itemId: string) => Promise<string[]>
  appendCandidates?: Item[]
}>()

const emit = defineEmits<{
  close: []
  save: [itemId: string, payload: ItemUpdate, silent?: boolean]
  open: [item: Item]
  openComicVolume: [item: Item, volumeIndex: number]
  reorderComicVolumes: [collectionId: string, childIds: string[]]
  reorderComicFolderVolumes: [itemId: string, volumeNames: string[]]
  appendComicVolumes: [collectionId: string, itemIds: string[]]
  removeComicVolume: [collectionId: string, childId: string]
  splitComicCollection: [collectionId: string]
  openEpisodes: [item: Item]
  openFolder: [itemId: string]
  deleteComic: [itemId: string]
  deleteComicVolume: [collectionId: string, childId: string]
  regenerateCover: [itemId: string]
  openCoverCrop: [item: Item]
  setCoverFile: [itemId: string, imagePath: string]
  setCoverBytes: [itemId: string, bytes: Uint8Array]
  toggleTag: [itemId: string, rawTag: string]
  jumpTag: [rawTag: string]
  setRating: [itemId: string, rating: number | null]
  setCleared: [itemId: string, cleared: boolean]
  notifyError: [message: string]
}>()

const title = ref('')
const category = ref<'movie' | 'series'>('movie')
const externalCode = ref('')
const summary = ref('')
const launchTarget = ref('')
const useLocaleEmulator = ref(false)

const reviewSaveState = ref<'idle' | 'dirty' | 'saving' | 'saved'>('idle')
let reviewTimer: ReturnType<typeof setTimeout> | null = null
let activeItemId = ''

// Cover drag state
const isDraggingCover = ref(false)
const coverBusy = ref(false)
const coverLoadFailed = ref(false)
const coverNaturalSize = ref<CoverDimensions | null>(
  props.item.cover_abs ? (props.initialCoverSize ?? null) : null,
)

// Game launch settings (collapsed by default)
const showLaunchSettings = ref(false)
const exeCandidates = ref<string[]>([])
const loadingExes = ref(false)

// Comic multi-volume list & management
const comicVolumes = ref<{ id?: string; title: string; rawName?: string }[]>([])
const loadingVolumes = ref(false)
const confirmSplit = ref(false)
const confirmRemoveVolId = ref<string | null>(null)
const deleteConfirm = ref<
  | null
  | { kind: 'item' }
  | { kind: 'volume'; childId: string; title: string; rawName: string }
>(null)
const deletingComic = ref(false)
const showAppendPicker = ref(false)
const appendSearch = ref('')
const appendSelectedIds = ref<string[]>([])

const filteredAppendCandidates = computed(() => {
  const kw = appendSearch.value.trim().toLowerCase()
  const list = (props.appendCandidates ?? []).filter(
    (it) =>
      it.media_type === 'comic' &&
      !it.is_collection &&
      !it.parent_id &&
      it.id !== props.item.id &&
      (it.volume_count ?? 0) < 2,
  )
  if (!kw) return list.slice(0, 40)
  return list
    .filter((it) => it.title.toLowerCase().includes(kw) || it.rel_path.toLowerCase().includes(kw))
    .slice(0, 40)
})

function toggleAppendSelect(itemId: string) {
  const idx = appendSelectedIds.value.indexOf(itemId)
  if (idx >= 0) appendSelectedIds.value.splice(idx, 1)
  else appendSelectedIds.value.push(itemId)
}

function submitAppendVolumes() {
  if (appendSelectedIds.value.length === 0) return
  emit('appendComicVolumes', props.item.id, [...appendSelectedIds.value])
  appendSelectedIds.value = []
  appendSearch.value = ''
  showAppendPicker.value = false
}

function handleRemoveVolume(childId: string) {
  if (confirmRemoveVolId.value !== childId) {
    confirmRemoveVolId.value = childId
    return
  }
  confirmRemoveVolId.value = null
  emit('removeComicVolume', props.item.id, childId)
}

function openDeleteItemConfirm() {
  if (props.item.media_type !== 'comic') return
  deleteConfirm.value = { kind: 'item' }
}

function openDeleteVolumeConfirm(vol: { id?: string; title: string; rawName?: string }) {
  if (!vol.id) return
  confirmRemoveVolId.value = null
  deleteConfirm.value = {
    kind: 'volume',
    childId: vol.id,
    title: vol.title,
    rawName: vol.rawName ?? vol.title,
  }
}

function cancelDeleteConfirm() {
  if (deletingComic.value) return
  deleteConfirm.value = null
}

function submitDeleteConfirm() {
  if (!deleteConfirm.value || deletingComic.value) return
  const target = deleteConfirm.value
  deletingComic.value = true
  if (target.kind === 'item') {
    emit('deleteComic', props.item.id)
  } else {
    emit('deleteComicVolume', props.item.id, target.childId)
  }
  // 异步删除完成后若对话框仍停留在当前项（例如失败或删除合集内单卷），恢复按钮状态
  window.setTimeout(() => {
    deletingComic.value = false
    deleteConfirm.value = null
  }, 400)
}

const isMultiVolumeComic = computed(
  () =>
    props.item.media_type === 'comic' &&
    (Boolean(props.item.is_collection) || (props.item.volume_count ?? 0) > 1),
)

async function refreshComicVolumes(item: Item) {
  comicVolumes.value = []
  confirmSplit.value = false
  confirmRemoveVolId.value = null
  deleteConfirm.value = null
  deletingComic.value = false
  showAppendPicker.value = false
  appendSelectedIds.value = []
  appendSearch.value = ''
  if (item.media_type !== 'comic') return
  if (!item.is_collection && (item.volume_count ?? 0) <= 1) return
  loadingVolumes.value = true
  try {
    if (item.is_collection && props.loadComicVolumes) {
      const children = await props.loadComicVolumes(item.id)
      comicVolumes.value = children.map((c) => ({ id: c.id, title: c.title, rawName: c.rel_path }))
    } else if (props.loadComicFolderVolumes) {
      const names = await props.loadComicFolderVolumes(item.id)
      comicVolumes.value = names.map((name) => ({ title: name, rawName: name }))
    }
  } finally {
    loadingVolumes.value = false
  }
}

watch(
  () => props.item.volume_count,
  () => {
    if (props.item.id === activeItemId && isMultiVolumeComic.value) {
      refreshComicVolumes(props.item)
    }
  },
)

// Pointer Drag-to-Reorder for Comic Volumes (avoids conflict with Tauri file drag-drop)
const volDragIndex = ref<number | null>(null)
const volDropIndex = ref<number | null>(null)
let volDragStartY = 0
let volDragActivated = false
let volDragJustFinished = false
let volPendingIdx: number | null = null

function startVolumeDrag(idx: number, e: PointerEvent) {
  if (e.button !== 0 || comicVolumes.value.length <= 1) return
  volPendingIdx = idx
  volDragStartY = e.clientY
  volDragActivated = false
  window.addEventListener('pointermove', onVolumePointerMove)
  window.addEventListener('pointerup', onVolumePointerUp)
  window.addEventListener('pointercancel', onVolumePointerUp)
}

function onVolumePointerMove(e: PointerEvent) {
  if (volPendingIdx === null) return
  if (!volDragActivated) {
    if (Math.abs(e.clientY - volDragStartY) < 4) return
    volDragActivated = true
    volDragIndex.value = volPendingIdx
  }
  const el = document.elementFromPoint(e.clientX, e.clientY)?.closest('[data-vol-row-idx]') as HTMLElement | null
  if (el) {
    const targetIdx = Number(el.dataset.volRowIdx)
    if (Number.isFinite(targetIdx)) {
      volDropIndex.value = targetIdx
    }
  }
}

function onVolumePointerUp() {
  window.removeEventListener('pointermove', onVolumePointerMove)
  window.removeEventListener('pointerup', onVolumePointerUp)
  window.removeEventListener('pointercancel', onVolumePointerUp)

  if (volDragActivated && volDragIndex.value !== null && volDropIndex.value !== null) {
    const fromIdx = volDragIndex.value
    const toIdx = volDropIndex.value
    if (fromIdx !== toIdx) {
      const next = reorderWithinList(comicVolumes.value, fromIdx, toIdx)
      comicVolumes.value = next
      if (props.item.is_collection) {
        const ids = next.map((v) => v.id).filter((id): id is string => Boolean(id))
        if (ids.length === next.length) {
          emit('reorderComicVolumes', props.item.id, ids)
        }
      } else {
        emit(
          'reorderComicFolderVolumes',
          props.item.id,
          next.map((v) => v.title),
        )
      }
    }
    volDragJustFinished = true
    window.setTimeout(() => {
      volDragJustFinished = false
    }, 120)
  }

  volPendingIdx = null
  volDragIndex.value = null
  volDropIndex.value = null
  volDragActivated = false
}

function onVolumeTitleClick(idx: number) {
  if (volDragJustFinished) return
  emit('openComicVolume', props.item, idx)
}

function handleSplitCollection() {
  if (!confirmSplit.value) {
    confirmSplit.value = true
    return
  }
  confirmSplit.value = false
  emit('splitComicCollection', props.item.id)
}

const formattedPlayTime = computed(() => formatPlayTime(props.item.play_time_sec))

function toggleClearedStamp() {
  emit('setCleared', props.item.id, !props.item.is_cleared)
}

// Focused dropdown Tag input
const tagInput = ref('')
const tagDropdownOpen = ref(false)
const tagDropdownCategory = ref<'all' | TagNamespace>('all')
const tagCreateNs = ref<TagNamespace>('tag')
const highlightedIdx = ref(0)
const userNavigatedList = ref(false)
const tagBoxEl = ref<HTMLElement | null>(null)
const tagInputEl = ref<HTMLInputElement | null>(null)

const isMultiEpisodeVideo = computed(
  () => props.item.media_type === 'video' && (props.item.category === 'series' || props.item.file_count > 1),
)

const primaryActionLabel = computed(() => {
  switch (props.item.media_type) {
    case 'game':
      return '启动游戏'
    case 'comic':
      return '阅读漫画'
    case 'video':
      return isMultiEpisodeVideo.value ? `选集播放 (${props.item.file_count} 集)` : '播放视频'
    case 'audio':
      return '播放音声'
    case 'novel':
      return parseNovelProgress(props.item.progress_json) ? '继续阅读' : '开始阅读'
  }
})

const mediaIcon = computed(() => {
  switch (props.item.media_type) {
    case 'game':
      return Gamepad2
    case 'comic':
      return BookOpen
    case 'video':
      return Film
    case 'audio':
      return Headphones
    case 'novel':
      return BookText
  }
})

const coverPlaceholderClass = computed(
  () => getCoverFrameSpec(props.item.media_type).detailPlaceholderClass,
)

const coverUrl = computed(() =>
  props.item.cover_abs && !coverLoadFailed.value
    ? `${convertFileSrc(props.item.cover_abs)}?v=${props.coverVersion}`
    : null,
)

const detailCoverBox = computed(() => {
  if (!coverUrl.value || !coverNaturalSize.value) return null
  return computeDetailCoverBox(coverNaturalSize.value.w, coverNaturalSize.value.h)
})

const detailCoverStyle = computed(() => {
  if (!detailCoverBox.value) return undefined
  return {
    width: `${detailCoverBox.value.width}px`,
    height: `${detailCoverBox.value.height}px`,
  }
})

function onCoverLoad(e: Event) {
  const img = e.target as HTMLImageElement | null
  if (!img || img.naturalWidth <= 0 || img.naturalHeight <= 0) return
  coverNaturalSize.value = { w: img.naturalWidth, h: img.naturalHeight }
}

watch(
  () => [props.item.id, props.item.cover_abs, props.coverVersion] as const,
  ([newId, newCover], [oldId]) => {
    coverLoadFailed.value = false
    if (!newCover) {
      coverNaturalSize.value = null
    } else if (newId !== oldId) {
      coverNaturalSize.value = props.initialCoverSize ?? null
    }
  },
)

const isNovel = computed(() => props.item.media_type === 'novel')
const isGame = computed(() => props.item.media_type === 'game')
const formattedLastPlayed = computed(() => formatLastPlayed(props.item.last_opened_at))
const visibleTagCategories = computed(() => getTagCategoriesForMedia(props.item.media_type))
const novelFormatBadge = computed(() => {
  if (!isNovel.value) return null
  const ext = props.item.rel_path.split('.').pop()?.toLowerCase()
  if (ext === 'txt' || ext === 'epub' || ext === 'md' || ext === 'markdown' || ext === 'pdf') {
    return ext === 'markdown' ? 'MD' : ext.toUpperCase()
  }
  return null
})

const progressLabel = computed(() => {
  if (props.item.media_type === 'comic') {
    const p = parseComicProgress(props.item.progress_json)
    if (!p) return null
    if (isMultiVolumeComic.value && p.volume_index != null) {
      return `上次读到：第 ${p.volume_index + 1} 卷 · 总第 ${p.page + 1} / ${p.total} 页`
    }
    return `上次读到：第 ${p.page + 1} / ${p.total} 页`
  }
  if (props.item.media_type === 'audio') {
    const p = parseAudioProgress(props.item.progress_json)
    return p ? `上次听到：第 ${p.track + 1} / ${p.total} 轨` : null
  }
  if (props.item.media_type === 'video') {
    const p = parseVideoProgress(props.item.progress_json)
    return p ? `上次看到：${p.label ?? `第 ${p.episode + 1} 集`} / 共 ${p.total} 集` : null
  }
  if (props.item.media_type === 'novel') {
    const p = parseNovelProgress(props.item.progress_json)
    if (!p || p.total_chapters <= 0) return null
    return `上次读到：第 ${p.chapter + 1} / ${p.total_chapters} 章`
  }
  return null
})

// Tag autocomplete candidates (only tags not currently attached)
const itemTagKeys = computed(() => new Set(props.item.tags.map((t) => formatTag(t).toLowerCase())))

const filteredTagCandidates = computed(() => {
  const kw = tagInput.value.trim().toLowerCase()
  return props.allTags
    .filter((t) => !itemTagKeys.value.has(formatTag(t).toLowerCase()))
    .filter((t) => {
      if (tagDropdownCategory.value !== 'all') {
        if (normalizeNamespace(t.namespace) !== tagDropdownCategory.value) return false
      }
      if (!kw) return true
      return t.name.toLowerCase().includes(kw)
    })
    .slice(0, 30)
})

const availableCreateCategories = computed(() => {
  const clean = tagInput.value.trim().toLowerCase()
  if (!clean) return []
  return visibleTagCategories.value.filter(
    (cat) =>
      !props.allTags.some(
        (t) => normalizeNamespace(t.namespace) === cat.key && t.name.toLowerCase() === clean,
      ),
  )
})

const effectiveCreateNs = computed<TagNamespace>(() =>
  tagDropdownCategory.value === 'all' ? tagCreateNs.value : tagDropdownCategory.value,
)

watch(
  () => props.item.id,
  (newId, oldId) => {
    if (oldId && oldId !== newId) {
      flushAllPending(oldId)
    }
    activeItemId = newId
    syncFromItem(props.item)
    showLaunchSettings.value = false
    exeCandidates.value = []
    tagInput.value = ''
    tagDropdownOpen.value = false
    reviewSaveState.value = 'idle'
    refreshComicVolumes(props.item)
  },
  { immediate: true },
)

watch(
  () => [props.item.title, props.item.external_code, props.item.category, props.item.launch_target, props.item.launch_args],
  () => {
    if (props.item.id === activeItemId) {
      title.value = props.item.title
      category.value = props.item.category ?? (props.item.file_count > 1 ? 'series' : 'movie')
      externalCode.value = props.item.external_code ?? ''
      launchTarget.value = props.item.launch_target ?? ''
      useLocaleEmulator.value = props.item.launch_args === 'LE'
    }
  },
)

function syncFromItem(item: Item) {
  title.value = item.title
  category.value = item.category ?? (item.file_count > 1 ? 'series' : 'movie')
  externalCode.value = item.external_code ?? ''
  summary.value = item.summary ?? ''
  launchTarget.value = item.launch_target ?? ''
  useLocaleEmulator.value = item.launch_args === 'LE'
}

// --- Auto-save handlers ---
function saveTitle() {
  const clean = title.value.trim()
  if (!clean || clean === props.item.title) {
    title.value = props.item.title
    return
  }
  emit('save', props.item.id, { title: clean }, true)
}

function saveExternalCode() {
  const clean = externalCode.value.trim()
  if (clean === (props.item.external_code ?? '')) return
  emit('save', props.item.id, { external_code: clean }, true)
}

function setVideoCategory(next: 'movie' | 'series') {
  category.value = next
  emit('save', props.item.id, { category: next }, true)
}

function onReviewInput() {
  reviewSaveState.value = 'dirty'
  if (reviewTimer) clearTimeout(reviewTimer)
  const targetId = props.item.id
  reviewTimer = setTimeout(() => {
    commitReview(targetId)
  }, 700)
}

function commitReview(targetId = props.item.id) {
  if (reviewTimer) {
    clearTimeout(reviewTimer)
    reviewTimer = null
  }
  const orig = targetId === props.item.id ? (props.item.summary ?? '') : null
  if (orig !== null && summary.value === orig) {
    if (reviewSaveState.value === 'dirty' || reviewSaveState.value === 'saving') {
      reviewSaveState.value = 'saved'
    }
    return
  }
  reviewSaveState.value = 'saving'
  emit('save', targetId, { summary: summary.value }, true)
  setTimeout(() => {
    if (reviewSaveState.value === 'saving') reviewSaveState.value = 'saved'
  }, 250)
}

function flushAllPending(targetId = props.item.id) {
  const payload: ItemUpdate = {}
  let hasChanges = false

  if (targetId === props.item.id) {
    const cleanTitle = title.value.trim()
    if (cleanTitle && cleanTitle !== props.item.title) {
      payload.title = cleanTitle
      hasChanges = true
    }
    if (props.item.media_type === 'audio') {
      const cleanCode = externalCode.value.trim()
      if (cleanCode !== (props.item.external_code ?? '')) {
        payload.external_code = cleanCode
        hasChanges = true
      }
    }
    if (props.item.media_type === 'game') {
      const cleanLaunch = launchTarget.value.trim()
      if (cleanLaunch !== (props.item.launch_target ?? '')) {
        payload.launch_target = cleanLaunch
        hasChanges = true
      }
    }
  }

  if (reviewTimer) {
    clearTimeout(reviewTimer)
    reviewTimer = null
  }
  const origSummary = targetId === props.item.id ? (props.item.summary ?? '') : null
  if (reviewSaveState.value === 'dirty' || (origSummary !== null && summary.value !== origSummary)) {
    payload.summary = summary.value
    hasChanges = true
    reviewSaveState.value = 'saving'
  }

  if (hasChanges) {
    emit('save', targetId, payload, true)
  }
}

async function toggleLaunchPanel() {
  showLaunchSettings.value = !showLaunchSettings.value
  if (showLaunchSettings.value && exeCandidates.value.length === 0) {
    loadingExes.value = true
    try {
      exeCandidates.value = await props.loadExecutables(props.item.id)
    } finally {
      loadingExes.value = false
    }
  }
}

function saveLaunchTarget() {
  const clean = launchTarget.value.trim()
  if (clean === (props.item.launch_target ?? '')) return
  emit('save', props.item.id, { launch_target: clean }, true)
}

function toggleLocaleEmulator() {
  useLocaleEmulator.value = !useLocaleEmulator.value
  emit('save', props.item.id, { launch_args: useLocaleEmulator.value ? 'LE' : '' }, true)
}

// --- Focused Dropdown Tag Editor ---
function openTagDropdown() {
  tagDropdownOpen.value = true
  highlightedIdx.value = 0
  userNavigatedList.value = false
}

function selectTagCandidate(tag: Tag) {
  emit('toggleTag', props.item.id, formatTag(tag))
  tagInput.value = ''
  highlightedIdx.value = 0
  userNavigatedList.value = false
  tagInputEl.value?.focus()
}

function createAndAttachTag(ns: TagNamespace) {
  const clean = tagInput.value.trim()
  if (!clean) return
  const raw =
    ns === 'tag'
      ? clean.includes(':')
        ? `tag:${clean}`
        : clean
      : `${ns}:${clean}`
  emit('toggleTag', props.item.id, raw)
  tagInput.value = ''
  highlightedIdx.value = 0
  userNavigatedList.value = false
  tagInputEl.value?.focus()
}

function onTagInputKeydown(e: KeyboardEvent) {
  const list = filteredTagCandidates.value
  if (e.key === 'ArrowDown') {
    e.preventDefault()
    if (!tagDropdownOpen.value) tagDropdownOpen.value = true
    if (list.length > 0) {
      highlightedIdx.value = userNavigatedList.value ? (highlightedIdx.value + 1) % list.length : 0
      userNavigatedList.value = true
    }
  } else if (e.key === 'ArrowUp') {
    e.preventDefault()
    if (list.length > 0) {
      highlightedIdx.value = userNavigatedList.value
        ? (highlightedIdx.value - 1 + list.length) % list.length
        : list.length - 1
      userNavigatedList.value = true
    }
  } else if (e.key === 'Enter') {
    e.preventDefault()
    const clean = tagInput.value.trim()
    const exact = clean
      ? list.find((t) => t.name.toLowerCase() === clean.toLowerCase())
      : undefined
    if (exact) {
      selectTagCandidate(exact)
    } else if ((userNavigatedList.value || !clean) && list[highlightedIdx.value]) {
      selectTagCandidate(list[highlightedIdx.value])
    } else if (clean) {
      createAndAttachTag(effectiveCreateNs.value)
    }
  } else if (e.key === 'Escape') {
    e.stopPropagation()
    tagDropdownOpen.value = false
    tagInputEl.value?.blur()
  }
}

function onDocumentMousedown(e: MouseEvent) {
  if (tagDropdownOpen.value && tagBoxEl.value && !tagBoxEl.value.contains(e.target as Node)) {
    tagDropdownOpen.value = false
  }
}

// --- Manual Cover Import (File Picker + Native Drag-Drop + Clipboard Paste) ---
async function pickCoverFile() {
  const selected = await open({
    multiple: false,
    title: '选择封面图片',
    filters: [{ name: '图片文件', extensions: ['png', 'jpg', 'jpeg', 'webp', 'gif', 'bmp'] }],
  })
  if (typeof selected === 'string') {
    await importCoverPath(selected)
  }
}

async function importCoverPath(path: string) {
  if (!IMAGE_EXT_RE.test(path)) {
    emit('notifyError', '暂不支持该文件格式，请拖入 JPG / PNG / WebP / GIF / BMP 图片')
    return
  }
  coverBusy.value = true
  try {
    emit('setCoverFile', props.item.id, path)
  } finally {
    setTimeout(() => {
      coverBusy.value = false
    }, 300)
  }
}

async function blobToSupportedBytes(blob: Blob): Promise<Uint8Array> {
  const supported = ['image/png', 'image/jpeg', 'image/webp', 'image/gif', 'image/bmp']
  if (supported.includes(blob.type.toLowerCase())) {
    return new Uint8Array(await blob.arrayBuffer())
  }
  // 兜底：通过 canvas 将 avif 等格式转为 PNG 字节
  const bitmap = await createImageBitmap(blob)
  const canvas = document.createElement('canvas')
  canvas.width = bitmap.width
  canvas.height = bitmap.height
  const ctx = canvas.getContext('2d')
  ctx?.drawImage(bitmap, 0, 0)
  const pngBlob = await new Promise<Blob>((resolve, reject) => {
    canvas.toBlob((b) => (b ? resolve(b) : reject(new Error('图片转换失败'))), 'image/png')
  })
  return new Uint8Array(await pngBlob.arrayBuffer())
}

async function importCoverBlob(blob: Blob) {
  coverBusy.value = true
  try {
    const bytes = await blobToSupportedBytes(blob)
    emit('setCoverBytes', props.item.id, bytes)
  } catch (e) {
    emit('notifyError', `导入封面图片失败：${String(e)}`)
  } finally {
    setTimeout(() => {
      coverBusy.value = false
    }, 300)
  }
}

function onDomDrop(e: DragEvent) {
  e.preventDefault()
  isDraggingCover.value = false
  if (isNovel.value) return
  const files = Array.from(e.dataTransfer?.files ?? [])
  if (files.length === 0) return
  const file = files.find((f) => f.type.startsWith('image/'))
  if (file) {
    importCoverBlob(file)
  } else {
    emit('notifyError', '请拖入图片文件作为封面')
  }
}

function onWindowPaste(e: ClipboardEvent) {
  if (props.suppressed || isNovel.value) return
  const items = e.clipboardData?.items
  if (!items) return
  for (const clip of Array.from(items)) {
    if (clip.type.startsWith('image/')) {
      const file = clip.getAsFile()
      if (file) {
        e.preventDefault()
        importCoverBlob(file)
        return
      }
    }
  }
}

function onWindowKeydown(e: KeyboardEvent) {
  if (props.suppressed) return
  if (e.key === 'Escape') {
    if (deleteConfirm.value) {
      cancelDeleteConfirm()
      return
    }
    if (tagDropdownOpen.value) {
      tagDropdownOpen.value = false
      return
    }
    handleClose()
  }
}

function handleClose() {
  flushAllPending(props.item.id)
  emit('close')
}

let unlistenTauriDrop: (() => void) | null = null
let isUnmounted = false

onMounted(async () => {
  window.addEventListener('keydown', onWindowKeydown)
  window.addEventListener('paste', onWindowPaste)
  document.addEventListener('mousedown', onDocumentMousedown)

  // Tauri 2 原生文件拖拽监听（从 Windows 资源管理器直接拖入封面图片）
  try {
    const unlisten = await getCurrentWebview().onDragDropEvent((event) => {
      if (props.suppressed || isNovel.value) return
      if (event.payload.type === 'enter' || event.payload.type === 'over') {
        isDraggingCover.value = true
      } else if (event.payload.type === 'leave') {
        isDraggingCover.value = false
      } else if (event.payload.type === 'drop') {
        isDraggingCover.value = false
        if (event.payload.paths.length === 0) return
        const imgPath = event.payload.paths.find((p) => IMAGE_EXT_RE.test(p))
        if (imgPath) {
          importCoverPath(imgPath)
        } else {
          emit('notifyError', '暂不支持该文件格式，请拖入 JPG / PNG / WebP / GIF / BMP 图片')
        }
      }
    })
    if (isUnmounted) {
      unlisten()
    } else {
      unlistenTauriDrop = unlisten
    }
  } catch {
    // 非 Tauri 浏览器预览环境下静默回退到 DOM drop
  }
})

onBeforeUnmount(() => {
  isUnmounted = true
  flushAllPending(activeItemId || props.item.id)
  window.removeEventListener('keydown', onWindowKeydown)
  window.removeEventListener('paste', onWindowPaste)
  document.removeEventListener('mousedown', onDocumentMousedown)
  window.removeEventListener('pointermove', onVolumePointerMove)
  window.removeEventListener('pointerup', onVolumePointerUp)
  window.removeEventListener('pointercancel', onVolumePointerUp)
  if (unlistenTauriDrop) {
    unlistenTauriDrop()
    unlistenTauriDrop = null
  }
})
</script>

<template>
  <div
    class="fixed inset-0 z-40 bg-black/70 backdrop-blur-sm flex items-center justify-center p-4 sm:p-6"
    @click.self="handleClose"
    @dragover.prevent="isDraggingCover = true"
    @dragleave.self="isDraggingCover = false"
    @drop="onDomDrop"
  >
    <div
      class="w-full max-w-4xl max-h-[88vh] rounded-2xl border bg-ds-surface shadow-2xl flex flex-col overflow-hidden transition-all"
      :class="isDraggingCover ? 'border-ds-accent ring-2 ring-[var(--accent-ring)]' : 'border-ds-subtle'"
    >
      <!-- Atmospheric Vnite-style Hero Banner (simplified without cover for novels) -->
      <div class="relative overflow-hidden border-b border-ds-hairline shrink-0">
        <!-- Blurred ambient backdrop (<img> avoids CSS url() escaping issues on paths with spaces/parens) -->
        <img
          v-if="coverUrl && !isNovel"
          :src="coverUrl"
          alt=""
          aria-hidden="true"
          class="absolute inset-0 w-full h-full object-cover scale-110 blur-2xl opacity-30 dark:opacity-25 pointer-events-none select-none"
        />
        <div
          v-if="!isNovel"
          class="absolute inset-0 bg-gradient-to-b from-ds-surface/50 via-ds-surface/80 to-ds-surface pointer-events-none"
        />

        <!-- Top Close Button -->
        <button
          type="button"
          class="absolute top-3.5 right-3.5 z-20 p-1.5 rounded-lg bg-ds-surface/80 hover:bg-ds-hover border border-ds-hairline text-ds-secondary hover:text-ds-primary transition"
          title="关闭 (Esc)"
          @click="handleClose"
        >
          <X class="w-4 h-4" />
        </button>

        <!-- Hero Content -->
        <div
          class="relative z-10 px-6 flex flex-col sm:flex-row gap-6 items-start"
          :class="isNovel ? 'pt-5 pb-4' : 'pt-6 pb-5'"
        >
          <!-- Cover Frame (Natural Aspect Ratio, Zero Crop — hidden for novels) -->
          <div v-if="!isNovel" class="shrink-0 flex flex-col items-center gap-2">
            <div
              class="relative rounded-xl overflow-hidden border border-ds-subtle bg-ds-inset shadow-lg group cursor-pointer"
              :class="detailCoverStyle ? '' : coverPlaceholderClass"
              :style="detailCoverStyle"
              title="点击选择图片，或直接拖拽图片 / Ctrl+V 粘贴封面"
              @click="pickCoverFile"
            >
              <template v-if="coverUrl">
                <img
                  v-if="detailCoverBox?.fit === 'contain'"
                  :src="coverUrl"
                  alt=""
                  aria-hidden="true"
                  class="absolute inset-0 w-full h-full object-cover scale-125 blur-xl opacity-30 dark:opacity-35 brightness-90 dark:brightness-75 pointer-events-none select-none"
                />
                <img
                  :key="coverUrl"
                  :src="coverUrl"
                  :alt="item.title"
                  class="relative z-[1] w-full h-full"
                  :class="detailCoverBox?.fit === 'cover' ? 'object-cover' : 'object-contain'"
                  @load="onCoverLoad"
                  @error="coverLoadFailed = true"
                />
              </template>
              <div
                v-else
                class="w-full h-full flex flex-col items-center justify-center gap-2 p-4 text-center text-ds-muted"
              >
                <component :is="mediaIcon" class="w-8 h-8 opacity-40" />
                <span class="text-[11px] leading-snug">点击添加封面<br />或拖拽 / Ctrl+V</span>
              </div>

              <!-- Hover Overlay -->
              <div
                class="absolute inset-0 z-[2] bg-black/60 opacity-0 group-hover:opacity-100 transition flex flex-col items-center justify-center gap-1.5 text-white text-xs font-medium px-2 text-center"
              >
                <ImagePlus class="w-5 h-5" />
                <span>{{ coverUrl ? '更换封面' : '添加封面' }}</span>
                <span class="text-[10px] text-white/75">支持拖拽 / Ctrl+V</span>
              </div>

              <!-- Active Drag Overlay -->
              <div
                v-if="isDraggingCover"
                class="absolute inset-0 z-[3] bg-ds-accent/80 flex flex-col items-center justify-center gap-1 text-white text-xs font-semibold"
              >
                <ImagePlus class="w-6 h-6" />
                <span>松开设为封面</span>
              </div>
            </div>

            <!-- Subtle Cover Utility Actions -->
            <div class="flex items-center gap-3">
              <button
                v-if="coverUrl"
                type="button"
                class="inline-flex items-center gap-1 text-[11px] text-ds-secondary hover:text-ds-accent transition font-medium"
                :disabled="coverBusy"
                title="基于未裁剪原图自由调整封面裁剪区域"
                @click="emit('openCoverCrop', item)"
              >
                <Crop class="w-3 h-3" />
                调整裁剪
              </button>
              <button
                type="button"
                class="inline-flex items-center gap-1 text-[11px] text-ds-muted hover:text-ds-primary transition"
                :disabled="coverBusy"
                title="尝试从原目录或视频帧重新自动提取封面"
                @click="emit('regenerateCover', item.id)"
              >
                <RefreshCw class="w-3 h-3" :class="coverBusy ? 'animate-spin' : ''" />
                自动提取封面
              </button>
            </div>
          </div>

          <!-- Title, Rating & Primary Controls -->
          <div class="flex-1 min-w-0 flex flex-col gap-3.5 pt-0.5 pr-8">
            <!-- Editable Headline Title -->
            <div>
              <input
                v-model="title"
                class="w-full bg-transparent text-xl sm:text-2xl font-bold tracking-tight text-ds-primary focus:outline-none focus:bg-ds-inset/80 rounded-lg px-2 -mx-2 py-1 border border-transparent focus:border-ds-subtle transition select-text"
                @blur="saveTitle"
                @keydown.enter.prevent="($event.target as HTMLInputElement).blur()"
              />

              <!-- ASMR-only RJ Code & Novel Format & Progress / Video Category -->
              <div class="mt-1.5 flex flex-wrap items-center gap-2.5">
                <span
                  v-if="isNovel && novelFormatBadge"
                  class="text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded border border-ds-subtle bg-ds-inset text-ds-secondary"
                >
                  {{ novelFormatBadge }}
                </span>

                <div
                  v-if="item.media_type === 'audio'"
                  class="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-md border border-ds-hairline bg-ds-inset/80 text-xs"
                >
                  <span class="text-ds-muted">编号</span>
                  <input
                    v-model="externalCode"
                    placeholder="RJ01234567"
                    class="w-28 bg-transparent font-mono text-xs text-ds-primary focus:outline-none select-text"
                    @blur="saveExternalCode"
                    @keydown.enter.prevent="($event.target as HTMLInputElement).blur()"
                  />
                </div>

                <div
                  v-if="item.media_type === 'video'"
                  class="inline-flex rounded-md border border-ds-hairline bg-ds-inset p-0.5 text-[11px]"
                >
                  <button
                    type="button"
                    class="px-2 py-0.5 rounded transition"
                    :class="
                      category === 'movie'
                        ? 'bg-ds-accent text-white font-medium'
                        : 'text-ds-secondary hover:text-ds-primary'
                    "
                    @click="setVideoCategory('movie')"
                  >
                    电影
                  </button>
                  <button
                    type="button"
                    class="px-2 py-0.5 rounded transition"
                    :class="
                      category === 'series'
                        ? 'bg-ds-accent text-white font-medium'
                        : 'text-ds-secondary hover:text-ds-primary'
                    "
                    @click="setVideoCategory('series')"
                  >
                    电视剧
                  </button>
                </div>

                <span
                  v-if="progressLabel"
                  class="text-xs text-ds-accent font-medium"
                >
                  {{ progressLabel }}
                </span>
              </div>
            </div>

            <!-- Large Interactive 5-Star Rating -->
            <div class="flex flex-wrap items-center gap-3">
              <StarRating
                :model-value="item.rating"
                size="lg"
                show-label
                @change="(val) => emit('setRating', item.id, val)"
              />

              <button
                v-if="isGame"
                type="button"
                class="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg border text-xs font-medium transition"
                :class="
                  item.is_cleared
                    ? 'border-emerald-800/45 bg-emerald-800/15 text-emerald-900 dark:border-emerald-500/40 dark:bg-emerald-600/20 dark:text-emerald-300'
                    : 'border-ds-hairline bg-ds-inset/70 text-ds-secondary hover:border-emerald-700/45 hover:text-emerald-800 dark:hover:text-emerald-300'
                "
                :title="item.is_cleared ? '点击取消「已通关」印章' : '点击给游戏卡片盖上「已通关」印章'"
                @click="toggleClearedStamp"
              >
                <Check v-if="item.is_cleared" class="w-3.5 h-3.5" />
                {{ item.is_cleared ? '已通关' : '标记已通关' }}
              </button>
            </div>

            <!-- Steam-Style Game Launcher Bar (Play/Running + Play Time + Last Played) -->
            <div
              v-if="isGame"
              class="mt-1 p-2.5 rounded-xl border border-ds-hairline bg-ds-inset/70 backdrop-blur-sm flex flex-wrap items-center gap-3"
            >
              <button
                type="button"
                class="inline-flex items-center justify-center gap-2 px-5 py-2.5 rounded-lg text-sm font-semibold text-white shadow-sm transition min-w-[128px]"
                :class="
                  isRunning
                    ? 'bg-emerald-600 hover:bg-emerald-500 ring-2 ring-emerald-400/35'
                    : 'bg-ds-accent hover:bg-ds-accent-hover'
                "
                :title="isRunning ? '游戏正在运行中（点击可再次唤起启动命令）' : '启动游戏并自动记录游玩时长'"
                @click="emit('open', item)"
              >
                <span v-if="isRunning" class="w-2 h-2 rounded-full bg-emerald-200 animate-pulse" />
                <Play v-else class="w-4 h-4 fill-current" />
                {{ isRunning ? '运行中' : '开始游戏' }}
              </button>

              <div class="flex flex-wrap items-center gap-x-5 gap-y-1.5 text-xs px-1">
                <div class="space-y-0.5">
                  <div class="text-[10px] uppercase tracking-wide text-ds-muted flex items-center gap-1">
                    <Clock class="w-3 h-3" />
                    累计游玩
                  </div>
                  <div
                    class="font-mono font-semibold"
                    :class="isRunning ? 'text-emerald-600 dark:text-emerald-400' : 'text-ds-primary'"
                  >
                    {{ formattedPlayTime ?? '尚未游玩' }}
                  </div>
                </div>

                <span class="h-6 w-px bg-ds-hairline hidden sm:inline-block" />

                <div class="space-y-0.5">
                  <div class="text-[10px] uppercase tracking-wide text-ds-muted">上次游玩</div>
                  <div class="font-medium text-ds-primary">
                    {{ isRunning ? '正在进行' : (formattedLastPlayed ?? '从未') }}
                  </div>
                </div>
              </div>

              <button
                type="button"
                class="ml-auto inline-flex items-center gap-1.5 px-3 py-2 rounded-lg text-xs font-medium border border-ds-subtle bg-ds-surface hover:bg-ds-hover text-ds-primary transition"
                @click="emit('openFolder', item.id)"
              >
                <FolderOpen class="w-4 h-4 text-ds-secondary" />
                打开目录
              </button>
            </div>

            <!-- Standard Primary Actions (Non-Game Items) -->
            <div v-else class="flex flex-wrap items-center gap-2.5 pt-1">
              <button
                type="button"
                class="inline-flex items-center justify-center gap-2 px-5 py-2.5 rounded-lg text-sm font-semibold bg-ds-accent hover:bg-ds-accent-hover text-white shadow-sm transition"
                @click="emit('open', item)"
              >
                <ListVideo v-if="isMultiEpisodeVideo" class="w-4 h-4" />
                <Play v-else class="w-4 h-4 fill-current" />
                {{ primaryActionLabel }}
              </button>

              <button
                v-if="item.media_type === 'video' && !isMultiEpisodeVideo"
                type="button"
                class="inline-flex items-center gap-1.5 px-3.5 py-2.5 rounded-lg text-xs font-medium border border-ds-subtle bg-ds-surface hover:bg-ds-hover text-ds-primary transition"
                @click="emit('openEpisodes', item)"
              >
                <ListVideo class="w-4 h-4 text-ds-secondary" />
                文件列表
              </button>

              <button
                v-if="item.media_type === 'comic'"
                type="button"
                class="inline-flex items-center justify-center w-9 h-9 rounded-lg border border-rose-500/35 bg-ds-surface text-rose-600 dark:text-rose-400 hover:bg-rose-500/10 hover:border-rose-500/60 transition"
                title="移入 Windows 回收站（可恢复）"
                aria-label="删除漫画"
                @click="openDeleteItemConfirm"
              >
                <Trash2 class="w-4 h-4" />
              </button>

              <button
                v-else
                type="button"
                class="inline-flex items-center gap-1.5 px-3.5 py-2.5 rounded-lg text-xs font-medium border border-ds-subtle bg-ds-surface hover:bg-ds-hover text-ds-primary transition"
                @click="emit('openFolder', item.id)"
              >
                <FolderOpen class="w-4 h-4 text-ds-secondary" />
                打开目录
              </button>
            </div>
          </div>
        </div>
      </div>

      <!-- Scrollable Body: Tags + Personal Review + Collapsible Game Launch Settings -->
      <div class="flex-1 overflow-y-auto px-6 py-5 space-y-6">
        <!-- Focused Dropdown Tag Section (NO permanent shortcut wall) -->
        <section class="space-y-2.5">
          <div class="flex items-center gap-1.5 text-xs font-semibold text-ds-secondary">
            <TagIcon class="w-3.5 h-3.5 text-ds-muted" />
            <span>标签分类</span>
          </div>

          <!-- Current Tags + Minimal Focused Input -->
          <div ref="tagBoxEl" class="relative">
            <div
              class="min-h-[42px] px-2.5 py-2 rounded-xl border bg-ds-inset flex flex-wrap items-center gap-1.5 transition cursor-text"
              :class="tagDropdownOpen ? 'border-ds-accent ring-1 ring-[var(--accent-ring)]' : 'border-ds-hairline hover:border-ds-subtle'"
              @click="tagInputEl?.focus()"
            >
              <div
                v-for="t in item.tags"
                :key="t.id"
                class="inline-flex items-center gap-1 text-xs font-medium pl-2.5 pr-1 py-0.5 rounded-full border transition group"
                :class="tagPillClass(t.namespace)"
              >
                <button
                  type="button"
                  class="inline-flex items-center gap-1.5 hover:opacity-80 transition cursor-pointer"
                  :title="`点击筛选所有包含「${t.name}」的作品`"
                  @click.stop="emit('jumpTag', formatTag(t))"
                >
                  <span class="w-1.5 h-1.5 rounded-full shrink-0" :class="tagDotClass(t.namespace)" />
                  <span>{{ t.name }}</span>
                </button>
                <button
                  type="button"
                  class="p-0.5 rounded-full hover:bg-black/10 dark:hover:bg-white/15 opacity-55 hover:opacity-100 transition cursor-pointer"
                  :title="`移除标签「${t.name}」`"
                  @click.stop="emit('toggleTag', item.id, formatTag(t))"
                >
                  <X class="w-3 h-3" />
                </button>
              </div>

              <input
                ref="tagInputEl"
                v-model="tagInput"
                placeholder="点击或输入添加 Tag..."
                class="flex-1 min-w-[140px] bg-transparent px-1 py-0.5 text-xs text-ds-primary placeholder-ds-muted focus:outline-none"
                @focus="openTagDropdown"
                @input="tagDropdownOpen = true; highlightedIdx = 0; userNavigatedList = false"
                @keydown="onTagInputKeydown"
              />
            </div>

            <!-- Dropdown Suggestions (ONLY shown when focused / typing) -->
            <div
              v-if="tagDropdownOpen"
              class="absolute left-0 right-0 top-full mt-1.5 z-30 rounded-xl border border-ds-subtle bg-ds-surface shadow-2xl overflow-hidden"
            >
              <!-- Category Filter Tabs -->
              <div class="px-2.5 py-2 border-b border-ds-hairline flex items-center gap-1 bg-ds-sidebar/60">
                <button
                  type="button"
                  class="px-2 py-1 rounded-md text-[11px] font-medium transition"
                  :class="
                    tagDropdownCategory === 'all'
                      ? 'bg-[var(--accent-soft)] text-ds-accent'
                      : 'text-ds-secondary hover:bg-ds-hover'
                  "
                  @mousedown.prevent="tagDropdownCategory = 'all'; highlightedIdx = 0"
                >
                  全部
                </button>
                <button
                  v-for="cat in visibleTagCategories"
                  :key="cat.key"
                  type="button"
                  class="px-2 py-1 rounded-md text-[11px] font-medium inline-flex items-center gap-1.5 transition"
                  :class="
                    tagDropdownCategory === cat.key
                      ? 'bg-[var(--accent-soft)] text-ds-accent'
                      : 'text-ds-secondary hover:bg-ds-hover'
                  "
                  @mousedown.prevent="tagDropdownCategory = cat.key; tagCreateNs = cat.key; highlightedIdx = 0"
                >
                  <span class="w-1.5 h-1.5 rounded-full" :class="tagDotClass(cat.key)" />
                  {{ cat.shortLabel }}
                </button>
              </div>

              <!-- Candidate List -->
              <div class="max-h-48 overflow-y-auto p-1.5 space-y-0.5">
                <button
                  v-for="(cand, idx) in filteredTagCandidates"
                  :key="cand.id"
                  type="button"
                  class="w-full px-2.5 py-1.5 rounded-lg text-left text-xs flex items-center justify-between gap-2 transition"
                  :class="
                    idx === highlightedIdx
                      ? 'bg-[var(--accent-soft)] text-ds-accent font-medium'
                      : 'text-ds-secondary hover:bg-ds-hover hover:text-ds-primary'
                  "
                  @mouseenter="highlightedIdx = idx"
                  @mousedown.prevent="selectTagCandidate(cand)"
                >
                  <span class="flex items-center gap-2 min-w-0">
                    <span class="w-1.5 h-1.5 rounded-full shrink-0" :class="tagDotClass(cand.namespace)" />
                    <span class="truncate">{{ cand.name }}</span>
                  </span>
                  <span class="text-[10px] font-mono text-ds-muted shrink-0">{{ cand.count }}</span>
                </button>

                <div
                  v-if="filteredTagCandidates.length === 0 && !tagInput.trim()"
                  class="py-4 text-center text-xs text-ds-muted"
                >
                  没有更多可添加的已有标签，直接输入文字按回车即可新建
                </div>
              </div>

              <!-- Create New Tag Bar when typing text not yet existing in target categories -->
              <div
                v-if="availableCreateCategories.length > 0"
                class="px-2.5 py-2 border-t border-ds-hairline bg-ds-sidebar/50 flex flex-wrap items-center gap-1.5 text-xs"
              >
                <span class="text-[11px] text-ds-muted">新建「{{ tagInput.trim() }}」到：</span>
                <button
                  v-for="cat in availableCreateCategories"
                  :key="cat.key"
                  type="button"
                  class="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-medium border transition"
                  :class="
                    effectiveCreateNs === cat.key
                      ? 'border-ds-accent bg-[var(--accent-soft)] text-ds-accent'
                      : 'border-ds-subtle text-ds-secondary hover:text-ds-primary hover:bg-ds-hover'
                  "
                  @mousedown.prevent="createAndAttachTag(cat.key)"
                >
                  <Plus class="w-3 h-3" />
                  {{ cat.shortLabel }}
                </button>
              </div>
            </div>
          </div>
        </section>

        <!-- Multi-Volume Comic List & Exact Jump Reading -->
        <section
          v-if="isMultiVolumeComic"
          class="rounded-xl border border-ds-hairline bg-ds-inset/60 overflow-hidden"
        >
          <div class="px-4 py-3 border-b border-ds-hairline flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2 text-xs font-semibold text-ds-secondary">
              <Layers class="w-3.5 h-3.5 text-sky-400" />
              <span>分卷目录（{{ comicVolumes.length || item.volume_count }} 卷）</span>
              <span v-if="loadingVolumes" class="font-normal text-ds-muted">读取中...</span>
              <span v-else-if="comicVolumes.length > 1" class="hidden sm:inline font-normal text-[11px] text-ds-muted">
                拖动左侧手柄排序 · 首位变化自动更新封面
              </span>
            </div>

            <div v-if="item.is_collection" class="flex items-center gap-1.5">
              <button
                type="button"
                class="inline-flex items-center gap-1 px-2.5 py-1 rounded-md border border-sky-500/40 bg-sky-500/10 text-sky-600 dark:text-sky-300 hover:bg-sky-500/20 text-[11px] font-medium transition"
                title="向当前合集追加新的单卷漫画（不移动硬盘文件）"
                @click="showAppendPicker = !showAppendPicker"
              >
                <Plus class="w-3 h-3" />
                添加分卷
              </button>
              <button
                type="button"
                class="inline-flex items-center gap-1 px-2.5 py-1 rounded-md border text-[11px] font-medium transition"
                :class="
                  confirmSplit
                    ? 'border-rose-500/60 bg-rose-500/15 text-rose-500 hover:bg-rose-500/25'
                    : 'border-ds-subtle text-ds-secondary hover:text-rose-500 hover:border-rose-500/40'
                "
                title="将合集拆回独立卡片，不会删除硬盘上的任何文件"
                @click="handleSplitCollection"
              >
                <Unlink class="w-3 h-3" />
                {{ confirmSplit ? '再次点击确认拆分' : '拆分为独立卡片' }}
              </button>
            </div>
          </div>

          <!-- Inline Append Volume Picker -->
          <div
            v-if="showAppendPicker && item.is_collection"
            class="px-4 py-3 border-b border-ds-hairline bg-ds-surface/80 space-y-2.5 text-xs"
          >
            <div class="flex items-center gap-2">
              <input
                v-model="appendSearch"
                placeholder="搜索未归组的单卷漫画..."
                class="flex-1 px-2.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-inset text-xs text-ds-primary placeholder-ds-muted focus:outline-none focus:border-ds-accent"
              />
              <button
                type="button"
                class="px-3 py-1.5 rounded-lg bg-ds-accent hover:bg-ds-accent-hover text-white font-medium disabled:opacity-40 transition"
                :disabled="appendSelectedIds.length === 0"
                @click="submitAppendVolumes"
              >
                追加 ({{ appendSelectedIds.length }})
              </button>
              <button
                type="button"
                class="px-2 py-1.5 rounded-lg text-ds-muted hover:text-ds-primary hover:bg-ds-hover transition"
                @click="showAppendPicker = false"
              >
                取消
              </button>
            </div>
            <div v-if="filteredAppendCandidates.length > 0" class="max-h-40 overflow-y-auto space-y-0.5 pr-1">
              <label
                v-for="cand in filteredAppendCandidates"
                :key="cand.id"
                class="flex items-center gap-2 px-2 py-1.5 rounded-lg hover:bg-ds-hover cursor-pointer"
              >
                <input
                  type="checkbox"
                  :checked="appendSelectedIds.includes(cand.id)"
                  class="rounded accent-[var(--accent)]"
                  @change="toggleAppendSelect(cand.id)"
                />
                <span class="truncate text-ds-primary">{{ cand.title }}</span>
              </label>
            </div>
            <div v-else class="py-2 text-center text-[11px] text-ds-muted">
              当前没有可追加的未归组单卷漫画
            </div>
          </div>

          <div v-if="comicVolumes.length > 0" class="divide-y divide-ds-hairline">
            <div
              v-for="(vol, idx) in comicVolumes"
              :key="vol.id ?? vol.title"
              :data-vol-row-idx="idx"
              class="px-3 py-2 flex items-center gap-2 text-xs transition group select-none"
              :class="[
                volDragIndex === idx ? 'opacity-45 bg-ds-hover/60' : 'hover:bg-ds-hover/60',
                volDropIndex === idx && volDragIndex !== null && volDragIndex !== idx
                  ? 'ring-2 ring-inset ring-[var(--accent)]'
                  : '',
              ]"
            >
              <button
                v-if="comicVolumes.length > 1"
                type="button"
                class="p-0.5 text-ds-muted/60 hover:text-ds-primary cursor-grab active:cursor-grabbing shrink-0 touch-none"
                title="按住拖动调整分卷顺序"
                @pointerdown.stop.prevent="startVolumeDrag(idx, $event)"
              >
                <GripVertical class="w-3.5 h-3.5" />
              </button>
              <span class="w-12 shrink-0 text-[11px] font-mono text-ds-muted">第 {{ idx + 1 }} 卷</span>
              <button
                type="button"
                class="flex-1 min-w-0 text-left truncate text-ds-primary hover:text-ds-accent transition"
                :title="`从第 ${idx + 1} 卷开始阅读 · 原文件名：${vol.rawName ?? vol.title}`"
                @click="onVolumeTitleClick(idx)"
              >
                {{ vol.title }}
              </button>

              <button
                v-if="item.is_collection && vol.id"
                type="button"
                class="shrink-0 px-2 py-1 rounded-md border text-[11px] transition"
                :class="
                  confirmRemoveVolId === vol.id
                    ? 'border-rose-500/60 bg-rose-500/15 text-rose-500'
                    : 'border-transparent text-ds-muted opacity-0 group-hover:opacity-100 hover:text-rose-500 hover:border-rose-500/30'
                "
                :title="confirmRemoveVolId === vol.id ? '再次点击确认移出该分卷' : '移出该分卷（不删文件）'"
                @click="handleRemoveVolume(vol.id!)"
              >
                {{ confirmRemoveVolId === vol.id ? '确认移出' : '移出' }}
              </button>

              <button
                v-if="item.is_collection && vol.id"
                type="button"
                class="shrink-0 p-1.5 rounded-md border border-transparent text-ds-muted opacity-0 group-hover:opacity-100 hover:text-rose-500 hover:bg-rose-500/10 hover:border-rose-500/30 transition"
                title="将该分卷移入回收站（可恢复）"
                aria-label="删除该分卷"
                @click="openDeleteVolumeConfirm(vol)"
              >
                <Trash2 class="w-3.5 h-3.5" />
              </button>

              <button
                type="button"
                class="shrink-0 inline-flex items-center gap-1 px-2.5 py-1 rounded-md border border-ds-subtle text-[11px] font-medium text-ds-secondary hover:text-white hover:bg-ds-accent hover:border-ds-accent transition"
                @click="emit('openComicVolume', item, idx)"
              >
                <Play class="w-3 h-3 fill-current" />
                阅读
              </button>
            </div>
          </div>
          <div v-else-if="!loadingVolumes" class="px-4 py-4 text-xs text-ds-muted text-center">
            暂未读取到可用分卷压缩包
          </div>
        </section>

        <!-- Spacious Personal Review Area (Core Focus, Auto-Save) -->
        <section class="space-y-2">
          <div class="flex items-center justify-between">
            <div class="flex items-center gap-1.5 text-xs font-semibold text-ds-secondary">
              <MessageSquareText class="w-3.5 h-3.5 text-ds-muted" />
              <span>我的评价</span>
            </div>
            <span class="text-[11px] text-ds-muted flex items-center gap-1">
              <template v-if="reviewSaveState === 'saving'">保存中...</template>
              <template v-else-if="reviewSaveState === 'dirty'">输入后自动保存</template>
              <template v-else-if="reviewSaveState === 'saved'">
                <Check class="w-3 h-3 text-emerald-500" />
                已自动保存
              </template>
              <template v-else>失焦自动保存</template>
            </span>
          </div>

          <textarea
            v-model="summary"
            rows="6"
            placeholder="写下你的通关感想、剧情亮点、避雷提示或个人评分理由..."
            class="w-full min-h-[160px] px-4 py-3.5 rounded-xl border border-ds-hairline bg-ds-inset text-sm leading-relaxed text-ds-primary placeholder-ds-muted/70 focus:outline-none focus:border-ds-accent focus:ring-1 focus:ring-[var(--accent-ring)] resize-y transition select-text"
            @input="onReviewInput"
            @blur="commitReview(item.id)"
          />
        </section>

        <!-- Collapsible Launch Settings (Games only, collapsed by default) -->
        <section
          v-if="item.media_type === 'game'"
          class="rounded-xl border border-ds-hairline bg-ds-inset/60 overflow-hidden"
        >
          <button
            type="button"
            class="w-full px-4 py-3 flex items-center justify-between text-xs font-medium text-ds-secondary hover:text-ds-primary hover:bg-ds-hover/50 transition"
            @click="toggleLaunchPanel"
          >
            <span class="flex items-center gap-2">
              <Settings2 class="w-3.5 h-3.5 text-ds-muted" />
              <span>启动设置</span>
              <span v-if="useLocaleEmulator" class="text-[10px] px-1.5 py-0.5 rounded bg-[var(--accent-soft)] text-ds-accent">
                LE 转区
              </span>
            </span>
            <ChevronDown v-if="showLaunchSettings" class="w-4 h-4 text-ds-muted" />
            <ChevronRight v-else class="w-4 h-4 text-ds-muted" />
          </button>

          <div v-if="showLaunchSettings" class="px-4 pb-4 pt-2 border-t border-ds-hairline space-y-3.5 text-xs">
            <div class="space-y-1.5">
              <div class="flex items-center justify-between text-ds-secondary">
                <span>启动程序 (.exe)</span>
                <span v-if="loadingExes" class="text-[11px] text-ds-muted">扫描目录中...</span>
              </div>

              <select
                v-if="exeCandidates.length > 0"
                v-model="launchTarget"
                class="w-full px-3 py-2 rounded-lg border border-ds-subtle bg-ds-surface font-mono text-xs text-ds-primary focus:outline-none focus:border-ds-accent"
                @change="saveLaunchTarget"
              >
                <option value="">自动（打开游戏目录）</option>
                <option
                  v-if="launchTarget && !exeCandidates.includes(launchTarget)"
                  :value="launchTarget"
                >
                  {{ launchTarget }}（当前配置）
                </option>
                <option v-for="exe in exeCandidates" :key="exe" :value="exe">
                  {{ exe }}
                </option>
              </select>

              <input
                v-model="launchTarget"
                placeholder="可手动填写相对目录的 exe 路径（如 Game.exe）"
                class="w-full px-3 py-1.5 rounded-lg border border-ds-hairline bg-ds-surface font-mono text-xs text-ds-primary placeholder-ds-muted focus:outline-none focus:border-ds-accent select-text"
                @blur="saveLaunchTarget"
                @keydown.enter.prevent="($event.target as HTMLInputElement).blur()"
              />
            </div>

            <div class="flex items-center justify-between gap-4 pt-1">
              <div>
                <div class="font-medium text-ds-primary">使用 Locale Emulator 转区启动</div>
                <div class="text-[11px] text-ds-muted mt-0.5">
                  {{
                    localeEmulatorConfigured
                      ? '开启后将通过设置页配置的 LEProc.exe 启动日区游戏'
                      : '提示：尚未在「设置」中配置 LEProc.exe 路径'
                  }}
                </div>
              </div>
              <button
                type="button"
                role="switch"
                :aria-checked="useLocaleEmulator"
                class="relative inline-flex h-5 w-9 shrink-0 rounded-full border-2 border-transparent transition-colors cursor-pointer"
                :class="useLocaleEmulator ? 'bg-ds-accent' : 'bg-ds-subtle'"
                @click="toggleLocaleEmulator"
              >
                <span
                  class="pointer-events-none inline-block h-4 w-4 rounded-full bg-white shadow transition-transform"
                  :class="useLocaleEmulator ? 'translate-x-4' : 'translate-x-0'"
                />
              </button>
            </div>
          </div>
        </section>
      </div>
    </div>

    <!-- Comic Recycle-Bin Delete Confirmation Overlay -->
    <div
      v-if="deleteConfirm"
      class="fixed inset-0 z-50 bg-black/55 backdrop-blur-[2px] flex items-center justify-center p-4"
      @click.self="cancelDeleteConfirm"
    >
      <div class="w-full max-w-md rounded-2xl border border-ds-subtle bg-ds-surface shadow-2xl overflow-hidden">
        <div class="px-5 pt-5 pb-4 space-y-3">
          <div class="flex items-start gap-3">
            <div class="w-9 h-9 rounded-xl bg-rose-500/12 border border-rose-500/30 flex items-center justify-center shrink-0 text-rose-500">
              <Trash2 class="w-4 h-4" />
            </div>
            <div class="min-w-0 space-y-1">
              <h3 class="text-sm font-semibold text-ds-primary">
                <template v-if="deleteConfirm.kind === 'volume'">
                  确定将此分卷移入回收站？
                </template>
                <template v-else-if="item.is_collection">
                  确定将整套合集（共 {{ comicVolumes.length || item.volume_count }} 卷）移入回收站？
                </template>
                <template v-else>
                  确定将这部漫画移入回收站？
                </template>
              </h3>
              <p class="text-xs text-ds-secondary leading-relaxed">
                对应的隐藏 <code class="px-1 py-0.5 rounded bg-ds-inset font-mono text-[11px]">.json</code> 侧边文件与卡片记录将一并清理，文件仍可在 Windows 回收站中恢复。
              </p>
            </div>
          </div>

          <div class="rounded-xl border border-ds-hairline bg-ds-inset px-3 py-2.5 text-xs space-y-1 max-h-40 overflow-y-auto">
            <template v-if="deleteConfirm.kind === 'volume'">
              <div class="font-medium text-ds-primary break-all">{{ deleteConfirm.title }}</div>
              <div class="font-mono text-[11px] text-ds-muted break-all">{{ deleteConfirm.rawName }}</div>
            </template>
            <template v-else-if="item.is_collection && comicVolumes.length > 0">
              <div
                v-for="(vol, idx) in comicVolumes"
                :key="vol.id ?? vol.title"
                class="flex items-start gap-1.5 text-[11px]"
              >
                <span class="font-mono text-ds-muted shrink-0">第 {{ idx + 1 }} 卷</span>
                <span class="font-mono text-ds-primary break-all">{{ vol.rawName ?? vol.title }}</span>
              </div>
            </template>
            <template v-else-if="item.is_collection">
              <div class="font-medium text-ds-primary break-all">{{ item.title }}</div>
              <div class="text-[11px] text-ds-muted">正在读取分卷列表，确认后会删除该合集包含的全部 {{ item.volume_count }} 卷。</div>
            </template>
            <template v-else>
              <div class="font-medium text-ds-primary break-all">{{ item.title }}</div>
              <div class="font-mono text-[11px] text-ds-muted break-all">{{ item.rel_path }}</div>
            </template>
          </div>

          <p
            v-if="deleteConfirm.kind === 'volume' && comicVolumes.length <= 2"
            class="text-[11px] text-amber-600 dark:text-amber-400"
          >
            提示：删除后合集仅剩 1 卷，将自动恢复为独立漫画卡片。
          </p>
        </div>

        <div class="px-5 py-3 border-t border-ds-hairline bg-ds-sidebar/50 flex items-center justify-end gap-2">
          <button
            type="button"
            class="px-3.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-surface hover:bg-ds-hover text-xs font-medium text-ds-primary transition disabled:opacity-50"
            :disabled="deletingComic"
            @click="cancelDeleteConfirm"
          >
            取消
          </button>
          <button
            type="button"
            class="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-rose-600 hover:bg-rose-500 text-white text-xs font-semibold shadow-sm transition disabled:opacity-60"
            :disabled="deletingComic"
            @click="submitDeleteConfirm"
          >
            <Trash2 class="w-3.5 h-3.5" />
            {{ deletingComic ? '删除中...' : '移入回收站' }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
