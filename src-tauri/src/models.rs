use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MediaType {
    Game,
    Comic,
    Video,
    Audio,
    Novel,
}

impl MediaType {
    pub fn as_str(&self) -> &'static str {
        match self {
            MediaType::Game => "game",
            MediaType::Comic => "comic",
            MediaType::Video => "video",
            MediaType::Audio => "audio",
            MediaType::Novel => "novel",
        }
    }

    pub fn from_str_lossy(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "game" => Some(MediaType::Game),
            "comic" => Some(MediaType::Comic),
            "video" => Some(MediaType::Video),
            "audio" => Some(MediaType::Audio),
            "novel" => Some(MediaType::Novel),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Library {
    pub id: i64,
    pub name: String,
    pub media_type: String,
    pub drive_letter: Option<String>,
    pub volume_serial: Option<String>,
    pub rel_root: String,
    pub scan_mode: String,
    pub enabled: bool,
    pub last_scan: Option<i64>,
    pub item_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tag {
    pub id: i64,
    #[serde(default)]
    pub media_type: String,
    pub namespace: String,
    pub name: String,
    pub count: i64,
    #[serde(default)]
    pub sort_order: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub library_id: i64,
    pub library_drive_letter: Option<String>,
    pub library_volume_serial: Option<String>,
    pub library_rel_root: String,
    pub media_type: String,
    pub category: Option<String>,
    pub title: String,
    pub sort_title: Option<String>,
    pub rel_path: String,
    pub is_archive: bool,
    pub archive_group: Option<String>,
    pub external_code: Option<String>,
    pub file_size: i64,
    pub file_count: i64,
    pub mtime: i64,
    pub cover_rel: Option<String>,
    pub cover_abs: Option<String>,
    pub cover_crop_json: Option<String>,
    pub launch_target: Option<String>,
    pub launch_args: Option<String>,
    pub release_date: Option<String>,
    pub rating: Option<f64>,
    pub summary: Option<String>,
    pub meta_source: Option<String>,
    pub meta_source_id: Option<String>,
    pub play_count: i64,
    pub play_time_sec: i64,
    pub last_opened_at: Option<i64>,
    pub progress_json: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub missing: bool,
    #[serde(default)]
    pub is_collection: bool,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub volume_count: i64,
    #[serde(default)]
    pub is_cleared: bool,
    pub tags: Vec<Tag>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ItemQuery {
    pub media_type: Option<String>,
    pub category: Option<String>,
    pub library_id: Option<i64>,
    pub search: Option<String>,
    pub tag_filters: Vec<String>,
    pub rating_filter: Option<String>,
    #[serde(default)]
    pub cleared_filter: Option<String>,
    pub untagged_only: Option<bool>,
    pub review_filter: Option<String>,
    pub sort_by: Option<String>,
    pub include_missing: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupProposal {
    pub item_id: String,
    pub current_title: String,
    pub rel_path: String,
    pub proposed_title: String,
    pub proposed_review: Option<String>,
    pub existing_summary: Option<String>,
    pub proposed_circle_tag: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupApplyEntry {
    pub item_id: String,
    pub new_title: String,
    pub new_summary: Option<String>,
    pub add_circle_tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemUpdate {
    pub title: Option<String>,
    pub category: Option<String>,
    pub external_code: Option<String>,
    pub release_date: Option<String>,
    pub rating: Option<f64>,
    pub summary: Option<String>,
    pub launch_target: Option<String>,
    pub launch_args: Option<String>,
    pub play_time_sec: Option<i64>,
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanResult {
    pub library_id: i64,
    pub library_name: String,
    pub added: i64,
    pub updated: i64,
    pub recovered: i64,
    pub unchanged: i64,
    pub marked_missing: i64,
    #[serde(default)]
    pub cleaned_titles: i64,
    #[serde(default)]
    pub added_tags: i64,
    #[serde(default)]
    pub volume_groups_found: i64,
    #[serde(default)]
    pub reordered_collections: i64,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComicVolumeGroupMember {
    pub item_id: String,
    pub title: String,
    pub rel_path: String,
    #[serde(default)]
    pub already_in_collection: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComicVolumeGroupProposal {
    pub group_key: String,
    pub existing_collection_id: Option<String>,
    pub existing_collection_title: Option<String>,
    pub suggested_title: String,
    pub author_tag: Option<String>,
    pub members: Vec<ComicVolumeGroupMember>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComicVolumeGroupApplyEntry {
    pub existing_collection_id: Option<String>,
    pub title: String,
    pub item_ids: Vec<String>,
    pub author_tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteComicResult {
    pub deleted_ids: Vec<String>,
    pub recycled_files: usize,
    pub recycled_sidecars: usize,
    pub updated_collection: Option<Item>,
    pub collection_dissolved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SidecarMeta {
    pub id: String,
    pub media_type: String,
    #[serde(default)]
    pub category: Option<String>,
    pub title: String,
    pub external_code: Option<String>,
    pub release_date: Option<String>,
    pub rating: Option<f64>,
    pub summary: Option<String>,
    pub launch_target: Option<String>,
    pub launch_args: Option<String>,
    #[serde(default)]
    pub play_time_sec: i64,
    #[serde(default)]
    pub is_cleared: bool,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub video_player_path: String,
    pub locale_emulator_path: String,
    pub seven_zip_path: String,
    pub ffmpeg_path: String,
    pub tmdb_api_key: String,
    pub write_sidecar: bool,
    #[serde(default)]
    pub close_to_tray: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            video_player_path: String::new(),
            locale_emulator_path: String::new(),
            seven_zip_path: String::new(),
            ffmpeg_path: String::new(),
            tmdb_api_key: String::new(),
            write_sidecar: true,
            close_to_tray: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvironmentInfo {
    pub is_portable: bool,
    pub exe_dir: String,
    pub drive_root: String,
    pub data_dir: String,
    pub db_path: String,
    pub seven_zip_found: Option<String>,
    pub ffmpeg_found: Option<String>,
    pub video_player_found: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComicPageInfo {
    pub index: usize,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComicVolumeInfo {
    pub index: usize,
    pub name: String,
    pub start_page: usize,
    pub page_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComicManifest {
    pub item_id: String,
    pub title: String,
    pub is_archive: bool,
    pub pages: Vec<ComicPageInfo>,
    #[serde(default)]
    pub volumes: Vec<ComicVolumeInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleCue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioTrack {
    pub index: usize,
    pub name: String,
    pub rel_path: String,
    pub abs_path: String,
    #[serde(default)]
    pub ext: String,
    #[serde(default)]
    pub is_video: bool,
    pub subtitle_path: Option<String>,
    pub subtitles: Vec<SubtitleCue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioManifest {
    pub item_id: String,
    pub title: String,
    pub cover_abs: Option<String>,
    pub tracks: Vec<AudioTrack>,
    #[serde(default)]
    pub images: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoEpisode {
    pub index: usize,
    pub label: String,
    pub file_name: String,
    pub rel_path: String,
    pub abs_path: String,
    pub file_size: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoManifest {
    pub item_id: String,
    pub title: String,
    pub category: Option<String>,
    pub cover_abs: Option<String>,
    pub episodes: Vec<VideoEpisode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CropRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverCropMeta {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub mode: String, // "auto" | "manual" | "none"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverSourceInfo {
    pub item_id: String,
    pub source_abs: Option<String>,
    pub crop_json: Option<String>,
    pub media_type: String,
    pub has_raw_source: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovelChapterInfo {
    pub index: usize,
    pub title: String,
    pub char_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovelManifest {
    pub item_id: String,
    pub title: String,
    pub author: Option<String>,
    pub format: String, // "txt" | "epub" | "md" | "pdf" | "folder"
    pub abs_path: String,
    pub cover_abs: Option<String>,
    pub total_chars: usize,
    pub chapters: Vec<NovelChapterInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovelChapterContent {
    pub index: usize,
    pub title: String,
    pub html: String,
    pub char_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NovelSearchHit {
    pub chapter_index: usize,
    pub chapter_title: String,
    pub snippet: String,
    pub char_offset: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupInfo {
    pub backups_dir: String,
    pub count: usize,
    pub daily_count: usize,
    pub snapshot_count: usize,
    pub total_size: i64,
    pub latest_name: Option<String>,
    pub latest_mtime: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissingItemSummary {
    pub id: String,
    pub media_type: String,
    pub title: String,
    pub rel_path: String,
    pub is_collection: bool,
    pub parent_id: Option<String>,
    pub file_size: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaTypeStats {
    pub media_type: String,
    pub cards: i64,
    pub child_volumes: i64,
    pub total_size: i64,
    pub play_time_sec: i64,
    pub rated_count: i64,
    pub tagged_count: i64,
    pub cleared_count: i64,
    pub missing_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamedCount {
    pub media_type: String,
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RatingBucket {
    pub stars: i64,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CircleQualityStat {
    pub media_type: String,
    pub name: String,
    pub item_count: i64,
    pub rated_count: i64,
    pub avg_rating: Option<f64>,
    pub play_time_sec: i64,
    pub cleared_count: i64,
    pub cover_abs: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShowcaseItem {
    pub id: String,
    pub media_type: String,
    pub title: String,
    pub rating: Option<f64>,
    pub play_time_sec: i64,
    pub is_cleared: bool,
    pub cover_abs: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaDetailStats {
    pub media_type: String,
    pub cards: i64,
    pub child_volumes: i64,
    pub collection_count: i64,
    pub total_size: i64,
    pub play_time_sec: i64,
    pub cleared_count: i64,
    pub rated_count: i64,
    pub avg_rating: Option<f64>,
    pub tagged_count: i64,
    pub circle_count: i64,
    pub missing_count: i64,
    pub rating_buckets: Vec<RatingBucket>,
    pub top_circles: Vec<NamedCount>,
    pub quality_circles: Vec<CircleQualityStat>,
    pub top_items: Vec<ShowcaseItem>,
    pub top_tags: Vec<NamedCount>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryStats {
    pub total_cards: i64,
    pub total_size: i64,
    pub total_play_time_sec: i64,
    pub total_cleared: i64,
    pub total_rated: i64,
    pub total_tagged: i64,
    pub total_missing: i64,
    pub by_media: Vec<MediaTypeStats>,
    pub game_stats: MediaDetailStats,
    pub comic_stats: MediaDetailStats,
    pub rating_buckets: Vec<RatingBucket>,
    pub top_circles: Vec<NamedCount>,
    pub top_tags: Vec<NamedCount>,
}
