<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { convertFileSrc, invoke } from '@tauri-apps/api/core'
import {
  ArrowLeft,
  Bookmark,
  BookmarkPlus,
  ChevronLeft,
  ChevronRight,
  ExternalLink,
  List,
  Maximize2,
  Minimize2,
  RotateCcw,
  Search,
  SlidersHorizontal,
  Trash2,
  Undo2,
  X,
} from 'lucide-vue-next'
import type {
  NovelBookmark,
  NovelChapterContent,
  NovelManifest,
  NovelProgress,
  NovelSearchHit,
} from '../types'
import { applyDialogueHighlight } from '../utils/reader'

type ReaderThemeId = 'paper' | 'sepia' | 'green' | 'dark' | 'oled'
type ReaderFontId = 'sans' | 'serif' | 'kaiti' | 'mono'
type NovelReadMode = 'scroll' | 'paged1' | 'paged2'
type DrawerTab = 'toc' | 'bookmarks' | 'search'

interface ReaderPrefs {
  theme: ReaderThemeId
  font: ReaderFontId
  fontSize: number
  lineHeight: number
  paraSpacing: number
  maxWidth: number
  readMode: NovelReadMode
  textAlign: 'justify' | 'left'
  indent: boolean
  collapseBlankLines: boolean
  dialogueHighlight: boolean
  brightness: number
}

interface ThemeSpec {
  id: ReaderThemeId
  label: string
  bg: string
  text: string
  surface: string
  border: string
  muted: string
  accent: string
  dialogue: string
  swatch: string
}

const THEMES: Record<ReaderThemeId, ThemeSpec> = {
  paper: {
    id: 'paper',
    label: '纸白',
    bg: '#FFFFFF',
    text: '#1D1F23',
    surface: '#F6F7F9',
    border: 'rgba(15,23,42,0.10)',
    muted: '#64748B',
    accent: '#2563EB',
    dialogue: '#1D4ED8',
    swatch: '#FFFFFF',
  },
  sepia: {
    id: 'sepia',
    label: '羊皮纸',
    bg: '#F1E8D0',
    text: '#5B4636',
    surface: '#E9DEC1',
    border: 'rgba(91,70,54,0.16)',
    muted: '#866D56',
    accent: '#A16207',
    dialogue: '#854D0E',
    swatch: '#F1E8D0',
  },
  green: {
    id: 'green',
    label: '护眼绿',
    bg: '#D7DBBD',
    text: '#232C16',
    surface: '#CBD1AE',
    border: 'rgba(35,44,22,0.15)',
    muted: '#4E5D38',
    accent: '#2F6F3E',
    dialogue: '#1E5631',
    swatch: '#D7DBBD',
  },
  dark: {
    id: 'dark',
    label: '暗夜灰',
    bg: '#1E1F22',
    text: '#D6D8DC',
    surface: '#26282C',
    border: 'rgba(255,255,255,0.09)',
    muted: '#8E939E',
    accent: '#60A5FA',
    dialogue: '#93C5FD',
    swatch: '#1E1F22',
  },
  oled: {
    id: 'oled',
    label: '纯黑',
    bg: '#000000',
    text: '#C2C5CA',
    surface: '#111214',
    border: 'rgba(255,255,255,0.10)',
    muted: '#7B7F88',
    accent: '#60A5FA',
    dialogue: '#93C5FD',
    swatch: '#000000',
  },
}

const FONTS: Record<ReaderFontId, { label: string; family: string }> = {
  sans: {
    label: '黑体',
    family: '"Microsoft YaHei", "PingFang SC", "Noto Sans SC", system-ui, sans-serif',
  },
  serif: {
    label: '宋体',
    family: '"Source Han Serif SC", "Noto Serif SC", "Songti SC", "SimSun", Georgia, serif',
  },
  kaiti: {
    label: '楷体',
    family: '"LXGW WenKai", "KaiTi", "STKaiti", "Kaiti SC", serif',
  },
  mono: {
    label: '等宽',
    family: '"JetBrains Mono", "Cascadia Mono", Consolas, monospace',
  },
}

const PREFS_STORAGE_KEY = 'driveshelf_novel_reader_prefs_v1'

const DEFAULT_PREFS: ReaderPrefs = {
  theme: 'dark',
  font: 'serif',
  fontSize: 19,
  lineHeight: 1.85,
  paraSpacing: 0.75,
  maxWidth: 740,
  readMode: 'scroll',
  textAlign: 'justify',
  indent: true,
  collapseBlankLines: true,
  dialogueHighlight: false,
  brightness: 100,
}

function loadPrefs(): ReaderPrefs {
  try {
    const raw = localStorage.getItem(PREFS_STORAGE_KEY)
    if (!raw) return { ...DEFAULT_PREFS }
    const parsed = JSON.parse(raw)
    return {
      ...DEFAULT_PREFS,
      ...parsed,
      theme: parsed.theme in THEMES ? parsed.theme : DEFAULT_PREFS.theme,
      font: parsed.font in FONTS ? parsed.font : DEFAULT_PREFS.font,
    }
  } catch {
    return { ...DEFAULT_PREFS }
  }
}

const props = defineProps<{
  manifest: NovelManifest
  initialProgress: NovelProgress | null
}>()

const emit = defineEmits<{
  close: []
  saveProgress: [progress: NovelProgress]
  openExternal: [absPath: string]
}>()

const prefs = ref<ReaderPrefs>(loadPrefs())
const currentChapterIndex = ref(0)
const chapterContent = ref<NovelChapterContent | null>(null)
const loadingChapter = ref(false)
const chapterError = ref<string | null>(null)

const scrollRatio = ref(0)
const bookmarks = ref<NovelBookmark[]>([])
const jumpBackPos = ref<{ chapter: number; scrollRatio: number; label: string } | null>(null)

// Paginated state
const pagedIndex = ref(0)
const pagedTotal = ref(1)

// UI overlays
const drawerOpen = ref(false)
const drawerTab = ref<DrawerTab>('toc')
const settingsOpen = ref(false)
const isFullscreen = ref(false)
const tocFilter = ref('')
const searchInput = ref('')
const searchLoading = ref(false)
const searchHits = ref<NovelSearchHit[]>([])
const searchSubmitted = ref(false)
const searchInputEl = ref<HTMLInputElement | null>(null)
const tocListEl = ref<HTMLElement | null>(null)

// Content viewport refs
const scrollViewportEl = ref<HTMLElement | null>(null)
const pagedViewportEl = ref<HTMLElement | null>(null)
const pagedTrackEl = ref<HTMLElement | null>(null)

let saveTimer: ReturnType<typeof setTimeout> | null = null
let scrubLoadTimer: ReturnType<typeof setTimeout> | null = null
let resizeObserver: ResizeObserver | null = null

const isScrubbing = ref(false)
const scrubRatio = ref(0)

const activeTheme = computed(() => THEMES[prefs.value.theme])
const activeFont = computed(() => FONTS[prefs.value.font])
const isPdf = computed(() => props.manifest.format === 'pdf')
const totalChapters = computed(() => props.manifest.chapters.length)
const currentChapterMeta = computed(() => props.manifest.chapters[currentChapterIndex.value] ?? null)

const CHARS_PER_BOOK_PAGE = 400

const chapterOffsets = computed(() => {
  const starts: number[] = []
  let acc = 0
  for (const ch of props.manifest.chapters) {
    starts.push(acc)
    acc += Math.max(1, ch.char_count || 1)
  }
  return { starts, total: Math.max(1, acc) }
})

const totalEstimatedPages = computed(() => {
  const raw = props.manifest.total_chars > 0 ? props.manifest.total_chars : chapterOffsets.value.total
  return Math.max(1, Math.ceil(raw / CHARS_PER_BOOK_PAGE))
})

function stateToGlobalRatio(chIdx: number, localRatio: number): number {
  const { starts, total } = chapterOffsets.value
  if (starts.length === 0) return 0
  const clampedIdx = Math.max(0, Math.min(chIdx, starts.length - 1))
  const chLen = Math.max(1, props.manifest.chapters[clampedIdx]?.char_count || 1)
  const clampedLocal = Math.max(0, Math.min(1, Number.isFinite(localRatio) ? localRatio : 0))
  return Math.max(0, Math.min(1, (starts[clampedIdx] + chLen * clampedLocal) / total))
}

function globalRatioToState(ratio: number): { chapter: number; localRatio: number } {
  const { starts, total } = chapterOffsets.value
  if (starts.length === 0) return { chapter: 0, localRatio: 0 }
  const clamped = Math.max(0, Math.min(1, Number.isFinite(ratio) ? ratio : 0))
  const targetChar = clamped * total
  let idx = 0
  for (let i = 0; i < starts.length; i++) {
    if (starts[i] <= targetChar) idx = i
    else break
  }
  const chLen = Math.max(1, props.manifest.chapters[idx]?.char_count || 1)
  const localRatio = Math.max(0, Math.min(1, (targetChar - starts[idx]) / chLen))
  return { chapter: idx, localRatio }
}

const currentLocalRatio = computed(() =>
  prefs.value.readMode === 'scroll'
    ? scrollRatio.value
    : pagedTotal.value <= 1
      ? 0
      : pagedIndex.value / Math.max(1, pagedTotal.value - 1),
)

const currentGlobalRatio = computed(() =>
  stateToGlobalRatio(currentChapterIndex.value, currentLocalRatio.value),
)

const displayGlobalRatio = computed(() =>
  isScrubbing.value ? scrubRatio.value : currentGlobalRatio.value,
)

const sliderValue = computed(() => Math.round(displayGlobalRatio.value * 1000))

const estimatedCurrentPage = computed(() =>
  Math.max(1, Math.min(totalEstimatedPages.value, Math.round(displayGlobalRatio.value * (totalEstimatedPages.value - 1)) + 1)),
)

const scrubPreviewInfo = computed(() => {
  const target = globalRatioToState(scrubRatio.value)
  const ch = props.manifest.chapters[target.chapter]
  return {
    page: Math.max(1, Math.min(totalEstimatedPages.value, Math.round(scrubRatio.value * (totalEstimatedPages.value - 1)) + 1)),
    chapterNum: target.chapter + 1,
    chapterTitle: ch?.title ?? `第 ${target.chapter + 1} 章`,
    percent: (scrubRatio.value * 100).toFixed(1),
  }
})

function applyLocalRatioImmediately(localRatio: number) {
  const clamped = Math.max(0, Math.min(1, localRatio))
  if (prefs.value.readMode === 'scroll') {
    const el = scrollViewportEl.value
    if (!el) return
    const maxScroll = Math.max(0, el.scrollHeight - el.clientHeight)
    el.scrollTop = Math.round(maxScroll * clamped)
    scrollRatio.value = clamped
  } else {
    const targetPage =
      pagedTotal.value <= 1
        ? 0
        : Math.max(0, Math.min(pagedTotal.value - 1, Math.round((pagedTotal.value - 1) * clamped)))
    pagedIndex.value = targetPage
    scrollRatio.value = pagedTotal.value <= 1 ? 0 : targetPage / Math.max(1, pagedTotal.value - 1)
  }
}

function onProgressInput(raw: string) {
  const val = Number(raw)
  if (!Number.isFinite(val)) return
  const ratio = Math.max(0, Math.min(1, val / 1000))
  isScrubbing.value = true
  scrubRatio.value = ratio

  const target = globalRatioToState(ratio)
  if (target.chapter === currentChapterIndex.value && !loadingChapter.value) {
    if (scrubLoadTimer) {
      clearTimeout(scrubLoadTimer)
      scrubLoadTimer = null
    }
    applyLocalRatioImmediately(target.localRatio)
  } else {
    if (scrubLoadTimer) clearTimeout(scrubLoadTimer)
    scrubLoadTimer = setTimeout(() => {
      scrubLoadTimer = null
      loadChapter(target.chapter, { restoreRatio: target.localRatio })
    }, 120)
  }
}

function onProgressChange(raw: string) {
  const val = Number(raw)
  if (scrubLoadTimer) {
    clearTimeout(scrubLoadTimer)
    scrubLoadTimer = null
  }
  const ratio = Number.isFinite(val) ? Math.max(0, Math.min(1, val / 1000)) : scrubRatio.value
  const target = globalRatioToState(ratio)
  isScrubbing.value = false
  if (target.chapter === currentChapterIndex.value && !loadingChapter.value) {
    applyLocalRatioImmediately(target.localRatio)
    flushProgress()
  } else {
    loadChapter(target.chapter, { restoreRatio: target.localRatio, recordJumpBack: true })
  }
}

const overallPercent = computed(() => {
  if (isPdf.value || totalChapters.value === 0) return 0
  return Math.min(100, Math.round(displayGlobalRatio.value * 100))
})

const renderedHtml = computed(() => {
  const html = chapterContent.value?.html ?? ''
  if (!html) return ''
  return prefs.value.dialogueHighlight ? applyDialogueHighlight(html) : html
})

const filteredChapters = computed(() => {
  const kw = tocFilter.value.trim().toLowerCase()
  if (!kw) return props.manifest.chapters
  return props.manifest.chapters.filter((c) => c.title.toLowerCase().includes(kw))
})

const pdfUrl = computed(() => (isPdf.value ? convertFileSrc(props.manifest.abs_path) : ''))

const readerContentStyle = computed(() => ({
  fontFamily: activeFont.value.family,
  fontSize: `${prefs.value.fontSize}px`,
  lineHeight: String(prefs.value.lineHeight),
  textAlign: prefs.value.textAlign,
  '--ds-novel-para-gap': `${prefs.value.paraSpacing}em`,
  '--ds-novel-indent': prefs.value.indent ? '2em' : '0',
  '--ds-novel-dialogue': activeTheme.value.dialogue,
}))

const pagedColumnStyle = computed(() => {
  const cols = prefs.value.readMode === 'paged2' ? 2 : 1
  return {
    ...readerContentStyle.value,
    columnCount: cols,
    columnGap: cols === 2 ? '56px' : '0px',
  }
})

watch(
  prefs,
  (val) => {
    try {
      localStorage.setItem(PREFS_STORAGE_KEY, JSON.stringify(val))
    } catch {
      // ignore
    }
    if (val.readMode !== 'scroll') {
      nextTick(() => recalcPagination(true))
    }
  },
  { deep: true },
)

function scheduleSaveProgress() {
  if (isPdf.value || totalChapters.value === 0) return
  if (saveTimer) clearTimeout(saveTimer)
  saveTimer = setTimeout(() => {
    flushProgress()
  }, 450)
}

function flushProgress() {
  if (isPdf.value || totalChapters.value === 0) return
  const ratio =
    prefs.value.readMode === 'scroll'
      ? scrollRatio.value
      : pagedTotal.value <= 1
        ? 0
        : pagedIndex.value / Math.max(1, pagedTotal.value - 1)
  emit('saveProgress', {
    chapter: currentChapterIndex.value,
    total_chapters: totalChapters.value,
    chapter_title: currentChapterMeta.value?.title,
    scroll_ratio: Math.max(0, Math.min(1, ratio)),
    bookmarks: bookmarks.value,
  })
}

async function loadChapter(
  index: number,
  opts?: { restoreRatio?: number; goToLastPage?: boolean; recordJumpBack?: boolean },
) {
  if (isPdf.value || totalChapters.value === 0) return
  const clamped = Math.max(0, Math.min(index, totalChapters.value - 1))

  if (opts?.recordJumpBack && clamped !== currentChapterIndex.value) {
    jumpBackPos.value = {
      chapter: currentChapterIndex.value,
      scrollRatio: scrollRatio.value,
      label: currentChapterMeta.value?.title ?? `第 ${currentChapterIndex.value + 1} 章`,
    }
  }

  currentChapterIndex.value = clamped
  loadingChapter.value = true
  chapterError.value = null
  try {
    const content = await invoke<NovelChapterContent>('get_novel_chapter', {
      itemId: props.manifest.item_id,
      chapterIndex: clamped,
    })
    chapterContent.value = content
    await nextTick()

    const targetRatio = opts?.restoreRatio ?? 0
    if (prefs.value.readMode === 'scroll') {
      const el = scrollViewportEl.value
      if (el) {
        const maxScroll = Math.max(0, el.scrollHeight - el.clientHeight)
        el.scrollTop = targetRatio > 0 ? Math.round(maxScroll * targetRatio) : 0
        scrollRatio.value = targetRatio
      }
    } else {
      recalcPagination(false)
      if (opts?.goToLastPage) {
        pagedIndex.value = Math.max(0, pagedTotal.value - 1)
      } else if (targetRatio > 0 && pagedTotal.value > 1) {
        pagedIndex.value = Math.min(
          pagedTotal.value - 1,
          Math.round((pagedTotal.value - 1) * targetRatio),
        )
      } else {
        pagedIndex.value = 0
      }
      scrollRatio.value =
        pagedTotal.value <= 1 ? 0 : pagedIndex.value / Math.max(1, pagedTotal.value - 1)
    }
    flushProgress()
  } catch (e) {
    chapterError.value = String(e)
  } finally {
    loadingChapter.value = false
  }
}

function recalcPagination(preserveRatio: boolean) {
  const vp = pagedViewportEl.value
  const track = pagedTrackEl.value
  if (!vp || !track) return
  const vpWidth = vp.clientWidth
  if (vpWidth <= 0) return
  const prevRatio =
    pagedTotal.value <= 1 ? scrollRatio.value : pagedIndex.value / Math.max(1, pagedTotal.value - 1)
  const totalW = track.scrollWidth
  const pages = Math.max(1, Math.ceil((totalW - 4) / vpWidth))
  pagedTotal.value = pages
  if (preserveRatio) {
    pagedIndex.value = Math.max(0, Math.min(pages - 1, Math.round((pages - 1) * prevRatio)))
  } else {
    pagedIndex.value = Math.max(0, Math.min(pages - 1, pagedIndex.value))
  }
}

function onScrollViewport() {
  const el = scrollViewportEl.value
  if (!el) return
  const maxScroll = el.scrollHeight - el.clientHeight
  scrollRatio.value = maxScroll > 0 ? Math.max(0, Math.min(1, el.scrollTop / maxScroll)) : 0
  scheduleSaveProgress()
}

function turnPage(delta: 1 | -1) {
  if (isPdf.value) return
  if (prefs.value.readMode === 'scroll') {
    const el = scrollViewportEl.value
    if (!el) return
    const step = Math.round(el.clientHeight * 0.85)
    if (delta === 1 && el.scrollTop + el.clientHeight >= el.scrollHeight - 8) {
      if (currentChapterIndex.value < totalChapters.value - 1) {
        loadChapter(currentChapterIndex.value + 1)
      }
      return
    }
    if (delta === -1 && el.scrollTop <= 8) {
      if (currentChapterIndex.value > 0) {
        loadChapter(currentChapterIndex.value - 1, { restoreRatio: 1 })
      }
      return
    }
    el.scrollBy({ top: delta * step, behavior: 'smooth' })
    return
  }

  // Paginated 1-col / 2-col
  if (delta === 1) {
    if (pagedIndex.value < pagedTotal.value - 1) {
      pagedIndex.value += 1
      scrollRatio.value = pagedIndex.value / Math.max(1, pagedTotal.value - 1)
      scheduleSaveProgress()
    } else if (currentChapterIndex.value < totalChapters.value - 1) {
      loadChapter(currentChapterIndex.value + 1)
    }
  } else {
    if (pagedIndex.value > 0) {
      pagedIndex.value -= 1
      scrollRatio.value = pagedIndex.value / Math.max(1, pagedTotal.value - 1)
      scheduleSaveProgress()
    } else if (currentChapterIndex.value > 0) {
      loadChapter(currentChapterIndex.value - 1, { goToLastPage: true })
    }
  }
}

function handlePagedAreaClick(e: MouseEvent) {
  const sel = window.getSelection()
  if (sel && sel.toString().trim().length > 0) return
  const vp = pagedViewportEl.value
  if (!vp) return
  const rect = vp.getBoundingClientRect()
  const relX = (e.clientX - rect.left) / Math.max(1, rect.width)
  if (relX < 0.3) {
    turnPage(-1)
  } else if (relX > 0.7) {
    turnPage(1)
  }
}

function addBookmark() {
  if (isPdf.value || totalChapters.value === 0) return
  const chTitle = currentChapterMeta.value?.title ?? `第 ${currentChapterIndex.value + 1} 章`
  const plainSnippet = (chapterContent.value?.html ?? '')
    .replace(/<[^>]+>/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, 68)
  const bm: NovelBookmark = {
    id: `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
    chapter: currentChapterIndex.value,
    chapter_title: chTitle,
    scroll_ratio:
      prefs.value.readMode === 'scroll'
        ? scrollRatio.value
        : pagedTotal.value <= 1
          ? 0
          : pagedIndex.value / Math.max(1, pagedTotal.value - 1),
    excerpt: plainSnippet || chTitle,
    created_at: Math.floor(Date.now() / 1000),
  }
  bookmarks.value = [bm, ...bookmarks.value.slice(0, 99)]
  flushProgress()
}

function removeBookmark(id: string) {
  bookmarks.value = bookmarks.value.filter((b) => b.id !== id)
  flushProgress()
}

function jumpToBookmark(bm: NovelBookmark) {
  drawerOpen.value = false
  loadChapter(bm.chapter, { restoreRatio: bm.scroll_ratio, recordJumpBack: true })
}

function jumpBack() {
  if (!jumpBackPos.value) return
  const target = jumpBackPos.value
  jumpBackPos.value = null
  loadChapter(target.chapter, { restoreRatio: target.scrollRatio })
}

async function runSearch() {
  const q = searchInput.value.trim()
  if (!q || isPdf.value) {
    searchHits.value = []
    searchSubmitted.value = false
    return
  }
  searchLoading.value = true
  searchSubmitted.value = true
  try {
    searchHits.value = await invoke<NovelSearchHit[]>('search_novel_text', {
      itemId: props.manifest.item_id,
      query: q,
      maxResults: 80,
    })
  } catch {
    searchHits.value = []
  } finally {
    searchLoading.value = false
  }
}

function openDrawer(tab: DrawerTab) {
  if (drawerOpen.value && drawerTab.value === tab) {
    drawerOpen.value = false
    return
  }
  settingsOpen.value = false
  drawerTab.value = tab
  drawerOpen.value = true
  nextTick(() => {
    if (tab === 'search') {
      searchInputEl.value?.focus()
    } else if (tab === 'toc' && tocListEl.value) {
      const activeEl = tocListEl.value.querySelector('[data-active="true"]')
      activeEl?.scrollIntoView({ block: 'center' })
    }
  })
}

async function toggleFullscreen() {
  try {
    if (!document.fullscreenElement) {
      await document.documentElement.requestFullscreen()
      isFullscreen.value = true
    } else {
      await document.exitFullscreen()
      isFullscreen.value = false
    }
  } catch {
    // ignore fullscreen permission errors
  }
}

function onFullscreenChange() {
  isFullscreen.value = Boolean(document.fullscreenElement)
  if (prefs.value.readMode !== 'scroll') {
    nextTick(() => recalcPagination(true))
  }
}

function resetPrefs() {
  prefs.value = { ...DEFAULT_PREFS }
}

function onKeyDown(e: KeyboardEvent) {
  const target = e.target as HTMLElement | null
  const inInput =
    target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable)

  if (e.key === 'Escape') {
    e.preventDefault()
    if (settingsOpen.value) {
      settingsOpen.value = false
    } else if (drawerOpen.value) {
      drawerOpen.value = false
    } else {
      flushProgress()
      emit('close')
    }
    return
  }

  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') {
    e.preventDefault()
    openDrawer('search')
    return
  }

  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'b') {
    e.preventDefault()
    addBookmark()
    return
  }

  if (inInput) return

  if (e.key === 'ArrowRight' || e.key === 'PageDown' || e.key === ' ') {
    e.preventDefault()
    turnPage(1)
  } else if (e.key === 'ArrowLeft' || e.key === 'PageUp') {
    e.preventDefault()
    turnPage(-1)
  } else if (e.key === '[') {
    e.preventDefault()
    if (currentChapterIndex.value > 0) loadChapter(currentChapterIndex.value - 1)
  } else if (e.key === ']') {
    e.preventDefault()
    if (currentChapterIndex.value < totalChapters.value - 1) {
      loadChapter(currentChapterIndex.value + 1)
    }
  } else if (e.key.toLowerCase() === 't') {
    e.preventDefault()
    openDrawer('toc')
  } else if (e.key === 'F11') {
    e.preventDefault()
    toggleFullscreen()
  }
}

function formatCharCount(n: number): string {
  if (n >= 10000) return `${(n / 10000).toFixed(1)} 万字`
  return `${n} 字`
}

function formatTime(ts: number): string {
  const d = new Date(ts * 1000)
  const pad = (v: number) => String(v).padStart(2, '0')
  return `${d.getMonth() + 1}/${d.getDate()} ${pad(d.getHours())}:${pad(d.getMinutes())}`
}

onMounted(() => {
  bookmarks.value = props.initialProgress?.bookmarks ? [...props.initialProgress.bookmarks] : []
  const startChapter = props.initialProgress?.chapter ?? 0
  const startRatio = props.initialProgress?.scroll_ratio ?? 0
  if (!isPdf.value && totalChapters.value > 0) {
    loadChapter(startChapter, { restoreRatio: startRatio })
  }
  window.addEventListener('keydown', onKeyDown)
  document.addEventListener('fullscreenchange', onFullscreenChange)

  resizeObserver = new ResizeObserver(() => {
    if (prefs.value.readMode !== 'scroll') {
      recalcPagination(true)
    }
  })
  if (pagedViewportEl.value) {
    resizeObserver.observe(pagedViewportEl.value)
  }
})

watch(pagedViewportEl, (el) => {
  if (el && resizeObserver) {
    resizeObserver.observe(el)
    nextTick(() => recalcPagination(true))
  }
})

onBeforeUnmount(() => {
  if (saveTimer) clearTimeout(saveTimer)
  if (scrubLoadTimer) clearTimeout(scrubLoadTimer)
  flushProgress()
  window.removeEventListener('keydown', onKeyDown)
  document.removeEventListener('fullscreenchange', onFullscreenChange)
  resizeObserver?.disconnect()
  if (document.fullscreenElement) {
    document.exitFullscreen().catch(() => {})
  }
})
</script>

<template>
  <div
    class="fixed inset-0 z-50 flex flex-col select-none transition-colors duration-200"
    :style="{ backgroundColor: activeTheme.bg, color: activeTheme.text }"
  >
    <!-- Top Header Bar -->
    <header
      class="h-12 shrink-0 px-3 sm:px-4 flex items-center justify-between gap-3 border-b transition-colors"
      :style="{ backgroundColor: activeTheme.surface, borderColor: activeTheme.border }"
    >
      <div class="flex items-center gap-2 min-w-0">
        <button
          type="button"
          class="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-xs font-medium hover:opacity-80 transition"
          :style="{ color: activeTheme.text }"
          title="返回书架 (Esc)"
          @click="flushProgress(); emit('close')"
        >
          <ArrowLeft class="w-4 h-4" />
          <span class="hidden sm:inline">返回</span>
        </button>

        <div class="h-4 w-px opacity-25" :style="{ backgroundColor: activeTheme.text }" />

        <div class="min-w-0">
          <div class="text-sm font-semibold truncate">{{ manifest.title }}</div>
          <div class="text-[11px] truncate flex items-center gap-2" :style="{ color: activeTheme.muted }">
            <span v-if="manifest.author">{{ manifest.author }}</span>
            <span v-if="currentChapterMeta" class="truncate">{{ currentChapterMeta.title }}</span>
            <span v-else-if="isPdf">PDF 文档</span>
          </div>
        </div>
      </div>

      <div class="flex items-center gap-1 shrink-0">
        <!-- Jump Back Button (inspired by Readest) -->
        <button
          v-if="jumpBackPos"
          type="button"
          class="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs font-medium border transition hover:opacity-90 mr-1"
          :style="{ borderColor: activeTheme.border, color: activeTheme.accent }"
          :title="`返回：${jumpBackPos.label}`"
          @click="jumpBack"
        >
          <Undo2 class="w-3.5 h-3.5" />
          <span class="hidden md:inline">返回跳转前</span>
        </button>

        <template v-if="!isPdf">
          <button
            type="button"
            class="p-2 rounded-lg transition hover:opacity-80"
            :style="{
              backgroundColor: drawerOpen && drawerTab === 'toc' ? activeTheme.border : 'transparent',
            }"
            title="目录 (T)"
            @click="openDrawer('toc')"
          >
            <List class="w-4 h-4" />
          </button>

          <button
            type="button"
            class="p-2 rounded-lg transition hover:opacity-80"
            :style="{
              backgroundColor: drawerOpen && drawerTab === 'search' ? activeTheme.border : 'transparent',
            }"
            title="全文搜索 (Ctrl+F)"
            @click="openDrawer('search')"
          >
            <Search class="w-4 h-4" />
          </button>

          <button
            type="button"
            class="p-2 rounded-lg transition hover:opacity-80"
            title="添加书签 (Ctrl+B)"
            @click="addBookmark"
          >
            <BookmarkPlus class="w-4 h-4" />
          </button>

          <button
            type="button"
            class="p-2 rounded-lg transition hover:opacity-80"
            :style="{
              backgroundColor: drawerOpen && drawerTab === 'bookmarks' ? activeTheme.border : 'transparent',
            }"
            title="书签列表"
            @click="openDrawer('bookmarks')"
          >
            <Bookmark class="w-4 h-4" />
          </button>

          <button
            type="button"
            class="p-2 rounded-lg transition hover:opacity-80"
            :style="{
              backgroundColor: settingsOpen ? activeTheme.border : 'transparent',
            }"
            title="阅读设置（主题、字体、排版）"
            @click="settingsOpen = !settingsOpen; if (settingsOpen) drawerOpen = false"
          >
            <SlidersHorizontal class="w-4 h-4" />
          </button>
        </template>

        <button
          v-else
          type="button"
          class="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-xs border transition hover:opacity-80"
          :style="{ borderColor: activeTheme.border }"
          @click="emit('openExternal', manifest.abs_path)"
        >
          <ExternalLink class="w-3.5 h-3.5" />
          系统默认程序打开
        </button>

        <button
          type="button"
          class="p-2 rounded-lg transition hover:opacity-80"
          title="全屏 (F11)"
          @click="toggleFullscreen"
        >
          <Minimize2 v-if="isFullscreen" class="w-4 h-4" />
          <Maximize2 v-else class="w-4 h-4" />
        </button>
      </div>
    </header>

    <!-- Main Reader Body -->
    <div class="relative flex-1 min-h-0 flex overflow-hidden">
      <!-- PDF Native WebView Viewer -->
      <div v-if="isPdf" class="flex-1 flex flex-col">
        <iframe
          :src="pdfUrl"
          class="w-full h-full border-0 bg-neutral-900"
          :title="manifest.title"
        />
      </div>

      <!-- Reflowable TXT / EPUB / MD Reader -->
      <template v-else>
        <!-- Vertical Scroll Mode -->
        <div
          v-if="prefs.readMode === 'scroll'"
          ref="scrollViewportEl"
          class="flex-1 overflow-y-auto px-5 sm:px-10 py-8 select-text"
          @scroll.passive="onScrollViewport"
          @click="settingsOpen = false"
        >
          <div
            class="mx-auto"
            :style="{ maxWidth: `${prefs.maxWidth}px` }"
          >
            <div v-if="loadingChapter" class="py-24 text-center text-sm" :style="{ color: activeTheme.muted }">
              正在加载章节…
            </div>
            <div v-else-if="chapterError" class="py-20 text-center text-sm text-rose-500">
              {{ chapterError }}
            </div>
            <article v-else-if="chapterContent" class="ds-novel-article" :class="{ 'ds-collapse-blanks': prefs.collapseBlankLines }">
              <h1
                class="font-bold tracking-tight mb-8 pb-4 border-b"
                :style="{
                  fontFamily: activeFont.family,
                  fontSize: `${Math.round(prefs.fontSize * 1.32)}px`,
                  borderColor: activeTheme.border,
                }"
              >
                {{ chapterContent.title }}
              </h1>
              <!-- Safe backend-sanitized HTML -->
              <div
                class="ds-novel-body"
                :style="readerContentStyle"
                v-html="renderedHtml"
              />

              <!-- End of Chapter Nav -->
              <div
                class="mt-14 pt-6 border-t flex items-center justify-between gap-3 select-none"
                :style="{ borderColor: activeTheme.border }"
              >
                <button
                  type="button"
                  class="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg border text-sm font-medium disabled:opacity-35 transition hover:opacity-85"
                  :style="{ borderColor: activeTheme.border }"
                  :disabled="currentChapterIndex <= 0"
                  @click="loadChapter(currentChapterIndex - 1)"
                >
                  <ChevronLeft class="w-4 h-4" />
                  上一章
                </button>
                <span class="text-xs font-mono" :style="{ color: activeTheme.muted }">
                  {{ currentChapterIndex + 1 }} / {{ totalChapters }}
                </span>
                <button
                  type="button"
                  class="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg border text-sm font-medium disabled:opacity-35 transition hover:opacity-85"
                  :style="{ borderColor: activeTheme.border }"
                  :disabled="currentChapterIndex >= totalChapters - 1"
                  @click="loadChapter(currentChapterIndex + 1)"
                >
                  下一章
                  <ChevronRight class="w-4 h-4" />
                </button>
              </div>
            </article>
          </div>
        </div>

        <!-- Paginated Mode (1-col or 2-col CSS multi-column, inspired by foliate-js) -->
        <div
          v-else
          class="flex-1 flex flex-col items-center justify-center px-6 sm:px-12 py-6 overflow-hidden select-text"
          @click="settingsOpen = false"
        >
          <div
            ref="pagedViewportEl"
            class="w-full h-full overflow-hidden relative cursor-pointer"
            :style="{ maxWidth: prefs.readMode === 'paged2' ? `${Math.max(prefs.maxWidth * 1.45, 1080)}px` : `${prefs.maxWidth}px` }"
            @click="handlePagedAreaClick"
          >
            <div v-if="loadingChapter" class="h-full flex items-center justify-center text-sm" :style="{ color: activeTheme.muted }">
              正在排版章节…
            </div>
            <div v-else-if="chapterError" class="h-full flex items-center justify-center text-sm text-rose-500">
              {{ chapterError }}
            </div>
            <div
              v-else-if="chapterContent"
              ref="pagedTrackEl"
              class="ds-novel-paged-track h-full transition-transform duration-200 ease-out"
              :class="{ 'ds-collapse-blanks': prefs.collapseBlankLines }"
              :style="{
                ...pagedColumnStyle,
                columnWidth: prefs.readMode === 'paged2' ? 'calc(50% - 28px)' : '100%',
                transform: `translateX(-${pagedIndex * 100}%)`,
              }"
            >
              <h1
                class="font-bold tracking-tight mb-6 pb-3 border-b"
                :style="{
                  fontSize: `${Math.round(prefs.fontSize * 1.26)}px`,
                  borderColor: activeTheme.border,
                }"
              >
                {{ chapterContent.title }}
              </h1>
              <div class="ds-novel-body" v-html="renderedHtml" />
            </div>
          </div>
        </div>
      </template>

      <!-- Slide-Over Drawer (TOC / Bookmarks / Search) -->
      <aside
        v-if="drawerOpen && !isPdf"
        class="absolute top-0 left-0 bottom-0 w-80 max-w-[86vw] z-20 border-r shadow-2xl flex flex-col"
        :style="{ backgroundColor: activeTheme.surface, borderColor: activeTheme.border }"
      >
        <div class="flex items-center border-b px-2 pt-2 gap-1" :style="{ borderColor: activeTheme.border }">
          <button
            v-for="tab in ([
              { key: 'toc', label: `目录 (${totalChapters})` },
              { key: 'bookmarks', label: `书签 (${bookmarks.length})` },
              { key: 'search', label: '搜索' },
            ] as const)"
            :key="tab.key"
            type="button"
            class="flex-1 py-2 text-xs font-medium border-b-2 transition"
            :style="{
              borderColor: drawerTab === tab.key ? activeTheme.accent : 'transparent',
              color: drawerTab === tab.key ? activeTheme.text : activeTheme.muted,
            }"
            @click="drawerTab = tab.key"
          >
            {{ tab.label }}
          </button>
          <button
            type="button"
            class="p-1.5 rounded hover:opacity-75 mb-1"
            @click="drawerOpen = false"
          >
            <X class="w-4 h-4" />
          </button>
        </div>

        <!-- TOC Tab -->
        <div v-if="drawerTab === 'toc'" class="flex-1 flex flex-col min-h-0">
          <div class="p-2.5 border-b" :style="{ borderColor: activeTheme.border }">
            <input
              v-model="tocFilter"
              placeholder="筛选章节标题..."
              class="w-full px-2.5 py-1.5 rounded-lg text-xs border bg-transparent focus:outline-none"
              :style="{ borderColor: activeTheme.border, color: activeTheme.text }"
            />
          </div>
          <div ref="tocListEl" class="flex-1 overflow-y-auto p-1.5 space-y-0.5">
            <button
              v-for="ch in filteredChapters"
              :key="ch.index"
              type="button"
              :data-active="ch.index === currentChapterIndex ? 'true' : 'false'"
              class="w-full px-2.5 py-2 rounded-lg text-left text-xs flex items-center justify-between gap-2 transition hover:opacity-90"
              :style="{
                backgroundColor: ch.index === currentChapterIndex ? activeTheme.border : 'transparent',
                color: ch.index === currentChapterIndex ? activeTheme.accent : activeTheme.text,
                fontWeight: ch.index === currentChapterIndex ? '600' : '400',
              }"
              @click="drawerOpen = false; loadChapter(ch.index, { recordJumpBack: true })"
            >
              <span class="truncate">{{ ch.title }}</span>
              <span class="text-[10px] font-mono shrink-0" :style="{ color: activeTheme.muted }">
                {{ formatCharCount(ch.char_count) }}
              </span>
            </button>
          </div>
        </div>

        <!-- Bookmarks Tab -->
        <div v-else-if="drawerTab === 'bookmarks'" class="flex-1 flex flex-col min-h-0">
          <div class="p-2.5 border-b flex items-center justify-between" :style="{ borderColor: activeTheme.border }">
            <span class="text-[11px]" :style="{ color: activeTheme.muted }">快捷键 Ctrl+B 添加当前位置</span>
            <button
              type="button"
              class="inline-flex items-center gap-1 px-2 py-1 rounded text-xs font-medium border hover:opacity-80"
              :style="{ borderColor: activeTheme.border, color: activeTheme.accent }"
              @click="addBookmark"
            >
              <BookmarkPlus class="w-3.5 h-3.5" />
              添加
            </button>
          </div>
          <div class="flex-1 overflow-y-auto p-2 space-y-2">
            <div v-if="bookmarks.length === 0" class="py-12 text-center text-xs" :style="{ color: activeTheme.muted }">
              暂无书签
            </div>
            <div
              v-for="bm in bookmarks"
              :key="bm.id"
              class="p-2.5 rounded-lg border cursor-pointer transition hover:opacity-90 group"
              :style="{ borderColor: activeTheme.border }"
              @click="jumpToBookmark(bm)"
            >
              <div class="flex items-center justify-between gap-2 mb-1">
                <span class="text-xs font-semibold truncate" :style="{ color: activeTheme.accent }">
                  {{ bm.chapter_title }}
                </span>
                <button
                  type="button"
                  class="p-1 rounded opacity-60 hover:opacity-100 shrink-0"
                  title="删除书签"
                  @click.stop="removeBookmark(bm.id)"
                >
                  <Trash2 class="w-3 h-3" />
                </button>
              </div>
              <p class="text-[11px] line-clamp-2 leading-relaxed" :style="{ color: activeTheme.muted }">
                {{ bm.excerpt }}
              </p>
              <div class="mt-1 text-[10px] font-mono opacity-70" :style="{ color: activeTheme.muted }">
                {{ Math.round(bm.scroll_ratio * 100) }}% · {{ formatTime(bm.created_at) }}
              </div>
            </div>
          </div>
        </div>

        <!-- In-Book Search Tab -->
        <div v-else class="flex-1 flex flex-col min-h-0">
          <form
            class="p-2.5 border-b flex items-center gap-1.5"
            :style="{ borderColor: activeTheme.border }"
            @submit.prevent="runSearch"
          >
            <input
              ref="searchInputEl"
              v-model="searchInput"
              placeholder="输入关键词回车搜索全书..."
              class="flex-1 px-2.5 py-1.5 rounded-lg text-xs border bg-transparent focus:outline-none"
              :style="{ borderColor: activeTheme.border, color: activeTheme.text }"
            />
            <button
              type="submit"
              class="px-2.5 py-1.5 rounded-lg text-xs font-medium text-white shrink-0"
              :style="{ backgroundColor: activeTheme.accent }"
            >
              搜索
            </button>
          </form>
          <div class="flex-1 overflow-y-auto p-2 space-y-1.5">
            <div v-if="searchLoading" class="py-10 text-center text-xs" :style="{ color: activeTheme.muted }">
              正在全文检索…
            </div>
            <div
              v-else-if="searchSubmitted && searchHits.length === 0"
              class="py-10 text-center text-xs"
              :style="{ color: activeTheme.muted }"
            >
              未找到匹配内容
            </div>
            <button
              v-for="(hit, idx) in searchHits"
              :key="`${hit.chapter_index}-${hit.char_offset}-${idx}`"
              type="button"
              class="w-full p-2.5 rounded-lg border text-left transition hover:opacity-90"
              :style="{ borderColor: activeTheme.border }"
              @click="drawerOpen = false; loadChapter(hit.chapter_index, { recordJumpBack: true })"
            >
              <div class="text-[11px] font-semibold truncate mb-1" :style="{ color: activeTheme.accent }">
                {{ hit.chapter_title }}
              </div>
              <div class="text-xs leading-relaxed line-clamp-3" :style="{ color: activeTheme.text }">
                {{ hit.snippet }}
              </div>
            </button>
          </div>
        </div>
      </aside>

      <!-- Typography & Theme Popover -->
      <aside
        v-if="settingsOpen && !isPdf"
        class="absolute top-2 right-3 w-80 max-w-[90vw] max-h-[calc(100%-1rem)] overflow-y-auto z-20 rounded-xl border shadow-2xl p-4 space-y-4"
        :style="{ backgroundColor: activeTheme.surface, borderColor: activeTheme.border }"
      >
        <div class="flex items-center justify-between">
          <span class="text-xs font-semibold">阅读外观与排版</span>
          <button
            type="button"
            class="inline-flex items-center gap-1 text-[11px] hover:opacity-80"
            :style="{ color: activeTheme.muted }"
            @click="resetPrefs"
          >
            <RotateCcw class="w-3 h-3" />
            恢复默认
          </button>
        </div>

        <!-- 5 Curated Themes -->
        <div class="space-y-1.5">
          <div class="text-[11px]" :style="{ color: activeTheme.muted }">阅读主题</div>
          <div class="grid grid-cols-5 gap-1.5">
            <button
              v-for="t in Object.values(THEMES)"
              :key="t.id"
              type="button"
              class="flex flex-col items-center gap-1 p-1.5 rounded-lg border text-[10px] transition"
              :style="{
                borderColor: prefs.theme === t.id ? activeTheme.accent : activeTheme.border,
              }"
              @click="prefs.theme = t.id"
            >
              <span
                class="w-6 h-6 rounded-full border shadow-inner"
                :style="{ backgroundColor: t.swatch, borderColor: activeTheme.border }"
              />
              <span>{{ t.label }}</span>
            </button>
          </div>
        </div>

        <!-- Reading Mode -->
        <div class="space-y-1.5">
          <div class="text-[11px]" :style="{ color: activeTheme.muted }">阅读模式</div>
          <div class="grid grid-cols-3 gap-1.5">
            <button
              v-for="m in ([
                { key: 'scroll', label: '连续滚动' },
                { key: 'paged1', label: '单栏翻页' },
                { key: 'paged2', label: '双栏翻页' },
              ] as const)"
              :key="m.key"
              type="button"
              class="py-1.5 px-2 rounded-lg border text-xs font-medium transition"
              :style="{
                borderColor: prefs.readMode === m.key ? activeTheme.accent : activeTheme.border,
                color: prefs.readMode === m.key ? activeTheme.accent : activeTheme.text,
              }"
              @click="prefs.readMode = m.key"
            >
              {{ m.label }}
            </button>
          </div>
        </div>

        <!-- Font Family -->
        <div class="space-y-1.5">
          <div class="text-[11px]" :style="{ color: activeTheme.muted }">字体</div>
          <div class="grid grid-cols-4 gap-1.5">
            <button
              v-for="(f, key) in FONTS"
              :key="key"
              type="button"
              class="py-1.5 rounded-lg border text-xs transition"
              :style="{
                fontFamily: f.family,
                borderColor: prefs.font === key ? activeTheme.accent : activeTheme.border,
                color: prefs.font === key ? activeTheme.accent : activeTheme.text,
              }"
              @click="prefs.font = key"
            >
              {{ f.label }}
            </button>
          </div>
        </div>

        <!-- Sliders -->
        <div class="space-y-3 text-xs">
          <label class="block space-y-1">
            <div class="flex justify-between">
              <span :style="{ color: activeTheme.muted }">字号</span>
              <span class="font-mono">{{ prefs.fontSize }}px</span>
            </div>
            <input v-model.number="prefs.fontSize" type="range" min="14" max="34" step="1" class="w-full accent-sky-500" />
          </label>

          <label class="block space-y-1">
            <div class="flex justify-between">
              <span :style="{ color: activeTheme.muted }">行高</span>
              <span class="font-mono">{{ prefs.lineHeight.toFixed(2) }}</span>
            </div>
            <input v-model.number="prefs.lineHeight" type="range" min="1.4" max="2.4" step="0.05" class="w-full accent-sky-500" />
          </label>

          <label class="block space-y-1">
            <div class="flex justify-between">
              <span :style="{ color: activeTheme.muted }">段间距</span>
              <span class="font-mono">{{ prefs.paraSpacing.toFixed(2) }}em</span>
            </div>
            <input v-model.number="prefs.paraSpacing" type="range" min="0.2" max="2.0" step="0.05" class="w-full accent-sky-500" />
          </label>

          <label class="block space-y-1">
            <div class="flex justify-between">
              <span :style="{ color: activeTheme.muted }">版心宽度</span>
              <span class="font-mono">{{ prefs.maxWidth }}px</span>
            </div>
            <input v-model.number="prefs.maxWidth" type="range" min="560" max="1000" step="20" class="w-full accent-sky-500" />
          </label>

          <label class="block space-y-1">
            <div class="flex justify-between">
              <span :style="{ color: activeTheme.muted }">屏幕亮度</span>
              <span class="font-mono">{{ prefs.brightness }}%</span>
            </div>
            <input v-model.number="prefs.brightness" type="range" min="50" max="100" step="2" class="w-full accent-sky-500" />
          </label>
        </div>

        <!-- Toggles -->
        <div class="space-y-2 pt-2 border-t text-xs" :style="{ borderColor: activeTheme.border }">
          <label class="flex items-center justify-between cursor-pointer">
            <span>中文首行缩进 (2em)</span>
            <input v-model="prefs.indent" type="checkbox" class="accent-sky-500" />
          </label>
          <label class="flex items-center justify-between cursor-pointer">
            <span>两端对齐</span>
            <input
              type="checkbox"
              :checked="prefs.textAlign === 'justify'"
              class="accent-sky-500"
              @change="prefs.textAlign = ($event.target as HTMLInputElement).checked ? 'justify' : 'left'"
            />
          </label>
          <label class="flex items-center justify-between cursor-pointer">
            <span>合并多余空行</span>
            <input v-model="prefs.collapseBlankLines" type="checkbox" class="accent-sky-500" />
          </label>
          <label class="flex items-center justify-between cursor-pointer">
            <span>对话引号高亮（「」/“”）</span>
            <input v-model="prefs.dialogueHighlight" type="checkbox" class="accent-sky-500" />
          </label>
        </div>
      </aside>
    </div>

    <!-- Bottom Progress & Chapter Bar -->
    <footer
      v-if="!isPdf"
      class="h-11 shrink-0 px-3 sm:px-5 border-t flex items-center gap-3 text-xs"
      :style="{ backgroundColor: activeTheme.surface, borderColor: activeTheme.border }"
    >
      <button
        type="button"
        class="p-1 rounded hover:opacity-80 disabled:opacity-30"
        :disabled="currentChapterIndex <= 0"
        title="上一章 ([)"
        @click="loadChapter(currentChapterIndex - 1)"
      >
        <ChevronLeft class="w-4 h-4" />
      </button>

      <div class="relative flex-1 flex items-center min-w-0">
        <!-- Real-time Scrubbing Preview Tooltip -->
        <div
          v-if="isScrubbing"
          class="absolute bottom-full mb-2.5 px-2.5 py-1 rounded-lg border shadow-xl text-[11px] font-medium whitespace-nowrap pointer-events-none z-30 -translate-x-1/2"
          :style="{
            left: `${Math.min(92, Math.max(8, scrubRatio * 100))}%`,
            backgroundColor: activeTheme.surface,
            borderColor: activeTheme.border,
            color: activeTheme.text,
          }"
        >
          <span>第 {{ scrubPreviewInfo.page }} / {{ totalEstimatedPages }} 页</span>
          <span class="mx-1 opacity-40">·</span>
          <span>{{ scrubPreviewInfo.chapterTitle }}</span>
          <span class="mx-1 opacity-40">·</span>
          <span class="font-mono" :style="{ color: activeTheme.accent }">{{ scrubPreviewInfo.percent }}%</span>
        </div>

        <input
          type="range"
          min="0"
          max="1000"
          step="1"
          :value="sliderValue"
          class="w-full h-1.5 accent-sky-500 cursor-pointer"
          title="拖动实时跳转整本书任意位置（按页数）"
          @input="onProgressInput(($event.target as HTMLInputElement).value)"
          @change="onProgressChange(($event.target as HTMLInputElement).value)"
        />
      </div>

      <button
        type="button"
        class="p-1 rounded hover:opacity-80 disabled:opacity-30"
        :disabled="currentChapterIndex >= totalChapters - 1"
        title="下一章 (])"
        @click="loadChapter(currentChapterIndex + 1)"
      >
        <ChevronRight class="w-4 h-4" />
      </button>

      <div class="hidden sm:flex items-center gap-2 font-mono text-[11px] shrink-0" :style="{ color: activeTheme.muted }">
        <span>第 {{ estimatedCurrentPage }}/{{ totalEstimatedPages }} 页</span>
        <span>·</span>
        <span>{{ currentChapterIndex + 1 }}/{{ totalChapters }} 章</span>
        <span>·</span>
        <span>{{ overallPercent }}%</span>
        <span v-if="manifest.total_chars > 0">· {{ formatCharCount(manifest.total_chars) }}</span>
      </div>
    </footer>

    <!-- Software Brightness Dimmer Overlay -->
    <div
      v-if="prefs.brightness < 100"
      class="fixed inset-0 pointer-events-none z-[60]"
      :style="{ backgroundColor: `rgba(0, 0, 0, ${(100 - prefs.brightness) / 100})` }"
    />
  </div>
</template>

<style scoped>
.ds-novel-body :deep(p) {
  margin-top: 0;
  margin-bottom: var(--ds-novel-para-gap, 0.75em);
  text-indent: var(--ds-novel-indent, 2em);
  word-break: break-word;
}

.ds-novel-body :deep(p.ds-blank) {
  height: 0.7em;
  margin-bottom: 0;
  text-indent: 0;
}

.ds-collapse-blanks .ds-novel-body :deep(p.ds-blank) {
  display: none;
}

.ds-novel-body :deep(p.ds-list-item) {
  text-indent: 0;
  padding-left: 1em;
}

.ds-novel-body :deep(h1),
.ds-novel-body :deep(h2),
.ds-novel-body :deep(h3) {
  text-indent: 0;
  font-weight: 700;
  margin: 1.2em 0 0.6em;
}

.ds-novel-body :deep(blockquote) {
  text-indent: 0;
  border-left: 3px solid currentColor;
  opacity: 0.85;
  padding-left: 1em;
  margin: 0.8em 0;
}

.ds-novel-body :deep(pre) {
  text-indent: 0;
  padding: 0.75em 1em;
  border-radius: 0.5rem;
  background: rgba(128, 128, 128, 0.12);
  overflow-x: auto;
  font-size: 0.88em;
}

.ds-novel-body :deep(hr.ds-divider) {
  border: 0;
  border-top: 1px dashed currentColor;
  opacity: 0.28;
  margin: 1.4em auto;
  width: 48%;
}

.ds-novel-body :deep(.ds-dialogue) {
  color: var(--ds-novel-dialogue, inherit);
}

.ds-novel-paged-track {
  column-fill: auto;
  height: 100%;
}
</style>
