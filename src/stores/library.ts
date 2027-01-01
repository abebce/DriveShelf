import { defineStore } from 'pinia'
import { computed, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import type {
  AppConfig,
  AudioManifest,
  AudioProgress,
  CleanupApplyEntry,
  CleanupProposal,
  ComicManifest,
  ComicProgress,
  ComicTab,
  ComicTabGroup,
  ComicTabGroupColor,
  ComicVolumeGroupApplyEntry,
  ComicVolumeGroupProposal,
  CoverSourceInfo,
  CropRect,
  DeleteComicResult,
  EnvironmentInfo,
  Item,
  ItemUpdate,
  Library,
  MediaType,
  NovelManifest,
  NovelProgress,
  ScanResult,
  Tag,
  TagNamespace,
  VideoEpisode,
  VideoManifest,
  VideoProgress,
} from '../types'
import { displayTagFilter, formatTag, MEDIA_LABELS, normalizeNamespace } from '../utils/format'
import {
  parseAudioProgress,
  parseComicProgress,
  parseNovelProgress,
  parseVideoProgress,
} from '../utils/reader'
import { pruneEmptyTabGroups, resolveNextActiveTabId, TAB_GROUP_COLORS } from '../utils/tabs'

export type RatingFilter = 'all' | '5' | '4' | '3' | '2' | '1' | '4plus' | '3plus' | 'unrated'
export type ClearedFilter = 'all' | 'cleared' | 'uncleared'
export type ReviewFilter = 'all' | 'has_review' | 'no_review'
export type SortOption =
  | 'default'
  | 'manual'
  | 'updated_desc'
  | 'created_desc'
  | 'rating_desc'
  | 'recent_open'
  | 'play_time_desc'
  | 'title_asc'

const VIEW_PREFS_STORAGE_KEY = 'driveshelf_view_prefs_v1'
const VALID_MEDIA_TYPES: ReadonlyArray<MediaType> = ['game', 'comic', 'novel', 'video', 'audio']

interface PerMediaViewState {
  sortBy: SortOption
  ratingFilter: RatingFilter
  clearedFilter: ClearedFilter
  reviewFilter: ReviewFilter
  untaggedOnly: boolean
  selectedTagFilters: string[]
  activeVideoCategory: 'all' | 'movie' | 'series'
}

interface SavedViewPrefs {
  lastNav: MediaType
  perMedia: Partial<Record<MediaType, Partial<PerMediaViewState>>>
}

const ALLOWED_SORTS_BY_MEDIA: Record<MediaType, ReadonlyArray<SortOption>> = {
  comic: ['default', 'updated_desc', 'recent_open'],
  game: ['default', 'updated_desc', 'rating_desc', 'recent_open', 'play_time_desc'],
  novel: ['manual', 'updated_desc', 'rating_desc', 'recent_open'],
  video: ['updated_desc', 'rating_desc', 'recent_open'],
  audio: ['updated_desc', 'rating_desc', 'recent_open'],
}

function defaultSortFor(mediaType: MediaType): SortOption {
  if (mediaType === 'comic' || mediaType === 'game') return 'default'
  if (mediaType === 'novel') return 'manual'
  return 'updated_desc'
}

function normalizeSortFor(mediaType: MediaType, raw?: SortOption): SortOption {
  if (!raw) return defaultSortFor(mediaType)
  const mapped: SortOption = raw === 'created_desc' ? 'updated_desc' : raw
  return ALLOWED_SORTS_BY_MEDIA[mediaType].includes(mapped)
    ? mapped
    : defaultSortFor(mediaType)
}

function defaultViewStateFor(mediaType: MediaType): PerMediaViewState {
  return {
    sortBy: defaultSortFor(mediaType),
    ratingFilter: 'all',
    clearedFilter: 'all',
    reviewFilter: 'all',
    untaggedOnly: false,
    selectedTagFilters: [],
    activeVideoCategory: 'all',
  }
}

function mergeSavedViewState(
  mediaType: MediaType,
  saved?: Partial<PerMediaViewState>,
): PerMediaViewState {
  const base = defaultViewStateFor(mediaType)
  return {
    ...base,
    ...(saved ?? {}),
    sortBy: normalizeSortFor(mediaType, saved?.sortBy),
  }
}

function loadSavedViewPrefs(): SavedViewPrefs {
  try {
    const raw = localStorage.getItem(VIEW_PREFS_STORAGE_KEY)
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<SavedViewPrefs>
      const lastNav =
        parsed.lastNav && VALID_MEDIA_TYPES.includes(parsed.lastNav) ? parsed.lastNav : 'game'
      return {
        lastNav,
        perMedia: parsed.perMedia && typeof parsed.perMedia === 'object' ? parsed.perMedia : {},
      }
    }
  } catch {
    // ignore corrupted localStorage value
  }
  return { lastNav: 'game', perMedia: {} }
}

function persistViewPrefs(prefs: SavedViewPrefs) {
  try {
    localStorage.setItem(VIEW_PREFS_STORAGE_KEY, JSON.stringify(prefs))
  } catch {
    // ignore storage quota errors
  }
}

const LANDSCAPE_COLS_STORAGE_KEY = 'driveshelf_landscape_columns'

function loadLandscapeColumns(): 4 | 5 {
  try {
    return localStorage.getItem(LANDSCAPE_COLS_STORAGE_KEY) === '5' ? 5 : 4
  } catch {
    return 4
  }
}

export const useLibraryStore = defineStore('library', () => {
  const savedViewPrefs = loadSavedViewPrefs()
  const initialMedia = savedViewPrefs.lastNav
  const initialState: PerMediaViewState = mergeSavedViewState(
    initialMedia,
    savedViewPrefs.perMedia[initialMedia],
  )
  const perMediaState = ref<Record<MediaType, PerMediaViewState>>({
    game: mergeSavedViewState('game', savedViewPrefs.perMedia.game),
    comic: mergeSavedViewState('comic', savedViewPrefs.perMedia.comic),
    novel: mergeSavedViewState('novel', savedViewPrefs.perMedia.novel),
    video: mergeSavedViewState('video', savedViewPrefs.perMedia.video),
    audio: mergeSavedViewState('audio', savedViewPrefs.perMedia.audio),
  })

  const envInfo = ref<EnvironmentInfo | null>(null)
  const config = ref<AppConfig>({
    video_player_path: '',
    locale_emulator_path: '',
    seven_zip_path: '',
    ffmpeg_path: '',
    tmdb_api_key: '',
    write_sidecar: true,
    close_to_tray: false,
  })
  const libraries = ref<Library[]>([])
  const items = ref<Item[]>([])
  const tags = ref<Tag[]>([])
  const runningGameIds = ref<string[]>([])

  const activeNav = ref<MediaType | 'settings' | 'stats'>(initialMedia)
  const activeVideoCategory = ref<'all' | 'movie' | 'series'>(initialState.activeVideoCategory)
  const activeLibraryId = ref<number | null>(null)
  const searchQuery = ref('')
  const selectedTagFilters = ref<string[]>([...initialState.selectedTagFilters])
  const ratingFilter = ref<RatingFilter>(initialState.ratingFilter)
  const clearedFilter = ref<ClearedFilter>(initialState.clearedFilter)
  const reviewFilter = ref<ReviewFilter>('all')
  const untaggedOnly = ref(false)
  const sortBy = ref<SortOption>(initialState.sortBy)
  const viewMode = ref<'grid' | 'list'>('grid')
  const landscapeColumns = ref<4 | 5>(loadLandscapeColumns())

  function setLandscapeColumns(cols: 4 | 5) {
    landscapeColumns.value = cols
    try {
      localStorage.setItem(LANDSCAPE_COLS_STORAGE_KEY, String(cols))
    } catch {
      // ignore storage errors
    }
  }

  let switchingNav = false

  function isGameRunning(itemId: string): boolean {
    return runningGameIds.value.includes(itemId)
  }

  function snapshotCurrentMediaView() {
    if (switchingNav || activeNav.value === 'settings' || activeNav.value === 'stats') return
    const nav = activeNav.value
    perMediaState.value = {
      ...perMediaState.value,
      [nav]: {
        sortBy: sortBy.value,
        ratingFilter: ratingFilter.value,
        clearedFilter: clearedFilter.value,
        reviewFilter: reviewFilter.value,
        untaggedOnly: untaggedOnly.value,
        selectedTagFilters: [...selectedTagFilters.value],
        activeVideoCategory: activeVideoCategory.value,
      },
    }
    persistViewPrefs({
      lastNav: nav,
      perMedia: perMediaState.value,
    })
  }

  watch(
    [
      sortBy,
      ratingFilter,
      clearedFilter,
      reviewFilter,
      untaggedOnly,
      selectedTagFilters,
      activeVideoCategory,
    ],
    () => snapshotCurrentMediaView(),
    { deep: true },
  )

  const batchMode = ref(false)
  const batchSelectedIds = ref<string[]>([])
  const showVolumeGroupModal = ref(false)

  const selectedItemId = ref<string | null>(null)
  const comicTabs = ref<ComicTab[]>([])
  const comicTabGroups = ref<ComicTabGroup[]>([])
  const activeComicTabId = ref<string | null>(null)
  const comicReaderMinimized = ref(false)
  const activeAudio = ref<{ manifest: AudioManifest; initialProgress: AudioProgress | null } | null>(
    null,
  )
  const asmrMinimized = ref(false)
  const activeVideo = ref<{ manifest: VideoManifest; initialProgress: VideoProgress | null } | null>(
    null,
  )
  const activeNovel = ref<{ manifest: NovelManifest; initialProgress: NovelProgress | null } | null>(
    null,
  )
  const activeCoverCrop = ref<{ itemTitle: string; sourceInfo: CoverSourceInfo } | null>(null)
  const coverVersion = ref(0)
  const scanning = ref(false)
  const scanProgressText = ref('')
  const loading = ref(false)
  const toast = ref<{ message: string; type: 'info' | 'error' | 'success' } | null>(null)

  let toastTimer: ReturnType<typeof setTimeout> | null = null

  function showToast(message: string, type: 'info' | 'error' | 'success' = 'info') {
    toast.value = { message, type }
    if (toastTimer) clearTimeout(toastTimer)
    toastTimer = setTimeout(() => {
      toast.value = null
    }, 3200)
  }

  const selectedItem = computed(
    () => items.value.find((i) => i.id === selectedItemId.value) ?? null,
  )

  const navCounts = computed<Record<MediaType, number>>(() => {
    const counts: Record<MediaType, number> = { game: 0, comic: 0, video: 0, audio: 0, novel: 0 }
    for (const lib of libraries.value) {
      counts[lib.media_type] = (counts[lib.media_type] ?? 0) + lib.item_count
    }
    return counts
  })

  const groupedTags = computed<Record<TagNamespace, Tag[]>>(() => {
    const groups: Record<TagNamespace, Tag[]> = {
      circle: [],
      series: [],
      tag: [],
    }
    for (const tag of tags.value) {
      const ns = normalizeNamespace(tag.namespace)
      groups[ns].push(tag)
    }
    for (const ns of ['circle', 'series', 'tag'] as const) {
      groups[ns].sort((a, b) => a.sort_order - b.sort_order || a.id - b.id)
    }
    return groups
  })

  const hasActiveQuickFilters = computed(
    () =>
      ratingFilter.value !== 'all' ||
      clearedFilter.value !== 'all' ||
      reviewFilter.value !== 'all' ||
      untaggedOnly.value ||
      selectedTagFilters.value.length > 0,
  )

  function clearFilters() {
    selectedTagFilters.value = []
    ratingFilter.value = 'all'
    clearedFilter.value = 'all'
    reviewFilter.value = 'all'
    untaggedOnly.value = false
  }

  function switchNav(nav: MediaType | 'settings' | 'stats') {
    const changed = activeNav.value !== nav
    if (!changed) return

    // Save departing tab state before restoring target tab state
    if (activeNav.value !== 'settings' && activeNav.value !== 'stats') {
      snapshotCurrentMediaView()
    }

    switchingNav = true
    activeNav.value = nav
    activeLibraryId.value = null
    if (nav !== 'settings' && nav !== 'stats') {
      const saved = perMediaState.value[nav] ?? defaultViewStateFor(nav)
      sortBy.value = saved.sortBy
      ratingFilter.value = saved.ratingFilter
      clearedFilter.value = saved.clearedFilter
      reviewFilter.value = 'all'
      untaggedOnly.value = false
      selectedTagFilters.value = [...saved.selectedTagFilters]
      activeVideoCategory.value = saved.activeVideoCategory
      persistViewPrefs({
        lastNav: nav,
        perMedia: perMediaState.value,
      })
    }
    batchMode.value = false
    batchSelectedIds.value = []
    selectedItemId.value = null
    switchingNav = false
  }

  function toggleBatchMode(force?: boolean) {
    const next = force ?? !batchMode.value
    batchMode.value = next
    if (!next) {
      batchSelectedIds.value = []
    }
  }

  function toggleBatchSelect(itemId: string) {
    const idx = batchSelectedIds.value.indexOf(itemId)
    if (idx >= 0) batchSelectedIds.value.splice(idx, 1)
    else batchSelectedIds.value.push(itemId)
  }

  function selectAllVisible() {
    batchSelectedIds.value = items.value.map((i) => i.id)
  }

  function clearBatchSelection() {
    batchSelectedIds.value = []
  }

  let playTimeListening = false

  async function init() {
    try {
      if (!playTimeListening) {
        playTimeListening = true
        listen<{ item_id: string; play_time_sec: number }>('play-time-updated', (event) => {
          const { item_id, play_time_sec } = event.payload
          const target = items.value.find((i) => i.id === item_id)
          if (target) {
            target.play_time_sec = play_time_sec
          }
        }).catch(() => {})
        listen<{ item_id: string; running: boolean }>('game-running-changed', (event) => {
          const { item_id, running } = event.payload
          const exists = runningGameIds.value.includes(item_id)
          if (running && !exists) {
            runningGameIds.value = [...runningGameIds.value, item_id]
          } else if (!running && exists) {
            runningGameIds.value = runningGameIds.value.filter((id) => id !== item_id)
          }
        }).catch(() => {})
        listen<{ library_name: string; current: number; total: number }>(
          'scan-progress',
          (event) => {
            const { library_name, current, total } = event.payload
            if (scanning.value) {
              scanProgressText.value = `${library_name} ${current}/${total}`
            }
          },
        ).catch(() => {})
      }
      const [env, cfg, libs, running] = await Promise.all([
        invoke<EnvironmentInfo>('get_env_info'),
        invoke<AppConfig>('get_config'),
        invoke<Library[]>('list_libraries'),
        invoke<string[]>('get_running_games').catch(() => [] as string[]),
      ])
      envInfo.value = env
      config.value = cfg
      libraries.value = libs
      runningGameIds.value = running
      await refreshAll()
    } catch (e) {
      showToast(`初始化失败: ${String(e)}`, 'error')
    }
  }

  async function refreshAll() {
    if (activeNav.value === 'settings' || activeNav.value === 'stats') return
    loading.value = true
    try {
      const mediaType = activeNav.value
      const category =
        activeNav.value === 'video' && activeVideoCategory.value !== 'all'
          ? activeVideoCategory.value
          : undefined
      const baseQuery = {
        media_type: mediaType,
        category,
        library_id: activeLibraryId.value ?? undefined,
        search: searchQuery.value.trim() || undefined,
        tag_filters: selectedTagFilters.value,
        rating_filter: ratingFilter.value !== 'all' ? ratingFilter.value : undefined,
        cleared_filter: clearedFilter.value !== 'all' ? clearedFilter.value : undefined,
        untagged_only: untaggedOnly.value ? true : undefined,
        review_filter: reviewFilter.value !== 'all' ? reviewFilter.value : undefined,
        sort_by: sortBy.value,
      }
      const fetchAllItems = async (): Promise<Item[]> => {
        const pageSize = 500
        const maxPages = 40 // 最多安全加载 20,000 条，避免旧 LIMIT 500 截断
        const out: Item[] = []
        for (let page = 0; page < maxPages; page += 1) {
          const chunk = await invoke<Item[]>('query_items', {
            query: { ...baseQuery, limit: pageSize, offset: page * pageSize },
          })
          out.push(...chunk)
          if (chunk.length < pageSize) break
        }
        return out
      }
      const [fetchedItems, fetchedTags, fetchedLibs] = await Promise.all([
        fetchAllItems(),
        invoke<Tag[]>('list_tags', { mediaType }),
        invoke<Library[]>('list_libraries'),
      ])
      items.value = fetchedItems
      tags.value = fetchedTags
      libraries.value = fetchedLibs
      // 剔除已不在当前结果集中的多选 ID
      if (batchSelectedIds.value.length > 0) {
        const visibleSet = new Set(fetchedItems.map((i) => i.id))
        batchSelectedIds.value = batchSelectedIds.value.filter((id) => visibleSet.has(id))
      }
    } catch (e) {
      showToast(`加载列表失败: ${String(e)}`, 'error')
    } finally {
      loading.value = false
    }
  }

  async function scanAll(targetMediaType?: MediaType) {
    const scopeLibs = targetMediaType
      ? libraries.value.filter((l) => l.media_type === targetMediaType)
      : libraries.value
    if (scopeLibs.length === 0) {
      showToast(
        targetMediaType
          ? `尚未添加「${MEDIA_LABELS[targetMediaType]}」资源库目录`
          : '请先在「设置」中添加至少一个资源库目录',
        'info',
      )
      activeNav.value = 'settings'
      return
    }
    const labelPrefix = targetMediaType ? `${MEDIA_LABELS[targetMediaType]}刷新` : '刷新'
    scanning.value = true
    scanProgressText.value = '准备中...'
    try {
      const results = await invoke<ScanResult[]>('scan_all_libraries', {
        mediaType: targetMediaType ?? null,
      })
      const added = results.reduce((s, r) => s + r.added, 0)
      const recovered = results.reduce((s, r) => s + r.recovered, 0)
      const updated = results.reduce((s, r) => s + r.updated, 0)
      const cleaned = results.reduce((s, r) => s + (r.cleaned_titles ?? 0), 0)
      const tagsAdded = results.reduce((s, r) => s + (r.added_tags ?? 0), 0)
      const reordered = results.reduce((s, r) => s + (r.reordered_collections ?? 0), 0)
      const groupsFound = results.reduce((s, r) => s + (r.volume_groups_found ?? 0), 0)
      const errs = results.flatMap((r) => r.errors)
      const parts = [`新增 ${added}`, `更新 ${updated}`, `找回 ${recovered}`]
      if (cleaned > 0 || tagsAdded > 0) {
        parts.push(`整理标题 ${cleaned} / 标签 ${tagsAdded}`)
      }
      if (reordered > 0) {
        parts.push(`纠正分卷排序 ${reordered} 组`)
      }
      if (groupsFound > 0) {
        parts.push(`发现 ${groupsFound} 组可合并分卷`)
      }
      if (errs.length > 0) {
        showToast(`${labelPrefix}完成（${parts.join('，')}），有 ${errs.length} 条警告`, 'error')
      } else {
        showToast(`${labelPrefix}完成：${parts.join('，')}`, 'success')
      }
      if (added > 0 || updated > 0 || reordered > 0) {
        coverVersion.value += 1
      }
      await refreshAll()
    } catch (e) {
      showToast(`扫描失败: ${String(e)}`, 'error')
    } finally {
      scanning.value = false
      scanProgressText.value = ''
    }
  }

  async function addLibrary(name: string, mediaType: string, absPath: string) {
    try {
      await invoke<Library>('add_library', {
        name,
        mediaType,
        absPath,
        scanMode: 'auto',
      })
      showToast(`已添加资源库「${name}」`, 'success')
      libraries.value = await invoke<Library[]>('list_libraries')
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function removeLibrary(libraryId: number) {
    try {
      await invoke('remove_library', { libraryId })
      if (activeLibraryId.value === libraryId) activeLibraryId.value = null
      showToast('已移除资源库索引（原文件未删除）', 'success')
      libraries.value = await invoke<Library[]>('list_libraries')
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function saveConfig(next: AppConfig) {
    try {
      config.value = await invoke<AppConfig>('save_config', { config: next })
      envInfo.value = await invoke<EnvironmentInfo>('get_env_info')
      showToast('设置已保存', 'success')
    } catch (e) {
      showToast(`保存失败: ${String(e)}`, 'error')
    }
  }

  async function updateItem(itemId: string, update: ItemUpdate, opts?: { silent?: boolean }) {
    try {
      const updated = await invoke<Item>('update_item', { itemId, update })
      const idx = items.value.findIndex((i) => i.id === itemId)
      if (idx >= 0) items.value[idx] = updated
      if (!opts?.silent) {
        showToast('已保存', 'success')
      }
      return updated
    } catch (e) {
      showToast(`更新失败: ${String(e)}`, 'error')
      return null
    }
  }

  async function launchItem(itemId: string) {
    try {
      await invoke('launch_item', { itemId })
      const target = items.value.find((i) => i.id === itemId)
      if (target && target.media_type === 'game') {
        target.last_opened_at = Math.floor(Date.now() / 1000)
        target.play_count += 1
      }
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function listGameExecutables(itemId: string): Promise<string[]> {
    try {
      return await invoke<string[]>('list_game_executables', { itemId })
    } catch {
      return []
    }
  }

  async function openComic(item: Item, startVolumeIndex?: number) {
    try {
      const existing = comicTabs.value.find((t) => t.id === item.id)
      if (existing && startVolumeIndex == null) {
        activeComicTabId.value = existing.id
        comicReaderMinimized.value = false
        return
      }
      const manifest = await invoke<ComicManifest>('get_comic_pages', { itemId: item.id })
      let initialProgress = parseComicProgress(item.progress_json)
      if (
        startVolumeIndex != null &&
        manifest.volumes &&
        manifest.volumes[startVolumeIndex]
      ) {
        const targetVol = manifest.volumes[startVolumeIndex]
        initialProgress = {
          page: targetVol.start_page,
          total: manifest.pages.length,
          mode: initialProgress?.mode ?? 'single',
          rtl: false,
          volume_index: startVolumeIndex,
          volume_page: 0,
          volume_name: targetVol.name,
        }
      }
      if (existing) {
        existing.manifest = manifest
        existing.progress = initialProgress
        existing.jumpSeq = (existing.jumpSeq ?? 0) + 1
      } else {
        comicTabs.value.push({
          id: item.id,
          manifest,
          progress: initialProgress,
          groupId: null,
          jumpSeq: 0,
        })
      }
      activeComicTabId.value = item.id
      comicReaderMinimized.value = false
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  function switchComicTab(tabId: string) {
    if (!comicTabs.value.some((t) => t.id === tabId)) return
    activeComicTabId.value = tabId
    comicReaderMinimized.value = false
  }

  function minimizeComicReader() {
    comicReaderMinimized.value = true
  }

  function restoreComicReader(tabId?: string) {
    if (comicTabs.value.length === 0) return
    if (tabId && comicTabs.value.some((t) => t.id === tabId)) {
      activeComicTabId.value = tabId
    } else if (!activeComicTabId.value) {
      activeComicTabId.value = comicTabs.value[0].id
    }
    comicReaderMinimized.value = false
  }

  function closeComicTab(tabId: string) {
    const nextActive = resolveNextActiveTabId(comicTabs.value, tabId, activeComicTabId.value)
    comicTabs.value = comicTabs.value.filter((t) => t.id !== tabId)
    comicTabGroups.value = pruneEmptyTabGroups(comicTabs.value, comicTabGroups.value)
    activeComicTabId.value = nextActive
    if (comicTabs.value.length === 0) {
      comicReaderMinimized.value = false
    }
  }

  function closeOtherComicTabs(keepTabId: string) {
    const target = comicTabs.value.find((t) => t.id === keepTabId)
    if (!target) return
    comicTabs.value = [target]
    comicTabGroups.value = pruneEmptyTabGroups(comicTabs.value, comicTabGroups.value)
    activeComicTabId.value = keepTabId
  }

  function closeAllComicTabs() {
    comicTabs.value = []
    comicTabGroups.value = []
    activeComicTabId.value = null
    comicReaderMinimized.value = false
  }

  function reorderComicTabs(orderedIds: string[]) {
    const pos = new Map<string, number>()
    orderedIds.forEach((id, i) => pos.set(id, i))
    comicTabs.value = [...comicTabs.value].sort(
      (a, b) => (pos.get(a.id) ?? 9999) - (pos.get(b.id) ?? 9999),
    )
  }

  let groupSeq = 1
  function createComicTabGroup(tabIds: string[], name?: string, color?: ComicTabGroupColor) {
    const idSet = new Set(tabIds)
    const members = comicTabs.value.filter((t) => idSet.has(t.id))
    if (members.length === 0) return null
    const pickedColor =
      color ?? TAB_GROUP_COLORS[comicTabGroups.value.length % TAB_GROUP_COLORS.length].key
    const group: ComicTabGroup = {
      id: `grp-${Date.now()}-${groupSeq}`,
      name: name?.trim() || `组合 ${groupSeq}`,
      color: pickedColor,
      collapsed: false,
    }
    groupSeq += 1
    comicTabGroups.value.push(group)
    for (const t of members) {
      t.groupId = group.id
    }
    return group
  }

  function assignTabToGroup(tabId: string, groupId: string | null) {
    const tab = comicTabs.value.find((t) => t.id === tabId)
    if (!tab) return
    tab.groupId = groupId
    comicTabGroups.value = pruneEmptyTabGroups(comicTabs.value, comicTabGroups.value)
  }

  function updateComicTabGroup(
    groupId: string,
    patch: Partial<Pick<ComicTabGroup, 'name' | 'color' | 'collapsed'>>,
  ) {
    const g = comicTabGroups.value.find((x) => x.id === groupId)
    if (!g) return
    if (patch.name !== undefined) g.name = patch.name.trim() || g.name
    if (patch.color !== undefined) g.color = patch.color
    if (patch.collapsed !== undefined) g.collapsed = patch.collapsed
  }

  function toggleComicTabGroupCollapse(groupId: string) {
    const g = comicTabGroups.value.find((x) => x.id === groupId)
    if (g) g.collapsed = !g.collapsed
  }

  function ungroupComicTabGroup(groupId: string) {
    for (const t of comicTabs.value) {
      if (t.groupId === groupId) t.groupId = null
    }
    comicTabGroups.value = comicTabGroups.value.filter((g) => g.id !== groupId)
  }

  function closeComicTabGroup(groupId: string) {
    const remaining = comicTabs.value.filter((t) => t.groupId !== groupId)
    const nextActive =
      activeComicTabId.value && remaining.some((t) => t.id === activeComicTabId.value)
        ? activeComicTabId.value
        : remaining[0]?.id ?? null
    comicTabs.value = remaining
    comicTabGroups.value = pruneEmptyTabGroups(remaining, comicTabGroups.value)
    activeComicTabId.value = nextActive
    if (remaining.length === 0) comicReaderMinimized.value = false
  }

  async function mergeComicCollection(itemIds: string[], title?: string) {
    if (itemIds.length < 2) {
      showToast('请至少选择 2 本漫画再合并为合集', 'info')
      return null
    }
    try {
      const col = await invoke<Item>('merge_comic_collection', {
        itemIds,
        title: title?.trim() || null,
      })
      batchSelectedIds.value = []
      batchMode.value = false
      showToast(`已合并 ${col.volume_count ?? itemIds.length} 卷为「${col.title}」`, 'success')
      await refreshAll()
      return col
    } catch (e) {
      showToast(String(e), 'error')
      return null
    }
  }

  async function splitComicCollection(collectionId: string) {
    try {
      const restored = await invoke<number>('split_comic_collection', { collectionId })
      if (selectedItemId.value === collectionId) {
        selectedItemId.value = null
      }
      showToast(`已拆分为 ${restored} 张独立卡片（未删除任何文件）`, 'success')
      await refreshAll()
      return restored
    } catch (e) {
      showToast(String(e), 'error')
      return 0
    }
  }

  async function getComicVolumes(itemId: string): Promise<Item[]> {
    try {
      return await invoke<Item[]>('get_comic_volumes', { itemId })
    } catch {
      return []
    }
  }

  async function listComicFolderVolumes(itemId: string): Promise<string[]> {
    try {
      return await invoke<string[]>('list_comic_folder_volumes', { itemId })
    } catch {
      return []
    }
  }

  async function reorderCollectionVolumes(collectionId: string, childIds: string[]) {
    try {
      const updated = await invoke<Item>('reorder_collection_volumes', { collectionId, childIds })
      const idx = items.value.findIndex((i) => i.id === collectionId)
      if (idx >= 0) items.value[idx] = updated
      coverVersion.value += 1
      showToast('已更新分卷顺序', 'success')
      return updated
    } catch (e) {
      showToast(String(e), 'error')
      return null
    }
  }

  async function reorderComicFolderVolumes(itemId: string, volumeNames: string[]) {
    try {
      const updated = await invoke<Item>('reorder_comic_folder_volumes', { itemId, volumeNames })
      const idx = items.value.findIndex((i) => i.id === itemId)
      if (idx >= 0) items.value[idx] = updated
      coverVersion.value += 1
      showToast('已更新分卷顺序', 'success')
      return updated
    } catch (e) {
      showToast(String(e), 'error')
      return null
    }
  }

  async function appendComicVolumesToCollection(collectionId: string, itemIds: string[]) {
    if (itemIds.length === 0) return null
    try {
      const updated = await invoke<Item>('append_comic_volumes_to_collection', {
        collectionId,
        itemIds,
      })
      showToast(`已追加 ${itemIds.length} 卷到「${updated.title}」`, 'success')
      await refreshAll()
      return updated
    } catch (e) {
      showToast(String(e), 'error')
      return null
    }
  }

  async function removeVolumeFromCollection(collectionId: string, childId: string) {
    try {
      const updated = await invoke<Item | null>('remove_volume_from_collection', {
        collectionId,
        childId,
      })
      if (updated) {
        coverVersion.value += 1
        showToast('已移出该分卷', 'success')
      } else {
        if (selectedItemId.value === collectionId) {
          selectedItemId.value = null
        }
        showToast('剩余不足 2 卷，已自动解散为独立卡片', 'success')
      }
      await refreshAll()
      return updated
    } catch (e) {
      showToast(String(e), 'error')
      return null
    }
  }

  async function previewComicVolumeGroups(): Promise<ComicVolumeGroupProposal[]> {
    return await invoke<ComicVolumeGroupProposal[]>('preview_comic_volume_groups')
  }

  async function applyComicVolumeGroups(entries: ComicVolumeGroupApplyEntry[]): Promise<number> {
    const count = await invoke<number>('apply_comic_volume_groups', { entries })
    showToast(`已合并 ${count} 组漫画分卷（未改动任何硬盘文件）`, 'success')
    await refreshAll()
    return count
  }

  async function openAudio(item: Item) {
    try {
      const manifest = await invoke<AudioManifest>('get_audio_tracks', { itemId: item.id })
      if (manifest.tracks.length === 0) {
        showToast('该目录中未找到可播放的音频文件', 'error')
        return
      }
      activeAudio.value = {
        manifest,
        initialProgress: parseAudioProgress(item.progress_json),
      }
      asmrMinimized.value = false
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function openVideoEpisodes(item: Item) {
    try {
      const manifest = await invoke<VideoManifest>('get_video_episodes', { itemId: item.id })
      if (manifest.episodes.length === 0) {
        showToast('该目录中未找到可播放的视频文件', 'error')
        return
      }
      activeVideo.value = {
        manifest,
        initialProgress: parseVideoProgress(item.progress_json),
      }
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function playVideoEpisode(itemId: string, ep: VideoEpisode, total: number) {
    try {
      await invoke('play_video_episode', {
        itemId,
        episodeIndex: ep.index,
        totalEpisodes: total,
        label: ep.label,
        absPath: ep.abs_path,
      })
      const target = items.value.find((i) => i.id === itemId)
      if (target) {
        target.progress_json = JSON.stringify({ episode: ep.index, total, label: ep.label })
        target.play_count += 1
      }
      if (activeVideo.value && activeVideo.value.manifest.item_id === itemId) {
        activeVideo.value.initialProgress = { episode: ep.index, total, label: ep.label }
      }
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function openNovel(item: Item) {
    try {
      const manifest = await invoke<NovelManifest>('open_novel', { itemId: item.id })
      activeNovel.value = {
        manifest,
        initialProgress: parseNovelProgress(item.progress_json),
      }
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function openItem(item: Item) {
    if (item.media_type === 'comic') {
      await openComic(item)
    } else if (item.media_type === 'audio') {
      await openAudio(item)
    } else if (item.media_type === 'novel') {
      await openNovel(item)
    } else if (item.media_type === 'video' && (item.category === 'series' || item.file_count > 1)) {
      await openVideoEpisodes(item)
    } else {
      await launchItem(item.id)
    }
  }

  async function createTag(rawTag: string) {
    const clean = rawTag.trim()
    if (!clean) return
    const mediaType: MediaType =
      activeNav.value === 'settings' || activeNav.value === 'stats' ? 'game' : activeNav.value
    try {
      const created = await invoke<Tag>('create_tag', { mediaType, rawTag: clean })
      showToast(`已新建「${created.name}」`, 'success')
      await refreshAll()
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function renameTag(tagId: number, newRawName: string, oldRawLabel?: string) {
    const clean = newRawName.trim()
    if (!clean) return false
    try {
      const updated = await invoke<Tag>('rename_tag', { tagId, newName: clean })
      if (oldRawLabel) {
        const fIdx = selectedTagFilters.value.indexOf(oldRawLabel)
        if (fIdx >= 0) {
          selectedTagFilters.value.splice(fIdx, 1, formatTag(updated))
        }
      }
      showToast(`已重命名为「${updated.name}」`, 'success')
      await refreshAll()
      return true
    } catch (e) {
      showToast(String(e), 'error')
      return false
    }
  }

  async function mergeTags(sourceTagId: number, targetTagId: number, sourceRawLabel?: string) {
    try {
      const target = await invoke<Tag>('merge_tags', { sourceTagId, targetTagId })
      if (sourceRawLabel) {
        const fIdx = selectedTagFilters.value.indexOf(sourceRawLabel)
        if (fIdx >= 0) {
          const targetLabel = formatTag(target)
          selectedTagFilters.value.splice(fIdx, 1)
          if (!selectedTagFilters.value.includes(targetLabel)) {
            selectedTagFilters.value.push(targetLabel)
          }
        }
      }
      showToast(`已合并到「${target.name}」`, 'success')
      await refreshAll()
      return true
    } catch (e) {
      showToast(String(e), 'error')
      return false
    }
  }

  async function deleteTag(tagId: number, tagLabel: string) {
    try {
      await invoke('delete_tag', { tagId })
      const fIdx = selectedTagFilters.value.indexOf(tagLabel)
      if (fIdx >= 0) selectedTagFilters.value.splice(fIdx, 1)
      showToast('已从当前分类删除标签（不影响其他分类）', 'success')
      await refreshAll()
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function reorderTags(namespace: TagNamespace, orderedTagIds: number[]) {
    const mediaType: MediaType =
      activeNav.value === 'settings' || activeNav.value === 'stats' ? 'game' : activeNav.value
    // 乐观更新本地顺序，拖拽松手零延迟
    const orderMap = new Map<number, number>()
    orderedTagIds.forEach((id, idx) => orderMap.set(id, idx + 1))
    tags.value = tags.value.map((t) => {
      if (normalizeNamespace(t.namespace) === namespace && orderMap.has(t.id)) {
        return { ...t, sort_order: orderMap.get(t.id)! }
      }
      return t
    })
    try {
      await invoke('reorder_tags', { mediaType, namespace, tagIds: orderedTagIds })
      // 同步刷新条目的 Tag 展示顺序
      await refreshAll()
    } catch (e) {
      showToast(`保存排序失败: ${String(e)}`, 'error')
      await refreshAll()
    }
  }

  async function reorderItems(mediaType: MediaType, orderedIds: string[]) {
    if (orderedIds.length === 0) return
    const orderMap = new Map<string, number>()
    orderedIds.forEach((id, idx) => orderMap.set(id, idx))
    items.value = [...items.value].sort((a, b) => {
      const ia = orderMap.get(a.id) ?? Number.MAX_SAFE_INTEGER
      const ib = orderMap.get(b.id) ?? Number.MAX_SAFE_INTEGER
      return ia - ib
    })
    if (sortBy.value !== 'manual') {
      sortBy.value = 'manual'
    }
    try {
      await invoke('reorder_items', { mediaType, itemIds: orderedIds })
    } catch (e) {
      showToast(`保存排序失败: ${String(e)}`, 'error')
      await refreshAll()
    }
  }

  async function batchUpdateTags(rawTag: string, mode: 'add' | 'remove') {
    const clean = rawTag.trim()
    if (!clean || batchSelectedIds.value.length === 0) return false
    try {
      const count = await invoke<number>('batch_update_item_tags', {
        itemIds: [...batchSelectedIds.value],
        rawTag: clean,
        mode,
      })
      showToast(
        mode === 'add'
          ? `已为 ${count} 项添加标签`
          : `已从 ${count} 项移除标签`,
        'success',
      )
      await refreshAll()
      return true
    } catch (e) {
      showToast(String(e), 'error')
      return false
    }
  }

  async function toggleItemTag(itemId: string, rawTag: string) {
    const clean = rawTag.trim()
    if (!clean) return
    try {
      const updated = await invoke<Item>('toggle_item_tag', { itemId, rawTag: clean })
      const idx = items.value.findIndex((i) => i.id === itemId)
      if (idx >= 0) items.value[idx] = updated
      // 同步刷新左侧 Tag 计数，但不闪烁列表
      const mediaType =
        activeNav.value === 'settings' || activeNav.value === 'stats' ? null : activeNav.value
      tags.value = await invoke<Tag[]>('list_tags', { mediaType })
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function setItemRating(itemId: string, rating: number | null) {
    const target = items.value.find((i) => i.id === itemId)
    if (target) target.rating = rating
    try {
      const updated = await invoke<Item>('set_item_rating', { itemId, rating })
      const idx = items.value.findIndex((i) => i.id === itemId)
      if (idx >= 0) items.value[idx] = updated
    } catch (e) {
      showToast(`评分保存失败: ${String(e)}`, 'error')
      await refreshAll()
    }
  }

  async function setItemCleared(itemId: string, cleared: boolean) {
    const target = items.value.find((i) => i.id === itemId)
    if (target) target.is_cleared = cleared
    try {
      const updated = await invoke<Item>('set_item_cleared', { itemId, cleared })
      const idx = items.value.findIndex((i) => i.id === itemId)
      if (idx >= 0) items.value[idx] = updated
    } catch (e) {
      showToast(`通关状态保存失败: ${String(e)}`, 'error')
      await refreshAll()
    }
  }

  async function saveItemProgress(
    itemId: string,
    progress: ComicProgress | AudioProgress | NovelProgress,
  ) {
    const progressJson = JSON.stringify(progress)
    const target = items.value.find((i) => i.id === itemId)
    if (target) target.progress_json = progressJson
    const tab = comicTabs.value.find((t) => t.id === itemId)
    if (tab && 'page' in progress) {
      tab.progress = progress
    }
    try {
      await invoke('save_item_progress', { itemId, progressJson })
    } catch (e) {
      showToast(`保存进度失败: ${String(e)}`, 'error')
    }
  }

  async function regenerateCover(itemId: string) {
    try {
      const updated = await invoke<Item>('regenerate_cover', { itemId })
      const idx = items.value.findIndex((i) => i.id === itemId)
      if (idx >= 0) items.value[idx] = updated
      coverVersion.value += 1
      showToast('封面已提取并更新', 'success')
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function setItemCoverFromFile(itemId: string, imagePath: string) {
    try {
      const updated = await invoke<Item>('set_item_cover_from_file', { itemId, imagePath })
      const idx = items.value.findIndex((i) => i.id === itemId)
      if (idx >= 0) items.value[idx] = updated
      coverVersion.value += 1
      showToast('封面已更新', 'success')
      return true
    } catch (e) {
      showToast(String(e), 'error')
      return false
    }
  }

  async function setItemCoverFromBytes(itemId: string, bytes: Uint8Array) {
    try {
      const updated = await invoke<Item>('set_item_cover_from_bytes', {
        itemId,
        bytes: Array.from(bytes),
      })
      const idx = items.value.findIndex((i) => i.id === itemId)
      if (idx >= 0) items.value[idx] = updated
      coverVersion.value += 1
      showToast('封面已更新', 'success')
      return true
    } catch (e) {
      showToast(String(e), 'error')
      return false
    }
  }

  async function openCoverCrop(item: Item) {
    try {
      const sourceInfo = await invoke<CoverSourceInfo>('get_cover_source_info', { itemId: item.id })
      if (!sourceInfo.source_abs) {
        showToast('未找到可供裁剪的封面原图', 'error')
        return
      }
      activeCoverCrop.value = { itemTitle: item.title, sourceInfo }
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function applyCoverCrop(itemId: string, crop: CropRect | null) {
    try {
      const updated = await invoke<Item>('apply_cover_crop', { itemId, crop })
      const idx = items.value.findIndex((i) => i.id === itemId)
      if (idx >= 0) items.value[idx] = updated
      coverVersion.value += 1
      activeCoverCrop.value = null
      showToast(crop ? '封面裁剪已保存' : '已恢复未裁剪原图', 'success')
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function autoCropCover(itemId: string) {
    try {
      const updated = await invoke<Item>('auto_crop_cover', { itemId })
      const idx = items.value.findIndex((i) => i.id === itemId)
      if (idx >= 0) items.value[idx] = updated
      coverVersion.value += 1
      activeCoverCrop.value = null
      showToast('已重新自动优化封面', 'success')
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function previewTitleCleanup(mediaType?: 'game' | 'comic'): Promise<CleanupProposal[]> {
    const mt = mediaType ?? (activeNav.value === 'comic' ? 'comic' : 'game')
    return await invoke<CleanupProposal[]>('preview_title_cleanup', { mediaType: mt })
  }

  async function applyTitleCleanup(entries: CleanupApplyEntry[]): Promise<number> {
    const count = await invoke<number>('apply_title_cleanup', { entries })
    showToast(`已整理 ${count} 项标题与标签（未改动任何硬盘文件）`, 'success')
    await refreshAll()
    return count
  }

  async function openExternalFile(absPath: string) {
    try {
      await invoke('open_external_file', { absPath })
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function openFolder(itemId: string) {
    try {
      await invoke('open_item_folder', { itemId })
    } catch (e) {
      showToast(String(e), 'error')
    }
  }

  async function deleteComicItem(itemId: string) {
    try {
      const res = await invoke<DeleteComicResult>('delete_comic_item', { itemId })
      const deletedSet = new Set(res.deleted_ids)
      for (const id of deletedSet) {
        if (comicTabs.value.some((t) => t.id === id)) {
          closeComicTab(id)
        }
      }
      if (selectedItemId.value && deletedSet.has(selectedItemId.value)) {
        selectedItemId.value = null
      }
      batchSelectedIds.value = batchSelectedIds.value.filter((id) => !deletedSet.has(id))
      coverVersion.value += 1
      const parts: string[] = []
      if (res.recycled_files > 0) parts.push(`${res.recycled_files} 个文件/目录`)
      if (res.recycled_sidecars > 0) parts.push(`${res.recycled_sidecars} 个 .json`)
      const suffix = parts.length > 0 ? `（${parts.join('、')}）` : '（仅清理卡片记录）'
      showToast(`已移入回收站${suffix}`, 'success')
      await refreshAll()
      return true
    } catch (e) {
      showToast(String(e), 'error')
      return false
    }
  }

  async function deleteComicVolume(collectionId: string, childId: string) {
    try {
      const res = await invoke<DeleteComicResult>('delete_comic_volume', { collectionId, childId })
      const deletedSet = new Set(res.deleted_ids)
      for (const id of deletedSet) {
        if (comicTabs.value.some((t) => t.id === id)) {
          closeComicTab(id)
        }
      }
      if (comicTabs.value.some((t) => t.id === collectionId)) {
        closeComicTab(collectionId)
      }
      batchSelectedIds.value = batchSelectedIds.value.filter((id) => !deletedSet.has(id))
      coverVersion.value += 1
      if (res.collection_dissolved) {
        if (selectedItemId.value === collectionId) {
          selectedItemId.value = null
        }
        showToast('分卷已移入回收站，剩余 1 卷已恢复为独立卡片', 'success')
      } else {
        showToast('分卷已移入回收站并同步清理对应 .json', 'success')
      }
      await refreshAll()
      return true
    } catch (e) {
      showToast(String(e), 'error')
      return false
    }
  }

  function toggleTagFilter(tagStr: string) {
    const idx = selectedTagFilters.value.indexOf(tagStr)
    if (idx >= 0) {
      selectedTagFilters.value.splice(idx, 1)
    } else {
      const { namespace } = displayTagFilter(tagStr)
      if (namespace === 'circle' || namespace === 'series') {
        selectedTagFilters.value = selectedTagFilters.value.filter(
          (raw) => displayTagFilter(raw).namespace !== namespace,
        )
      }
      selectedTagFilters.value.push(tagStr)
    }
    refreshAll()
  }

  function jumpToTagFilter(tagStr: string) {
    selectedItemId.value = null
    searchQuery.value = ''
    ratingFilter.value = 'all'
    clearedFilter.value = 'all'
    reviewFilter.value = 'all'
    untaggedOnly.value = false
    selectedTagFilters.value = [tagStr]
    refreshAll()
  }

  return {
    envInfo,
    config,
    libraries,
    items,
    tags,
    runningGameIds,
    isGameRunning,
    groupedTags,
    navCounts,
    activeNav,
    activeVideoCategory,
    activeLibraryId,
    searchQuery,
    selectedTagFilters,
    ratingFilter,
    clearedFilter,
    reviewFilter,
    untaggedOnly,
    hasActiveQuickFilters,
    sortBy,
    viewMode,
    landscapeColumns,
    setLandscapeColumns,
    batchMode,
    batchSelectedIds,
    showVolumeGroupModal,
    selectedItemId,
    selectedItem,
    comicTabs,
    comicTabGroups,
    activeComicTabId,
    comicReaderMinimized,
    activeAudio,
    asmrMinimized,
    activeVideo,
    activeNovel,
    activeCoverCrop,
    coverVersion,
    scanning,
    scanProgressText,
    loading,
    toast,
    clearFilters,
    switchNav,
    toggleBatchMode,
    toggleBatchSelect,
    selectAllVisible,
    clearBatchSelection,
    init,
    refreshAll,
    scanAll,
    addLibrary,
    removeLibrary,
    saveConfig,
    updateItem,
    launchItem,
    listGameExecutables,
    openComic,
    switchComicTab,
    minimizeComicReader,
    restoreComicReader,
    closeComicTab,
    closeOtherComicTabs,
    closeAllComicTabs,
    reorderComicTabs,
    createComicTabGroup,
    assignTabToGroup,
    updateComicTabGroup,
    toggleComicTabGroupCollapse,
    ungroupComicTabGroup,
    closeComicTabGroup,
    mergeComicCollection,
    splitComicCollection,
    getComicVolumes,
    listComicFolderVolumes,
    reorderCollectionVolumes,
    reorderComicFolderVolumes,
    appendComicVolumesToCollection,
    removeVolumeFromCollection,
    previewComicVolumeGroups,
    applyComicVolumeGroups,
    openAudio,
    openNovel,
    openVideoEpisodes,
    playVideoEpisode,
    openItem,
    createTag,
    renameTag,
    mergeTags,
    deleteTag,
    reorderTags,
    reorderItems,
    batchUpdateTags,
    toggleItemTag,
    setItemRating,
    setItemCleared,
    saveItemProgress,
    regenerateCover,
    setItemCoverFromFile,
    setItemCoverFromBytes,
    openCoverCrop,
    applyCoverCrop,
    autoCropCover,
    previewTitleCleanup,
    applyTitleCleanup,
    openExternalFile,
    openFolder,
    deleteComicItem,
    deleteComicVolume,
    toggleTagFilter,
    jumpToTagFilter,
    showToast,
  }
})
