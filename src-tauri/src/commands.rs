use crate::cover_crop;
use crate::db;
use crate::media::{self, ComicCache};
use crate::models::{
    AppConfig, AudioManifest, CleanupApplyEntry, CleanupProposal, ComicManifest, CoverCropMeta,
    CoverSourceInfo, CropRect, EnvironmentInfo, Item, ItemQuery, ItemUpdate, Library,
    NovelChapterContent, NovelManifest, NovelSearchHit, ScanResult, SidecarMeta, Tag,
    VideoManifest,
};
use crate::novel::{self, NovelCache};
use crate::portable::AppPaths;
use crate::scanner;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Instant;
use tauri::{Emitter, Manager, State};

pub struct AppState {
    pub paths: AppPaths,
    pub conn: Mutex<Connection>,
    pub comic_cache: Mutex<ComicCache>,
    pub novel_cache: Mutex<NovelCache>,
}

fn load_config_inner(paths: &AppPaths) -> AppConfig {
    fs::read_to_string(&paths.config_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_config_inner(paths: &AppPaths, cfg: &AppConfig) -> Result<(), String> {
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(&paths.config_path, json).map_err(|e| format!("保存配置失败: {e}"))
}

fn detect_tool(configured: &str, bundled: PathBuf, common: &[&str]) -> Option<String> {
    if !configured.trim().is_empty() && Path::new(configured).exists() {
        return Some(configured.to_string());
    }
    if bundled.exists() {
        return Some(bundled.to_string_lossy().into_owned());
    }
    for c in common {
        let p = Path::new(c);
        if p.exists() {
            return Some(p.to_string_lossy().into_owned());
        }
    }
    None
}

#[tauri::command]
pub fn get_env_info(state: State<'_, AppState>) -> Result<EnvironmentInfo, String> {
    let cfg = load_config_inner(&state.paths);
    let seven_zip_found = detect_tool(
        &cfg.seven_zip_path,
        state.paths.tools_dir.join("7z.exe"),
        &[r"C:\Program Files\7-Zip\7z.exe", r"C:\Program Files (x86)\7-Zip\7z.exe"],
    );
    let ffmpeg_found = media::resolve_ffmpeg(&cfg.ffmpeg_path, &state.paths.tools_dir)
        .map(|p| p.to_string_lossy().into_owned());
    let video_player_found = detect_tool(
        &cfg.video_player_path,
        state.paths.tools_dir.join("PotPlayerMini64.exe"),
        &[
            r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe",
            r"C:\Program Files\mpv\mpv.exe",
        ],
    );
    Ok(EnvironmentInfo {
        is_portable: state.paths.is_portable,
        exe_dir: state.paths.exe_dir.to_string_lossy().into_owned(),
        drive_root: state.paths.drive_root.to_string_lossy().into_owned(),
        data_dir: state.paths.data_dir.to_string_lossy().into_owned(),
        db_path: state.paths.db_path.to_string_lossy().into_owned(),
        seven_zip_found,
        ffmpeg_found,
        video_player_found,
    })
}

#[tauri::command]
pub fn get_config(state: State<'_, AppState>) -> Result<AppConfig, String> {
    Ok(load_config_inner(&state.paths))
}

#[tauri::command]
pub fn save_config(state: State<'_, AppState>, config: AppConfig) -> Result<AppConfig, String> {
    save_config_inner(&state.paths, &config)?;
    Ok(config)
}

#[tauri::command]
pub fn list_libraries(state: State<'_, AppState>) -> Result<Vec<Library>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::list_libraries(&conn)
}

#[tauri::command]
pub fn add_library(
    state: State<'_, AppState>,
    name: String,
    media_type: String,
    abs_path: String,
    scan_mode: Option<String>,
) -> Result<Library, String> {
    let p = Path::new(&abs_path);
    if !p.exists() {
        return Err(format!("所选目录不存在: {abs_path}"));
    }
    let (drive_letter, volume_serial, rel_root) = crate::portable::split_drive_and_rel(p)?;
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::add_library(
        &conn,
        &name,
        &media_type,
        drive_letter.as_deref(),
        volume_serial.as_deref(),
        &rel_root,
        scan_mode.as_deref().unwrap_or("auto"),
    )
}

#[tauri::command]
pub fn remove_library(state: State<'_, AppState>, library_id: i64) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::remove_library(&conn, library_id)
}

#[tauri::command]
pub fn scan_library(state: State<'_, AppState>, library_id: i64) -> Result<ScanResult, String> {
    let cfg = load_config_inner(&state.paths);
    let ffmpeg = media::resolve_ffmpeg(&cfg.ffmpeg_path, &state.paths.tools_dir);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let lib = db::get_library(&conn, library_id)?;
    scanner::scan_library(
        &conn,
        &state.paths,
        &lib,
        cfg.write_sidecar,
        ffmpeg.as_deref(),
    )
}

#[tauri::command]
pub fn scan_all_libraries(state: State<'_, AppState>) -> Result<Vec<ScanResult>, String> {
    let cfg = load_config_inner(&state.paths);
    let ffmpeg = media::resolve_ffmpeg(&cfg.ffmpeg_path, &state.paths.tools_dir);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let libs = db::list_libraries(&conn)?;
    let mut results = Vec::new();
    for lib in libs.into_iter().filter(|l| l.enabled) {
        results.push(scanner::scan_library(
            &conn,
            &state.paths,
            &lib,
            cfg.write_sidecar,
            ffmpeg.as_deref(),
        )?);
    }
    Ok(results)
}

#[tauri::command]
pub fn query_items(state: State<'_, AppState>, query: ItemQuery) -> Result<Vec<Item>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::query_items(&conn, &state.paths, &query)
}

#[tauri::command]
pub fn list_tags(state: State<'_, AppState>, media_type: Option<String>) -> Result<Vec<Tag>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::list_tags(&conn, media_type.as_deref())
}

#[tauri::command]
pub fn create_tag(state: State<'_, AppState>, raw_tag: String) -> Result<Tag, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::create_tag(&conn, &raw_tag)
}

fn sync_items_sidecar(conn: &Connection, paths: &AppPaths, item_ids: &[String]) {
    for item_id in item_ids {
        if let Ok(item) = db::get_item(conn, paths, item_id) {
            sync_item_sidecar(paths, &item);
        }
    }
}

#[tauri::command]
pub fn rename_tag(
    state: State<'_, AppState>,
    tag_id: i64,
    new_name: String,
) -> Result<Tag, String> {
    let cfg = load_config_inner(&state.paths);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let (tag, affected_ids) = db::rename_tag(&conn, tag_id, &new_name)?;
    if cfg.write_sidecar {
        sync_items_sidecar(&conn, &state.paths, &affected_ids);
    }
    Ok(tag)
}

#[tauri::command]
pub fn merge_tags(
    state: State<'_, AppState>,
    source_tag_id: i64,
    target_tag_id: i64,
) -> Result<Tag, String> {
    let cfg = load_config_inner(&state.paths);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let (tag, affected_ids) = db::merge_tags(&conn, source_tag_id, target_tag_id)?;
    if cfg.write_sidecar {
        sync_items_sidecar(&conn, &state.paths, &affected_ids);
    }
    Ok(tag)
}

#[tauri::command]
pub fn delete_tag(state: State<'_, AppState>, tag_id: i64) -> Result<(), String> {
    let cfg = load_config_inner(&state.paths);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let affected_ids = db::delete_tag(&conn, tag_id)?;
    if cfg.write_sidecar {
        sync_items_sidecar(&conn, &state.paths, &affected_ids);
    }
    Ok(())
}

#[tauri::command]
pub fn reorder_tags(
    state: State<'_, AppState>,
    namespace: String,
    tag_ids: Vec<i64>,
) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::reorder_tags(&conn, &namespace, &tag_ids)
}

#[tauri::command]
pub fn reorder_items(
    state: State<'_, AppState>,
    media_type: String,
    item_ids: Vec<String>,
) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::reorder_items(&conn, &media_type, &item_ids)
}

#[tauri::command]
pub fn batch_update_item_tags(
    state: State<'_, AppState>,
    item_ids: Vec<String>,
    raw_tag: String,
    mode: String,
) -> Result<usize, String> {
    let cfg = load_config_inner(&state.paths);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let updated_ids = db::batch_update_item_tags(&conn, &item_ids, &raw_tag, &mode)?;
    if cfg.write_sidecar {
        sync_items_sidecar(&conn, &state.paths, &updated_ids);
    }
    Ok(updated_ids.len())
}

#[tauri::command]
pub fn toggle_item_tag(
    state: State<'_, AppState>,
    item_id: String,
    raw_tag: String,
) -> Result<Item, String> {
    let cfg = load_config_inner(&state.paths);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let item = db::toggle_item_tag(&conn, &state.paths, &item_id, &raw_tag)?;
    if cfg.write_sidecar {
        sync_item_sidecar(&state.paths, &item);
    }
    Ok(item)
}

#[tauri::command]
pub fn set_item_rating(
    state: State<'_, AppState>,
    item_id: String,
    rating: Option<f64>,
) -> Result<Item, String> {
    let cfg = load_config_inner(&state.paths);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let item = db::set_item_rating(&conn, &state.paths, &item_id, rating)?;
    if cfg.write_sidecar {
        sync_item_sidecar(&state.paths, &item);
    }
    Ok(item)
}

fn sync_item_sidecar(paths: &AppPaths, item: &Item) {
    if let Ok(abs) = resolve_item_abs(paths, item) {
        let is_file = abs.is_file();
        let meta = SidecarMeta {
            id: item.id.clone(),
            media_type: item.media_type.clone(),
            category: item.category.clone(),
            title: item.title.clone(),
            external_code: item.external_code.clone(),
            release_date: item.release_date.clone(),
            rating: item.rating,
            summary: item.summary.clone(),
            launch_target: item.launch_target.clone(),
            launch_args: item.launch_args.clone(),
            play_time_sec: item.play_time_sec,
            tags: item
                .tags
                .iter()
                .map(|t| {
                    if t.namespace == "tag" {
                        t.name.clone()
                    } else {
                        format!("{}:{}", t.namespace, t.name)
                    }
                })
                .collect(),
        };
        let _ = scanner::write_sidecar(&abs, is_file, &meta);
    }
}

#[tauri::command]
pub fn update_item(
    state: State<'_, AppState>,
    item_id: String,
    update: ItemUpdate,
) -> Result<Item, String> {
    let cfg = load_config_inner(&state.paths);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let item = db::update_item(&conn, &state.paths, &item_id, &update)?;

    if cfg.write_sidecar {
        sync_item_sidecar(&state.paths, &item);
    }
    Ok(item)
}

pub fn resolve_item_abs(paths: &AppPaths, item: &Item) -> Result<PathBuf, String> {
    let lib_root = paths.resolve_library_root(
        item.library_drive_letter.as_deref(),
        item.library_volume_serial.as_deref(),
        &item.library_rel_root,
    )?;
    crate::portable::safe_join_rel(&lib_root, &item.rel_path)
}

#[tauri::command]
pub fn open_item_folder(state: State<'_, AppState>, item_id: String) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let item = db::get_item(&conn, &state.paths, &item_id)?;
    let abs = resolve_item_abs(&state.paths, &item)?;
    let target = if abs.is_file() {
        abs.parent().unwrap_or(&abs).to_path_buf()
    } else {
        abs
    };
    Command::new("explorer")
        .arg(target)
        .spawn()
        .map_err(|e| format!("打开文件夹失败: {e}"))?;
    Ok(())
}

#[tauri::command]
pub fn launch_item(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    item_id: String,
) -> Result<(), String> {
    let cfg = load_config_inner(&state.paths);
    let item = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let item = db::get_item(&conn, &state.paths, &item_id)?;
        db::record_open(&conn, &item_id)?;
        item
    };
    let abs = resolve_item_abs(&state.paths, &item)?;

    match item.media_type.as_str() {
        "game" => {
            if let Some(target_rel) = item.launch_target.as_deref().filter(|s| !s.is_empty()) {
                let exe = crate::portable::safe_join_rel(&abs, target_rel)?;
                let work_dir = exe.parent().unwrap_or(&abs);
                let mut cmd = if !cfg.locale_emulator_path.trim().is_empty()
                    && item.launch_args.as_deref() == Some("LE")
                    && Path::new(&cfg.locale_emulator_path).exists()
                {
                    let mut c = Command::new(&cfg.locale_emulator_path);
                    c.arg(&exe);
                    c
                } else {
                    Command::new(&exe)
                };
                cmd.current_dir(work_dir);
                let mut child = cmd.spawn().map_err(|e| format!("启动游戏失败: {e}"))?;
                let started = Instant::now();
                let tracked_id = item_id.clone();
                let write_sidecar = cfg.write_sidecar;
                let app_handle = app.clone();
                std::thread::spawn(move || {
                    let _ = child.wait();
                    let elapsed = started.elapsed().as_secs() as i64;
                    if elapsed >= 1 {
                        let st = app_handle.state::<AppState>();
                        let updated_item = {
                            if let Ok(conn) = st.conn.lock() {
                                if let Ok(new_total) = db::add_play_time(&conn, &tracked_id, elapsed)
                                {
                                    let _ = app_handle.emit(
                                        "play-time-updated",
                                        serde_json::json!({
                                            "item_id": tracked_id,
                                            "play_time_sec": new_total,
                                        }),
                                    );
                                    if write_sidecar {
                                        db::get_item(&conn, &st.paths, &tracked_id).ok()
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        };
                        if let Some(it) = updated_item {
                            sync_item_sidecar(&st.paths, &it);
                        }
                    }
                });
                Ok(())
            } else {
                Command::new("explorer")
                    .arg(&abs)
                    .spawn()
                    .map_err(|e| format!("打开游戏目录失败: {e}"))?;
                Ok(())
            }
        }
        "video" => {
            let video_target = media::find_primary_video(&abs).unwrap_or(abs);
            let player = detect_tool(
                &cfg.video_player_path,
                state.paths.tools_dir.join("PotPlayerMini64.exe"),
                &[
                    r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe",
                    r"C:\Program Files\mpv\mpv.exe",
                ],
            );
            if let Some(p) = player {
                Command::new(p)
                    .arg(&video_target)
                    .spawn()
                    .map_err(|e| format!("调用外部播放器失败: {e}"))?;
            } else {
                Command::new("cmd")
                    .args(["/C", "start", "", &video_target.to_string_lossy()])
                    .spawn()
                    .map_err(|e| format!("打开视频失败: {e}"))?;
            }
            Ok(())
        }
        _ => {
            Command::new("explorer")
                .arg(&abs)
                .spawn()
                .map_err(|e| format!("打开资源失败: {e}"))?;
            Ok(())
        }
    }
}

#[tauri::command]
pub fn get_comic_pages(state: State<'_, AppState>, item_id: String) -> Result<ComicManifest, String> {
    let item = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let item = db::get_item(&conn, &state.paths, &item_id)?;
        db::record_open(&conn, &item_id)?;
        item
    };
    let abs = resolve_item_abs(&state.paths, &item)?;
    let mut cache = state.comic_cache.lock().map_err(|e| e.to_string())?;
    media::load_comic_manifest(&item.id, &item.title, &abs, &mut cache)
}

#[tauri::command]
pub fn get_audio_tracks(state: State<'_, AppState>, item_id: String) -> Result<AudioManifest, String> {
    let item = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let item = db::get_item(&conn, &state.paths, &item_id)?;
        db::record_open(&conn, &item_id)?;
        item
    };
    let abs = resolve_item_abs(&state.paths, &item)?;
    media::load_audio_manifest(&item.id, &item.title, item.cover_abs, &abs)
}

#[tauri::command]
pub fn open_novel(state: State<'_, AppState>, item_id: String) -> Result<NovelManifest, String> {
    let item = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let item = db::get_item(&conn, &state.paths, &item_id)?;
        db::record_open(&conn, &item_id)?;
        item
    };
    let abs = resolve_item_abs(&state.paths, &item)?;
    let mut cache = state.novel_cache.lock().map_err(|e| e.to_string())?;
    novel::load_novel_manifest(&item.id, &item.title, item.cover_abs, &abs, &mut cache)
}

#[tauri::command]
pub fn get_novel_chapter(
    state: State<'_, AppState>,
    item_id: String,
    chapter_index: usize,
) -> Result<NovelChapterContent, String> {
    let mut cache = state.novel_cache.lock().map_err(|e| e.to_string())?;
    if cache.get(&item_id).is_none() {
        let item = {
            let conn = state.conn.lock().map_err(|e| e.to_string())?;
            db::get_item(&conn, &state.paths, &item_id)?
        };
        let abs = resolve_item_abs(&state.paths, &item)?;
        novel::load_novel_manifest(&item.id, &item.title, item.cover_abs, &abs, &mut cache)?;
    }
    let cached = cache
        .get(&item_id)
        .ok_or_else(|| "未能加载该小说内容".to_string())?;
    novel::get_novel_chapter(cached, chapter_index)
}

#[tauri::command]
pub fn search_novel_text(
    state: State<'_, AppState>,
    item_id: String,
    query: String,
    max_results: Option<usize>,
) -> Result<Vec<NovelSearchHit>, String> {
    let mut cache = state.novel_cache.lock().map_err(|e| e.to_string())?;
    if cache.get(&item_id).is_none() {
        let item = {
            let conn = state.conn.lock().map_err(|e| e.to_string())?;
            db::get_item(&conn, &state.paths, &item_id)?
        };
        let abs = resolve_item_abs(&state.paths, &item)?;
        novel::load_novel_manifest(&item.id, &item.title, item.cover_abs, &abs, &mut cache)?;
    }
    let cached = cache
        .get(&item_id)
        .ok_or_else(|| "未能加载该小说内容".to_string())?;
    Ok(novel::search_novel_text(
        cached,
        &query,
        max_results.unwrap_or(80),
    ))
}

#[tauri::command]
pub fn save_item_progress(
    state: State<'_, AppState>,
    item_id: String,
    progress_json: String,
) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::save_item_progress(&conn, &item_id, &progress_json)
}

#[tauri::command]
pub fn regenerate_cover(state: State<'_, AppState>, item_id: String) -> Result<Item, String> {
    let cfg = load_config_inner(&state.paths);
    let ffmpeg = media::resolve_ffmpeg(&cfg.ffmpeg_path, &state.paths.tools_dir);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let item = db::get_item(&conn, &state.paths, &item_id)?;
    let abs = resolve_item_abs(&state.paths, &item)?;
    let is_file = abs.is_file();
    let (cover_rel, crop_json) = scanner::extract_cover_for_item(
        &abs,
        &item.media_type,
        is_file,
        &item.id,
        &state.paths,
        ffmpeg.as_deref(),
    )
    .ok_or_else(|| {
        if item.media_type == "video" && ffmpeg.is_none() {
            "未检测到 ffmpeg.exe，请在「设置」配置或放入 tools/ffmpeg.exe".to_string()
        } else {
            "未能从该资源提取到封面图".to_string()
        }
    })?;
    // 从原目录重新提取时清理旧的手动原始备份，确保裁剪原图与新封面一致
    let raw_backup = state.paths.covers_raw_dir.join(format!("{item_id}.webp"));
    if raw_backup.exists() {
        let _ = fs::remove_file(&raw_backup);
    }
    db::update_item_cover_with_crop(&conn, &item_id, Some(&cover_rel), crop_json.as_deref())?;
    db::get_item(&conn, &state.paths, &item_id)
}

#[tauri::command]
pub fn set_item_cover_from_file(
    state: State<'_, AppState>,
    item_id: String,
    image_path: String,
) -> Result<Item, String> {
    let p = PathBuf::from(&image_path);
    if !p.is_file() {
        return Err(format!("所选封面图片不存在: {image_path}"));
    }
    let bytes = fs::read(&p).map_err(|e| format!("读取封面图片失败: {e}"))?;
    set_item_cover_bytes_inner(&state, &item_id, &bytes)
}

#[tauri::command]
pub fn set_item_cover_from_bytes(
    state: State<'_, AppState>,
    item_id: String,
    bytes: Vec<u8>,
) -> Result<Item, String> {
    if bytes.is_empty() {
        return Err("图片内容为空".to_string());
    }
    set_item_cover_bytes_inner(&state, &item_id, &bytes)
}

fn set_item_cover_bytes_inner(
    state: &State<'_, AppState>,
    item_id: &str,
    bytes: &[u8],
) -> Result<Item, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let existing = db::get_item(&conn, &state.paths, item_id)?;
    let img = image::load_from_memory(bytes).map_err(|e| format!("解码封面图片失败: {e}"))?;

    // 1. 保留未裁剪原图备份（<= 1600px），供后续随时无损重裁或恢复原图
    let raw_path = state.paths.covers_raw_dir.join(format!("{item_id}.webp"));
    cover_crop::save_dynamic_webp(&img, cover_crop::RAW_BACKUP_MAX_DIM, &raw_path)?;

    // 2. 应用保守自动裁剪生成展示封面（正常比例直接原样保留）
    let target_ratio = cover_crop::target_ratio_for_media(&existing.media_type);
    let (processed, crop_meta) = cover_crop::analyze_and_auto_crop(&img, target_ratio);
    let rel = format!("{item_id}.webp");
    let out = state.paths.covers_dir.join(&rel);
    cover_crop::save_dynamic_webp(&processed, cover_crop::DISPLAY_MAX_DIM, &out)?;
    let crop_json = crop_meta.and_then(|m| serde_json::to_string(&m).ok());

    db::update_item_cover_with_crop(&conn, item_id, Some(&rel), crop_json.as_deref())?;
    db::get_item(&conn, &state.paths, item_id)
}

fn resolve_raw_cover_source(paths: &AppPaths, item: &Item) -> (Option<PathBuf>, bool) {
    let raw_backup = paths.covers_raw_dir.join(format!("{}.webp", item.id));
    if raw_backup.is_file() {
        return (Some(raw_backup), true);
    }
    if let Ok(abs) = resolve_item_abs(paths, item) {
        if abs.is_dir() {
            if let Some(folder_img) = scanner::find_folder_cover(&abs) {
                return (Some(folder_img), true);
            }
        }
    }
    if let Some(rel) = item.cover_rel.as_deref() {
        let fallback = paths.covers_dir.join(rel);
        if fallback.is_file() {
            return (Some(fallback), false);
        }
    }
    (None, false)
}

fn load_raw_cover_image(paths: &AppPaths, item: &Item) -> Result<image::DynamicImage, String> {
    let (source_path, _) = resolve_raw_cover_source(paths, item);
    if let Some(p) = source_path {
        let bytes = fs::read(&p).map_err(|e| format!("读取原图失败: {e}"))?;
        return image::load_from_memory(&bytes).map_err(|e| format!("解码原图失败: {e}"));
    }
    if let Ok(abs) = resolve_item_abs(paths, item) {
        if abs.is_file() {
            if let Some(bytes) = scanner::extract_zip_first_image(&abs) {
                return image::load_from_memory(&bytes).map_err(|e| format!("解码压缩包封面失败: {e}"));
            }
        }
    }
    Err("未找到可供裁剪的封面原图".to_string())
}

#[tauri::command]
pub fn get_cover_source_info(
    state: State<'_, AppState>,
    item_id: String,
) -> Result<CoverSourceInfo, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let item = db::get_item(&conn, &state.paths, &item_id)?;
    let (source_path, has_raw_source) = resolve_raw_cover_source(&state.paths, &item);
    Ok(CoverSourceInfo {
        item_id: item.id,
        source_abs: source_path.map(|p| p.to_string_lossy().into_owned()),
        crop_json: item.cover_crop_json,
        media_type: item.media_type,
        has_raw_source,
    })
}

#[tauri::command]
pub fn apply_cover_crop(
    state: State<'_, AppState>,
    item_id: String,
    crop: Option<CropRect>,
) -> Result<Item, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let item = db::get_item(&conn, &state.paths, &item_id)?;
    let raw_img = load_raw_cover_image(&state.paths, &item)?;

    let rel = format!("{item_id}.webp");
    let out = state.paths.covers_dir.join(&rel);
    let crop_json = if let Some(rect) = crop {
        let cropped = cover_crop::crop_dynamic_image(&raw_img, &rect);
        cover_crop::save_dynamic_webp(&cropped, cover_crop::DISPLAY_MAX_DIM, &out)?;
        let meta = CoverCropMeta {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            mode: "manual".to_string(),
        };
        serde_json::to_string(&meta).ok()
    } else {
        // 恢复原图（不裁剪）
        cover_crop::save_dynamic_webp(&raw_img, cover_crop::DISPLAY_MAX_DIM, &out)?;
        let meta = CoverCropMeta {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
            mode: "none".to_string(),
        };
        serde_json::to_string(&meta).ok()
    };

    db::update_item_cover_with_crop(&conn, &item_id, Some(&rel), crop_json.as_deref())?;
    db::get_item(&conn, &state.paths, &item_id)
}

#[tauri::command]
pub fn auto_crop_cover(state: State<'_, AppState>, item_id: String) -> Result<Item, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let item = db::get_item(&conn, &state.paths, &item_id)?;
    let raw_img = load_raw_cover_image(&state.paths, &item)?;
    let target_ratio = cover_crop::target_ratio_for_media(&item.media_type);
    let (processed, crop_meta) = cover_crop::analyze_and_auto_crop(&raw_img, target_ratio);
    let rel = format!("{item_id}.webp");
    let out = state.paths.covers_dir.join(&rel);
    cover_crop::save_dynamic_webp(&processed, cover_crop::DISPLAY_MAX_DIM, &out)?;
    let crop_json = crop_meta.and_then(|m| serde_json::to_string(&m).ok());
    db::update_item_cover_with_crop(&conn, &item_id, Some(&rel), crop_json.as_deref())?;
    db::get_item(&conn, &state.paths, &item_id)
}

#[tauri::command]
pub fn list_game_executables(
    state: State<'_, AppState>,
    item_id: String,
) -> Result<Vec<String>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let item = db::get_item(&conn, &state.paths, &item_id)?;
    let abs = resolve_item_abs(&state.paths, &item)?;
    Ok(scanner::list_game_executables(&abs))
}

#[tauri::command]
pub fn preview_title_cleanup(state: State<'_, AppState>) -> Result<Vec<CleanupProposal>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let games = db::query_items(
        &conn,
        &state.paths,
        &ItemQuery {
            media_type: Some("game".to_string()),
            sort_by: Some("title_asc".to_string()),
            limit: Some(5000),
            ..Default::default()
        },
    )?;
    let mut proposals: Vec<CleanupProposal> = games
        .iter()
        .filter_map(scanner::analyze_title_cleanup)
        .collect();
    // 含评价拆分或缺失社团的排在最前面，方便用户一眼核对
    proposals.sort_by(|a, b| {
        let score = |p: &CleanupProposal| -> u8 {
            (if p.proposed_review.is_some() { 2 } else { 0 })
                + (if p.proposed_circle_tag.is_some() { 1 } else { 0 })
        };
        score(b)
            .cmp(&score(a))
            .then_with(|| a.current_title.cmp(&b.current_title))
    });
    Ok(proposals)
}

#[tauri::command]
pub fn apply_title_cleanup(
    state: State<'_, AppState>,
    entries: Vec<CleanupApplyEntry>,
) -> Result<usize, String> {
    let cfg = load_config_inner(&state.paths);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let mut applied = 0usize;
    let mut affected_ids = Vec::new();

    for entry in entries {
        let Ok(current) = db::get_item(&conn, &state.paths, &entry.item_id) else {
            continue;
        };
        let mut changed = false;

        let trimmed_title = entry.new_title.trim();
        let title_upd = if !trimmed_title.is_empty() && trimmed_title != current.title {
            changed = true;
            Some(trimmed_title.to_string())
        } else {
            None
        };

        let summary_upd = if let Some(review) = entry
            .new_summary
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let existing = current.summary.as_deref().unwrap_or("").trim();
            let merged = if existing.is_empty() {
                review.to_string()
            } else if existing.contains(review) {
                existing.to_string()
            } else {
                format!("{existing}\n{review}")
            };
            if merged != existing {
                changed = true;
                Some(merged)
            } else {
                None
            }
        } else {
            None
        };

        if title_upd.is_some() || summary_upd.is_some() {
            let upd = ItemUpdate {
                title: title_upd,
                category: None,
                external_code: None,
                release_date: None,
                rating: None,
                summary: summary_upd,
                launch_target: None,
                launch_args: None,
                play_time_sec: None,
                tags: None,
            };
            db::update_item(&conn, &state.paths, &entry.item_id, &upd)?;
        }

        if let Some(circle) = entry
            .add_circle_tag
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let raw = format!("circle:{circle}");
            let added =
                db::batch_update_item_tags(&conn, &[entry.item_id.clone()], &raw, "add")?;
            if !added.is_empty() {
                changed = true;
            }
        }

        if changed {
            applied += 1;
            affected_ids.push(entry.item_id);
        }
    }

    if cfg.write_sidecar {
        sync_items_sidecar(&conn, &state.paths, &affected_ids);
    }

    Ok(applied)
}

#[tauri::command]
pub fn get_video_episodes(state: State<'_, AppState>, item_id: String) -> Result<VideoManifest, String> {
    let item = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        db::get_item(&conn, &state.paths, &item_id)?
    };
    let abs = resolve_item_abs(&state.paths, &item)?;
    media::load_video_manifest(&item.id, &item.title, item.category, item.cover_abs, &abs)
}

#[tauri::command]
pub fn play_video_episode(
    state: State<'_, AppState>,
    item_id: String,
    episode_index: usize,
    total_episodes: usize,
    label: String,
    abs_path: String,
) -> Result<(), String> {
    let target = PathBuf::from(&abs_path);
    if !target.exists() {
        return Err(format!("视频文件不存在: {abs_path}"));
    }
    let progress = serde_json::json!({
        "episode": episode_index,
        "total": total_episodes,
        "label": label,
    })
    .to_string();
    {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        db::record_open(&conn, &item_id)?;
        db::save_item_progress(&conn, &item_id, &progress)?;
    }
    let cfg = load_config_inner(&state.paths);
    let player = detect_tool(
        &cfg.video_player_path,
        state.paths.tools_dir.join("PotPlayerMini64.exe"),
        &[
            r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe",
            r"C:\Program Files\mpv\mpv.exe",
        ],
    );
    if let Some(p) = player {
        Command::new(p)
            .arg(&target)
            .spawn()
            .map_err(|e| format!("调用外部播放器失败: {e}"))?;
    } else {
        Command::new("cmd")
            .args(["/C", "start", "", &target.to_string_lossy()])
            .spawn()
            .map_err(|e| format!("打开视频失败: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
pub fn open_external_file(state: State<'_, AppState>, abs_path: String) -> Result<(), String> {
    let target = PathBuf::from(&abs_path);
    if !target.exists() {
        return Err(format!("文件不存在: {abs_path}"));
    }
    let cfg = load_config_inner(&state.paths);
    let player = detect_tool(
        &cfg.video_player_path,
        state.paths.tools_dir.join("PotPlayerMini64.exe"),
        &[
            r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe",
            r"C:\Program Files\mpv\mpv.exe",
        ],
    );
    if let Some(p) = player {
        Command::new(p)
            .arg(&target)
            .spawn()
            .map_err(|e| format!("调用外部播放器失败: {e}"))?;
    } else {
        Command::new("cmd")
            .args(["/C", "start", "", &target.to_string_lossy()])
            .spawn()
            .map_err(|e| format!("外部打开失败: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sidecar_sync_on_tag_delete_and_cover_import() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = db::open_db(&paths.db_path).unwrap();

        let game_dir = tmp.path().join("Games").join("SampleGame");
        fs::create_dir_all(&game_dir).unwrap();
        let rel_root = paths.to_drive_rel(game_dir.parent().unwrap()).unwrap();
        let lib = db::add_library(&conn, "Games", "game", None, None, &rel_root, "auto").unwrap();
        let now = db::now_unix();
        conn.execute(
            "INSERT INTO items (id, library_id, media_type, title, rel_path, created_at, updated_at)
             VALUES ('g-1', ?1, 'game', 'SampleGame', 'SampleGame', ?2, ?2)",
            rusqlite::params![lib.id, now],
        )
        .unwrap();

        // 打两个标签并同步侧边文件
        let tag_a = db::create_tag(&conn, "circle:OldCircle").unwrap();
        let _tag_b = db::create_tag(&conn, "纯爱").unwrap();
        db::set_item_tags(&conn, "g-1", &["circle:OldCircle".into(), "纯爱".into()]).unwrap();
        sync_items_sidecar(&conn, &paths, &["g-1".to_string()]);

        let sc_before = scanner::read_sidecar(&game_dir, false).unwrap();
        assert_eq!(sc_before.tags.len(), 2);

        // 删除 circle:OldCircle 后同步侧边文件，确认不会回流
        let affected = db::delete_tag(&conn, tag_a.id).unwrap();
        sync_items_sidecar(&conn, &paths, &affected);
        let sc_after = scanner::read_sidecar(&game_dir, false).unwrap();
        assert_eq!(sc_after.tags, vec!["纯爱".to_string()]);

        // 验证 4x4 PNG 与 BMP 字节流手动导入生成 WebP 封面
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([80, 140, 240, 255]));
        let mut png_bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img.clone())
            .write_to(&mut png_bytes, image::ImageFormat::Png)
            .unwrap();
        let cover_out = paths.covers_dir.join("g-1.webp");
        scanner::save_cover_bytes(png_bytes.get_ref(), &cover_out).unwrap();
        assert!(cover_out.exists());

        let mut bmp_bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut bmp_bytes, image::ImageFormat::Bmp)
            .unwrap();
        let bmp_cover_out = paths.covers_dir.join("g-1-bmp.webp");
        scanner::save_cover_bytes(bmp_bytes.get_ref(), &bmp_cover_out).unwrap();
        assert!(bmp_cover_out.exists());
    }
}
