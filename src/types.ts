export type MediaType = 'game' | 'comic' | 'video' | 'audio' | 'novel'
export type TagNamespace = 'circle' | 'series' | 'tag'

export interface Library {
  id: number
  name: string
  media_type: MediaType
  drive_letter: string | null
  volume_serial: string | null
  rel_root: string
  scan_mode: string
  enabled: boolean
  last_scan: number | null
  item_count: number
}

export interface Tag {
  id: number
  media_type?: MediaType
  namespace: string
  name: string
  count: number
  sort_order: number
}

export interface Item {
  id: string
  library_id: number
  library_drive_letter: string | null
  library_volume_serial: string | null
  library_rel_root: string
  media_type: MediaType
  category: 'movie' | 'series' | null
  title: string
  sort_title: string | null
  rel_path: string
  is_archive: boolean
  archive_group: string | null
  external_code: string | null
  file_size: number
  file_count: number
  mtime: number
  cover_rel: string | null
  cover_abs: string | null
  cover_crop_json: string | null
  launch_target: string | null
  launch_args: string | null
  release_date: string | null
  rating: number | null
  summary: string | null
  meta_source: string | null
  meta_source_id: string | null
  play_count: number
  play_time_sec: number
  last_opened_at: number | null
  progress_json: string | null
  created_at: number
  updated_at: number
  missing: boolean
  is_collection?: boolean
  parent_id?: string | null
  volume_count?: number
  is_cleared?: boolean
  tags: Tag[]
}

export interface ItemQuery {
  media_type?: string
  category?: string
  library_id?: number
  search?: string
  tag_filters?: string[]
  rating_filter?: string
  cleared_filter?: string
  untagged_only?: boolean
  review_filter?: string
  sort_by?: string
  include_missing?: boolean
  limit?: number
  offset?: number
}

export interface ItemUpdate {
  title?: string
  category?: string
  external_code?: string
  release_date?: string
  rating?: number | null
  summary?: string
  launch_target?: string
  launch_args?: string
  play_time_sec?: number
  tags?: string[]
}

export interface CleanupProposal {
  item_id: string
  current_title: string
  rel_path: string
  proposed_title: string
  proposed_review: string | null
  existing_summary: string | null
  proposed_circle_tag: string | null
  reason: string
}

export interface CleanupApplyEntry {
  item_id: string
  new_title: string
  new_summary: string | null
  add_circle_tag: string | null
}

export interface ScanResult {
  library_id: number
  library_name: string
  added: number
  updated: number
  recovered: number
  unchanged: number
  marked_missing: number
  cleaned_titles?: number
  added_tags?: number
  volume_groups_found?: number
  reordered_collections?: number
  errors: string[]
}

export interface ComicVolumeGroupMember {
  item_id: string
  title: string
  rel_path: string
  already_in_collection?: boolean
}

export interface ComicVolumeGroupProposal {
  group_key: string
  existing_collection_id: string | null
  existing_collection_title: string | null
  suggested_title: string
  author_tag: string | null
  members: ComicVolumeGroupMember[]
}

export interface ComicVolumeGroupApplyEntry {
  existing_collection_id: string | null
  title: string
  item_ids: string[]
  author_tag: string | null
}

export interface DeleteComicResult {
  deleted_ids: string[]
  recycled_files: number
  recycled_sidecars: number
  updated_collection: Item | null
  collection_dissolved: boolean
}

export type ComicTabGroupColor = 'sky' | 'amber' | 'emerald' | 'violet' | 'rose'

export interface ComicTabGroup {
  id: string
  name: string
  color: ComicTabGroupColor
  collapsed: boolean
}

export interface ComicTab {
  id: string
  manifest: ComicManifest
  progress: ComicProgress | null
  groupId: string | null
  jumpSeq?: number
}

export interface AppConfig {
  video_player_path: string
  locale_emulator_path: string
  seven_zip_path: string
  ffmpeg_path: string
  tmdb_api_key: string
  write_sidecar: boolean
  close_to_tray: boolean
}

export interface EnvironmentInfo {
  is_portable: boolean
  exe_dir: string
  drive_root: string
  data_dir: string
  db_path: string
  seven_zip_found: string | null
  ffmpeg_found: string | null
  video_player_found: string | null
}

export interface ComicPageInfo {
  index: number
  name: string
}

export interface ComicVolumeInfo {
  index: number
  name: string
  start_page: number
  page_count: number
}

export interface ComicManifest {
  item_id: string
  title: string
  is_archive: boolean
  pages: ComicPageInfo[]
  volumes?: ComicVolumeInfo[]
}

export interface SubtitleCue {
  start_ms: number
  end_ms: number
  text: string
}

export interface AudioTrack {
  index: number
  name: string
  rel_path: string
  abs_path: string
  ext?: string
  is_video?: boolean
  subtitle_path: string | null
  subtitles: SubtitleCue[]
}

export interface AudioManifest {
  item_id: string
  title: string
  cover_abs: string | null
  tracks: AudioTrack[]
  images?: string[]
}

export type ComicReadMode = 'single' | 'double' | 'webtoon'

export interface ComicProgress {
  page: number
  total: number
  mode?: ComicReadMode
  rtl?: boolean
  volume_index?: number
  volume_page?: number
  volume_name?: string
}

export interface AudioProgress {
  track: number
  total: number
  time: number
}

export interface VideoEpisode {
  index: number
  label: string
  file_name: string
  rel_path: string
  abs_path: string
  file_size: number
}

export interface VideoManifest {
  item_id: string
  title: string
  category: 'movie' | 'series' | null
  cover_abs: string | null
  episodes: VideoEpisode[]
}

export interface VideoProgress {
  episode: number
  total: number
  label?: string
}

export interface CropRect {
  x: number
  y: number
  w: number
  h: number
}

export interface CoverSourceInfo {
  item_id: string
  source_abs: string | null
  crop_json: string | null
  media_type: MediaType
  has_raw_source: boolean
}

export interface NovelChapterInfo {
  index: number
  title: string
  char_count: number
}

export interface NovelManifest {
  item_id: string
  title: string
  author: string | null
  format: 'txt' | 'epub' | 'md' | 'pdf' | 'folder' | string
  abs_path: string
  cover_abs: string | null
  total_chars: number
  chapters: NovelChapterInfo[]
}

export interface NovelChapterContent {
  index: number
  title: string
  html: string
  char_count: number
}

export interface NovelSearchHit {
  chapter_index: number
  chapter_title: string
  snippet: string
  char_offset: number
}

export interface NovelBookmark {
  id: string
  chapter: number
  chapter_title: string
  scroll_ratio: number
  excerpt: string
  created_at: number
}

export interface NovelProgress {
  chapter: number
  total_chapters: number
  chapter_title?: string
  scroll_ratio: number
  bookmarks?: NovelBookmark[]
}

export interface BackupInfo {
  backups_dir: string
  count: number
  daily_count: number
  snapshot_count: number
  total_size: number
  latest_name: string | null
  latest_mtime: number | null
}

export interface MissingItemSummary {
  id: string
  media_type: MediaType
  title: string
  rel_path: string
  is_collection: boolean
  parent_id: string | null
  file_size: number
  updated_at: number
}

export interface MediaTypeStats {
  media_type: MediaType
  cards: number
  child_volumes: number
  total_size: number
  play_time_sec: number
  rated_count: number
  tagged_count: number
  cleared_count: number
  missing_count: number
}

export interface NamedCount {
  media_type: MediaType
  name: string
  count: number
}

export interface RatingBucket {
  stars: number
  count: number
}

export interface CircleQualityStat {
  media_type: MediaType
  name: string
  item_count: number
  rated_count: number
  avg_rating: number | null
  play_time_sec: number
  cleared_count: number
  cover_abs: string | null
}

export interface ShowcaseItem {
  id: string
  media_type: MediaType
  title: string
  rating: number | null
  play_time_sec: number
  is_cleared: boolean
  cover_abs: string | null
}

export interface MediaDetailStats {
  media_type: MediaType
  cards: number
  child_volumes: number
  collection_count: number
  total_size: number
  play_time_sec: number
  cleared_count: number
  rated_count: number
  avg_rating: number | null
  tagged_count: number
  circle_count: number
  missing_count: number
  rating_buckets: RatingBucket[]
  top_circles: NamedCount[]
  quality_circles: CircleQualityStat[]
  top_items: ShowcaseItem[]
  top_tags: NamedCount[]
}

export interface LibraryStats {
  total_cards: number
  total_size: number
  total_play_time_sec: number
  total_cleared: number
  total_rated: number
  total_tagged: number
  total_missing: number
  by_media: MediaTypeStats[]
  game_stats: MediaDetailStats
  comic_stats: MediaDetailStats
  rating_buckets: RatingBucket[]
  top_circles: NamedCount[]
  top_tags: NamedCount[]
}
