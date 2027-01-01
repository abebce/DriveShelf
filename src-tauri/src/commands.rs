use crate::cover_crop;
use crate::db;
use crate::media::{self, ComicCache, ComicPagePool};
use crate::models::{
    AppConfig, AudioManifest, BackupInfo, CleanupApplyEntry, CleanupProposal, ComicManifest,
    ComicVolumeGroupApplyEntry, ComicVolumeGroupProposal, CoverCropMeta, CoverSourceInfo,
    CropRect, DeleteComicResult, EnvironmentInfo, Item, ItemQuery, ItemUpdate, Library,
    LibraryStats, MissingItemSummary, NovelChapterContent, NovelManifest, NovelSearchHit,
    ScanResult, SidecarMeta, Tag, VideoManifest,
};
use crate::novel::{self, NovelCache};
use crate::portable::AppPaths;
use crate::scanner;
use rusqlite::Connection;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, State};

const PLAYTIME_POLL_INTERVAL: Duration = Duration::from_secs(5);
const PLAYTIME_LAUNCH_GRACE: Duration = Duration::from_secs(15);
const PLAYTIME_FLUSH_INTERVAL_SEC: i64 = 60;

static ACTIVE_PLAYTIME_TRACKERS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn tracker_registry() -> &'static Mutex<HashSet<String>> {
    ACTIVE_PLAYTIME_TRACKERS.get_or_init(|| Mutex::new(HashSet::new()))
}

struct TrackerGuard {
    app: tauri::AppHandle,
    item_id: String,
}

impl Drop for TrackerGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = tracker_registry().lock() {
            set.remove(&self.item_id);
        }
        let _ = self.app.emit(
            "game-running-changed",
            serde_json::json!({
                "item_id": self.item_id,
                "running": false,
            }),
        );
    }
}

#[tauri::command]
pub fn get_running_games() -> Vec<String> {
    tracker_registry()
        .lock()
        .map(|set| set.iter().cloned().collect())
        .unwrap_or_default()
}

#[cfg(windows)]
mod process_watch {
    use std::ffi::c_void;
    use std::path::Path;

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const INVALID_HANDLE_VALUE: isize = -1;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut c_void;
        fn Process32FirstW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
        fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> *mut c_void;
        fn QueryFullProcessImageNameW(
            h_process: *mut c_void,
            dw_flags: u32,
            lp_exe_name: *mut u16,
            lpdw_size: *mut u32,
        ) -> i32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    pub fn normalize_win_path(raw: &str) -> String {
        let stripped = raw.strip_prefix(r"\\?\").unwrap_or(raw);
        let replaced = stripped.replace('/', "\\");
        replaced.trim_end_matches('\\').to_ascii_lowercase()
    }

    pub fn path_is_inside_dir_normalized(img_norm: &str, dir_prefix: &str) -> bool {
        if dir_prefix.len() <= 2 {
            // 保护：绝不匹配盘符根目录（例如 "e:"）
            return false;
        }
        img_norm.starts_with(dir_prefix) && img_norm.as_bytes().get(dir_prefix.len()) == Some(&b'\\')
    }

    pub fn path_is_inside_dir(image_path: &str, dir_prefix: &str) -> bool {
        let img = normalize_win_path(image_path);
        path_is_inside_dir_normalized(&img, dir_prefix)
    }

    pub fn snapshot_running_process_paths() -> Vec<String> {
        let mut paths = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap.is_null() || snap as isize == INVALID_HANDLE_VALUE {
                return paths;
            }
            let mut entry: ProcessEntry32W = std::mem::zeroed();
            entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
            let mut buf = [0u16; 1024];

            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let pid = entry.th32_process_id;
                    if pid != 0 && pid != 4 {
                        let proc_handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                        if !proc_handle.is_null() {
                            let mut size = buf.len() as u32;
                            if QueryFullProcessImageNameW(proc_handle, 0, buf.as_mut_ptr(), &mut size) != 0 {
                                let img = String::from_utf16_lossy(&buf[..size as usize]);
                                paths.push(normalize_win_path(&img));
                            }
                            CloseHandle(proc_handle);
                        }
                    }
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
        paths
    }

    pub fn dir_has_process_in_snapshot(game_dir: &Path, proc_paths: &[String]) -> bool {
        let dir_norm = normalize_win_path(&game_dir.to_string_lossy());
        if dir_norm.len() <= 2 {
            return false;
        }
        proc_paths
            .iter()
            .any(|img| path_is_inside_dir_normalized(img, &dir_norm))
    }

    pub fn any_process_in_dir(game_dir: &Path) -> bool {
        let dir_norm = normalize_win_path(&game_dir.to_string_lossy());
        if dir_norm.len() <= 2 {
            return false;
        }
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap.is_null() || snap as isize == INVALID_HANDLE_VALUE {
                return false;
            }
            let mut entry: ProcessEntry32W = std::mem::zeroed();
            entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
            let mut found = false;
            let mut buf = [0u16; 1024];

            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let pid = entry.th32_process_id;
                    if pid != 0 && pid != 4 {
                        let proc_handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                        if !proc_handle.is_null() {
                            let mut size = buf.len() as u32;
                            if QueryFullProcessImageNameW(proc_handle, 0, buf.as_mut_ptr(), &mut size) != 0 {
                                let img = String::from_utf16_lossy(&buf[..size as usize]);
                                if path_is_inside_dir(&img, &dir_norm) {
                                    found = true;
                                }
                            }
                            CloseHandle(proc_handle);
                        }
                    }
                    if found || Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
            found
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn test_path_matching_windows() {
            let dir = normalize_win_path(r"\\?\E:\Games\SampleGame\");
            assert!(path_is_inside_dir(r"E:\Games\SampleGame\Game.exe", &dir));
            assert!(path_is_inside_dir(r"e:/games/samplegame/bin/sub.exe", &dir));
            assert!(!path_is_inside_dir(r"E:\Games\SampleGame2\Game.exe", &dir));
            assert!(!path_is_inside_dir(r"E:\Games\Other.exe", r"e:"));
        }
    }
}

fn spawn_playtime_tracker(
    app: &tauri::AppHandle,
    item_id: String,
    mut child: Option<std::process::Child>,
    watch_dir: Option<PathBuf>,
    write_sidecar: bool,
    use_launch_grace: bool,
) {
    let should_track = tracker_registry()
        .lock()
        .map(|mut set| set.insert(item_id.clone()))
        .unwrap_or(false);
    if !should_track {
        return;
    }
    let _ = app.emit(
        "game-running-changed",
        serde_json::json!({
            "item_id": item_id,
            "running": true,
        }),
    );
    let tracked_id = item_id;
    let app_handle = app.clone();
    std::thread::spawn(move || {
        let _guard = TrackerGuard {
            app: app_handle.clone(),
            item_id: tracked_id.clone(),
        };
        let started = Instant::now();
        let mut flushed_sec: i64 = 0;

        #[cfg(windows)]
        {
            let mut direct_running = child.is_some();
            loop {
                std::thread::sleep(PLAYTIME_POLL_INTERVAL);
                if direct_running {
                    direct_running = child
                        .as_mut()
                        .map(|c| matches!(c.try_wait(), Ok(None)))
                        .unwrap_or(false);
                }
                let dir_running = watch_dir
                    .as_deref()
                    .map(process_watch::any_process_in_dir)
                    .unwrap_or(false);
                let total_sec = started.elapsed().as_secs() as i64;
                let past_grace = !use_launch_grace || started.elapsed() >= PLAYTIME_LAUNCH_GRACE;
                if !direct_running && !dir_running && past_grace {
                    break;
                }
                // 每 60 秒仅写一次数据库并刷新 UI，不写 .driveshelf.json 以避免频繁唤醒移动硬盘
                let pending = total_sec - flushed_sec;
                if pending >= PLAYTIME_FLUSH_INTERVAL_SEC {
                    flush_play_time(&app_handle, &tracked_id, pending, false);
                    flushed_sec += pending;
                }
            }
        }

        #[cfg(not(windows))]
        {
            if let Some(mut c) = child {
                let _ = c.wait();
            }
            let _ = watch_dir;
            let _ = use_launch_grace;
        }

        let total_sec = started.elapsed().as_secs() as i64;
        let remaining = total_sec - flushed_sec;
        if remaining >= 1 {
            flush_play_time(&app_handle, &tracked_id, remaining, write_sidecar);
        } else if write_sidecar && flushed_sec >= 1 {
            let st = app_handle.state::<AppState>();
            let item_opt = st
                .conn
                .lock()
                .ok()
                .and_then(|conn| db::get_item(&conn, &st.paths, &tracked_id).ok());
            if let Some(it) = item_opt {
                sync_item_sidecar(&st.paths, &it);
            }
        }
    });
}

/// 启动时扫描一次系统进程快照，若发现库内游戏仍在运行则自动重新接管计时（不增加启动次数、不阻塞窗口启动）。
pub fn reattach_running_games(app: tauri::AppHandle) {
    #[cfg(windows)]
    std::thread::spawn(move || {
        let proc_paths = process_watch::snapshot_running_process_paths();
        if proc_paths.is_empty() {
            return;
        }
        let state = app.state::<AppState>();
        let cfg = load_config_inner(&state.paths);
        let candidates: Vec<(String, PathBuf)> = {
            let Ok(conn) = state.conn.lock() else {
                return;
            };
            let query = ItemQuery {
                media_type: Some("game".to_string()),
                include_missing: Some(false),
                limit: Some(5000),
                ..Default::default()
            };
            let Ok(items) = db::query_items(&conn, &state.paths, &query) else {
                return;
            };
            items
                .into_iter()
                .filter(|it| !it.is_collection)
                .filter_map(|it| {
                    let abs = resolve_item_abs(&state.paths, &it).ok()?;
                    // 先用纯字符串快照匹配，避免唤醒休眠磁盘上的无关目录
                    if abs.parent().is_some()
                        && process_watch::dir_has_process_in_snapshot(&abs, &proc_paths)
                        && abs.is_dir()
                    {
                        Some((it.id, abs))
                    } else {
                        None
                    }
                })
                .collect()
        };
        for (item_id, abs) in candidates {
            spawn_playtime_tracker(&app, item_id, None, Some(abs), cfg.write_sidecar, false);
        }
    });
    #[cfg(not(windows))]
    let _ = app;
}

fn flush_play_time(
    app_handle: &tauri::AppHandle,
    tracked_id: &str,
    delta_sec: i64,
    write_sidecar_now: bool,
) {
    if delta_sec <= 0 {
        return;
    }
    let st = app_handle.state::<AppState>();
    let updated_item = {
        if let Ok(conn) = st.conn.lock() {
            if let Ok(new_total) = db::add_play_time(&conn, tracked_id, delta_sec) {
                let _ = app_handle.emit(
                    "play-time-updated",
                    serde_json::json!({
                        "item_id": tracked_id,
                        "play_time_sec": new_total,
                    }),
                );
                if write_sidecar_now {
                    db::get_item(&conn, &st.paths, tracked_id).ok()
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

pub struct AppState {
    pub paths: AppPaths,
    pub conn: Mutex<Connection>,
    pub comic_cache: Mutex<ComicCache>,
    pub comic_page_pool: Mutex<ComicPagePool>,
    pub novel_cache: Mutex<NovelCache>,
}

impl AppState {
    pub fn invalidate_comic(&self, item_id: &str) {
        if let Ok(mut cache) = self.comic_cache.lock() {
            cache.remove(item_id);
        }
        if let Ok(mut pool) = self.comic_page_pool.lock() {
            pool.invalidate_item(item_id);
        }
    }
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
pub async fn scan_library(
    app: tauri::AppHandle,
    library_id: i64,
) -> Result<ScanResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let cfg = load_config_inner(&state.paths);
        let ffmpeg = media::resolve_ffmpeg(&cfg.ffmpeg_path, &state.paths.tools_dir);
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let lib = db::get_library(&conn, library_id)?;
        let lib_name = lib.name.clone();
        let app_for_prog = app.clone();
        let mut on_progress = |cur: usize, total: usize, label: &str| {
            let _ = app_for_prog.emit(
                "scan-progress",
                serde_json::json!({
                    "library_name": lib_name,
                    "current": cur,
                    "total": total,
                    "item": label,
                }),
            );
        };
        let (res, reordered_ids) = scanner::scan_library_with_progress(
            &conn,
            &state.paths,
            &lib,
            cfg.write_sidecar,
            ffmpeg.as_deref(),
            &mut on_progress,
        )?;
        if !reordered_ids.is_empty() {
            if let Ok(mut cache) = state.comic_cache.lock() {
                for id in &reordered_ids {
                    cache.remove(id);
                }
            }
            for id in &reordered_ids {
                let _ = refresh_comic_cover_from_first_volume(&conn, &state.paths, id, false);
            }
        }
        Ok(res)
    })
    .await
    .map_err(|e| format!("扫描线程异常: {e}"))?
}

#[tauri::command]
pub async fn scan_all_libraries(
    app: tauri::AppHandle,
    media_type: Option<String>,
) -> Result<Vec<ScanResult>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let cfg = load_config_inner(&state.paths);
        let ffmpeg = media::resolve_ffmpeg(&cfg.ffmpeg_path, &state.paths.tools_dir);
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let filter_mt = media_type
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "all" && *s != "settings")
            .map(|s| s.to_lowercase());
        let libs: Vec<_> = db::list_libraries(&conn)?
            .into_iter()
            .filter(|l| l.enabled && filter_mt.as_deref().map_or(true, |mt| l.media_type == mt))
            .collect();
        let mut results = Vec::new();
        for lib in libs {
            let lib_name = lib.name.clone();
            let app_for_prog = app.clone();
            let mut on_progress = |cur: usize, total: usize, label: &str| {
                let _ = app_for_prog.emit(
                    "scan-progress",
                    serde_json::json!({
                        "library_name": lib_name,
                        "current": cur,
                        "total": total,
                        "item": label,
                    }),
                );
            };
            let (res, reordered_ids) = scanner::scan_library_with_progress(
                &conn,
                &state.paths,
                &lib,
                cfg.write_sidecar,
                ffmpeg.as_deref(),
                &mut on_progress,
            )?;
            if !reordered_ids.is_empty() {
                if let Ok(mut cache) = state.comic_cache.lock() {
                    for id in &reordered_ids {
                        cache.remove(id);
                    }
                }
                for id in &reordered_ids {
                    let _ = refresh_comic_cover_from_first_volume(&conn, &state.paths, id, false);
                }
            }
            results.push(res);
        }
        Ok(results)
    })
    .await
    .map_err(|e| format!("扫描线程异常: {e}"))?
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
pub fn create_tag(
    state: State<'_, AppState>,
    media_type: String,
    raw_tag: String,
) -> Result<Tag, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::create_tag(&conn, &media_type, &raw_tag)
}

pub fn sync_items_sidecar(conn: &Connection, paths: &AppPaths, item_ids: &[String]) {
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
    media_type: String,
    namespace: String,
    tag_ids: Vec<i64>,
) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::reorder_tags(&conn, &media_type, &namespace, &tag_ids)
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

#[tauri::command]
pub fn set_item_cleared(
    state: State<'_, AppState>,
    item_id: String,
    cleared: bool,
) -> Result<Item, String> {
    let cfg = load_config_inner(&state.paths);
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let item = db::set_item_cleared(&conn, &state.paths, &item_id, cleared)?;
    if cfg.write_sidecar {
        sync_item_sidecar(&state.paths, &item);
    }
    Ok(item)
}

pub fn sync_item_sidecar(paths: &AppPaths, item: &Item) {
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
            is_cleared: item.is_cleared,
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
    let (item, first_vol) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let item = db::get_item(&conn, &state.paths, &item_id)?;
        let first_vol = if item.is_collection {
            db::get_collection_volumes(&conn, &state.paths, &item.id)?
                .into_iter()
                .next()
        } else {
            None
        };
        (item, first_vol)
    };
    let target_item = first_vol.as_ref().unwrap_or(&item);
    let abs = resolve_item_abs(&state.paths, target_item)?;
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

#[cfg(windows)]
mod recycle_bin {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    const FO_DELETE: u32 = 3;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_NOCONFIRMATION: u16 = 0x0010;
    const FOF_ALLOWUNDO: u16 = 0x0040;
    const FOF_NOERRORUI: u16 = 0x0400;

    #[repr(C)]
    struct ShFileOpStructW {
        hwnd: *mut c_void,
        w_func: u32,
        p_from: *const u16,
        p_to: *const u16,
        f_flags: u16,
        f_any_operations_aborted: i32,
        h_name_mappings: *mut c_void,
        lpsz_progress_title: *const u16,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHFileOperationW(lp_file_op: *mut ShFileOpStructW) -> i32;
    }

    pub fn normalize_for_shell(path: &Path) -> PathBuf {
        let s = path.to_string_lossy();
        let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
        PathBuf::from(stripped.replace('/', "\\"))
    }

    pub fn encode_double_null_utf16(path: &Path) -> Vec<u16> {
        let clean = normalize_for_shell(path);
        clean
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .chain(std::iter::once(0))
            .collect()
    }

    pub fn move_to_recycle_bin(path: &Path) -> Result<(), String> {
        let clean = normalize_for_shell(path);
        if !clean.exists() {
            return Ok(());
        }
        let wide = encode_double_null_utf16(&clean);
        let mut op = ShFileOpStructW {
            hwnd: std::ptr::null_mut(),
            w_func: FO_DELETE,
            p_from: wide.as_ptr(),
            p_to: std::ptr::null(),
            f_flags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT,
            f_any_operations_aborted: 0,
            h_name_mappings: std::ptr::null_mut(),
            lpsz_progress_title: std::ptr::null(),
        };
        let code = unsafe { SHFileOperationW(&mut op) };
        if code != 0 {
            return Err(format!("移入回收站失败（错误码 {code}）: {}", clean.display()));
        }
        if op.f_any_operations_aborted != 0 {
            return Err(format!("移入回收站操作被取消或中断: {}", clean.display()));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod recycle_bin {
    use std::path::Path;

    pub fn move_to_recycle_bin(path: &Path) -> Result<(), String> {
        if !path.exists() {
            return Ok(());
        }
        if path.is_dir() {
            std::fs::remove_dir_all(path).map_err(|e| format!("删除目录失败 {}: {e}", path.display()))
        } else {
            std::fs::remove_file(path).map_err(|e| format!("删除文件失败 {}: {e}", path.display()))
        }
    }
}

fn collect_sidecar_candidates(abs: &Path, existed: bool, is_file: bool) -> Vec<PathBuf> {
    if existed {
        if is_file {
            vec![scanner::sidecar_path_for(abs, true)]
        } else {
            // 文件夹内部的 .driveshelf.json 会随文件夹整体进入回收站，无需重复处理
            Vec::new()
        }
    } else {
        // 文件/目录已不在硬盘上时，顺手检测两种形态的残留侧边 JSON
        vec![
            scanner::sidecar_path_for(abs, true),
            scanner::sidecar_path_for(abs, false),
        ]
    }
}

fn remove_item_covers(paths: &AppPaths, item: &Item) {
    let candidates = [
        paths.covers_dir.join(format!("{}.webp", item.id)),
        paths.covers_raw_dir.join(format!("{}.webp", item.id)),
    ];
    for p in candidates {
        if p.is_file() {
            let _ = fs::remove_file(&p);
        }
    }
    if let Some(rel) = item.cover_rel.as_deref() {
        let p = paths.covers_dir.join(rel);
        if p.is_file() {
            let _ = fs::remove_file(&p);
        }
    }
}

fn recycle_comic_target(abs: &Path) -> Result<(usize, usize), String> {
    let existed = abs.exists();
    let is_file = abs.is_file();
    let mut recycled_files = 0usize;
    let mut recycled_sidecars = 0usize;

    if existed {
        recycle_bin::move_to_recycle_bin(abs)?;
        recycled_files += 1;
    }

    for sidecar in collect_sidecar_candidates(abs, existed, is_file) {
        if sidecar.exists() {
            recycle_bin::move_to_recycle_bin(&sidecar)?;
            recycled_sidecars += 1;
        }
    }

    Ok((recycled_files, recycled_sidecars))
}

#[tauri::command]
pub fn delete_comic_item(
    state: State<'_, AppState>,
    item_id: String,
) -> Result<DeleteComicResult, String> {
    let (item, targets) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let item = db::get_item(&conn, &state.paths, &item_id)?;
        if item.media_type != "comic" {
            return Err("目前仅支持在软件内删除漫画资源".to_string());
        }
        let targets = if item.is_collection {
            db::get_collection_volumes(&conn, &state.paths, &item.id)?
        } else {
            vec![item.clone()]
        };
        (item, targets)
    };

    if let Ok(mut cache) = state.comic_cache.lock() {
        cache.remove(&item.id);
        for t in &targets {
            cache.remove(&t.id);
        }
    }

    // 先把硬盘文件及对应隐藏 .json 移入回收站，成功后再清理数据库与封面缓存
    let mut recycled_files = 0usize;
    let mut recycled_sidecars = 0usize;
    for t in &targets {
        if let Ok(abs) = resolve_item_abs(&state.paths, t) {
            let (rf, rs) = recycle_comic_target(&abs)?;
            recycled_files += rf;
            recycled_sidecars += rs;
        }
    }

    let mut deleted_ids = Vec::new();
    {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| format!("开启删除事务失败: {e}"))?;
        if item.is_collection {
            for t in &targets {
                tx.execute("DELETE FROM items WHERE id = ?1", rusqlite::params![t.id])
                    .map_err(|e| format!("删除分卷记录失败: {e}"))?;
                deleted_ids.push(t.id.clone());
            }
        }
        tx.execute("DELETE FROM items WHERE id = ?1", rusqlite::params![item.id])
            .map_err(|e| format!("删除漫画记录失败: {e}"))?;
        deleted_ids.push(item.id.clone());
        tx.commit().map_err(|e| format!("提交删除事务失败: {e}"))?;
    }

    for t in &targets {
        remove_item_covers(&state.paths, t);
    }
    remove_item_covers(&state.paths, &item);

    Ok(DeleteComicResult {
        deleted_ids,
        recycled_files,
        recycled_sidecars,
        updated_collection: None,
        collection_dissolved: false,
    })
}

#[tauri::command]
pub fn delete_comic_volume(
    state: State<'_, AppState>,
    collection_id: String,
    child_id: String,
) -> Result<DeleteComicResult, String> {
    let (child, was_first) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let col = db::get_item(&conn, &state.paths, &collection_id)?;
        if col.media_type != "comic" || !col.is_collection {
            return Err("目标条目不是漫画合集".to_string());
        }
        let vols = db::get_collection_volumes(&conn, &state.paths, &collection_id)?;
        let pos = vols
            .iter()
            .position(|v| v.id == child_id)
            .ok_or_else(|| "该分卷不属于此合集".to_string())?;
        let child = vols[pos].clone();
        if child.media_type != "comic" {
            return Err("目前仅支持删除漫画分卷".to_string());
        }
        (child, pos == 0)
    };

    if let Ok(mut cache) = state.comic_cache.lock() {
        cache.remove(&collection_id);
        cache.remove(&child.id);
    }

    let (recycled_files, recycled_sidecars) = match resolve_item_abs(&state.paths, &child) {
        Ok(abs) => recycle_comic_target(&abs)?,
        Err(_) => (0, 0),
    };

    let (updated_collection, collection_dissolved) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let col_opt =
            db::remove_volume_from_collection(&conn, &state.paths, &collection_id, &child.id)?;
        conn.execute("DELETE FROM items WHERE id = ?1", rusqlite::params![child.id])
            .map_err(|e| format!("删除分卷记录失败: {e}"))?;
        let dissolved = col_opt.is_none();
        let updated = if let Some(col) = col_opt {
            if was_first {
                let _ =
                    refresh_comic_cover_from_first_volume(&conn, &state.paths, &collection_id, false);
                db::get_item(&conn, &state.paths, &collection_id).ok()
            } else {
                Some(col)
            }
        } else {
            None
        };
        (updated, dissolved)
    };

    remove_item_covers(&state.paths, &child);

    let mut deleted_ids = vec![child.id];
    if collection_dissolved {
        deleted_ids.push(collection_id);
    }

    Ok(DeleteComicResult {
        deleted_ids,
        recycled_files,
        recycled_sidecars,
        updated_collection,
        collection_dissolved,
    })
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
                let child = cmd.spawn().map_err(|e| format!("启动游戏失败: {e}"))?;
                let watch_dir = if abs.is_dir() && abs.parent().is_some() {
                    Some(abs.clone())
                } else {
                    None
                };
                spawn_playtime_tracker(
                    &app,
                    item_id,
                    Some(child),
                    watch_dir,
                    cfg.write_sidecar,
                    true,
                );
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
    let (item, volume_pairs, folder_order) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let item = db::get_item(&conn, &state.paths, &item_id)?;
        db::record_open(&conn, &item_id)?;
        let pairs = if item.is_collection {
            let children = db::get_collection_volumes(&conn, &state.paths, &item.id)?;
            let mut out = Vec::with_capacity(children.len());
            for ch in children {
                if let Ok(abs) = resolve_item_abs(&state.paths, &ch) {
                    out.push((ch.title, abs));
                }
            }
            Some(out)
        } else {
            None
        };
        let order = if item.is_collection {
            Vec::new()
        } else {
            db::get_item_volume_order(&conn, &item.id).unwrap_or_default()
        };
        (item, pairs, order)
    };
    let mut cache = state.comic_cache.lock().map_err(|e| e.to_string())?;
    if let Some(pairs) = volume_pairs {
        return media::load_comic_collection_manifest(&item.id, &item.title, &pairs, &mut cache);
    }
    let abs = resolve_item_abs(&state.paths, &item)?;
    media::load_comic_manifest_with_order(&item.id, &item.title, &abs, &folder_order, &mut cache)
}

#[tauri::command]
pub fn merge_comic_collection(
    state: State<'_, AppState>,
    item_ids: Vec<String>,
    title: Option<String>,
) -> Result<Item, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let col = db::create_comic_collection(
        &conn,
        &state.paths,
        &item_ids,
        title.as_deref().unwrap_or(""),
    )?;
    state.invalidate_comic(&col.id);
    Ok(col)
}

#[tauri::command]
pub fn split_comic_collection(
    state: State<'_, AppState>,
    collection_id: String,
) -> Result<usize, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let restored = db::split_comic_collection(&conn, &collection_id)?;
    state.invalidate_comic(&collection_id);
    Ok(restored)
}

#[tauri::command]
pub fn get_comic_volumes(
    state: State<'_, AppState>,
    item_id: String,
) -> Result<Vec<Item>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::get_collection_volumes(&conn, &state.paths, &item_id)
}

#[tauri::command]
pub fn list_comic_folder_volumes(
    state: State<'_, AppState>,
    item_id: String,
) -> Result<Vec<String>, String> {
    let (item, custom_order) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let item = db::get_item(&conn, &state.paths, &item_id)?;
        let order = db::get_item_volume_order(&conn, &item_id).unwrap_or_default();
        (item, order)
    };
    let abs = resolve_item_abs(&state.paths, &item)?;
    let archives = scanner::find_folder_comic_archives(&abs);
    let mut names: Vec<String> = archives
        .into_iter()
        .map(|p| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Volume")
                .to_string()
        })
        .collect();
    media::apply_custom_volume_order(&mut names, &custom_order, |s| s.as_str());
    Ok(names)
}

fn refresh_comic_cover_from_first_volume(
    conn: &Connection,
    paths: &AppPaths,
    item_id: &str,
    force: bool,
) -> Result<bool, String> {
    let raw_backup = paths.covers_raw_dir.join(format!("{item_id}.webp"));
    if !force && raw_backup.is_file() {
        return Ok(false);
    }
    let item = db::get_item(conn, paths, item_id)?;
    if item.media_type != "comic" {
        return Ok(false);
    }

    let extracted = if item.is_collection {
        let first = db::get_collection_volumes(conn, paths, &item.id)?
            .into_iter()
            .next();
        if let Some(ch) = first {
            let abs = resolve_item_abs(paths, &ch).ok();
            let ch_order = db::get_item_volume_order(conn, &ch.id).unwrap_or_default();
            let from_src = abs.and_then(|p| {
                scanner::extract_cover_for_item_with_order(
                    &p,
                    "comic",
                    p.is_file(),
                    &item.id,
                    paths,
                    None,
                    &ch_order,
                )
            });
            from_src.or_else(|| {
                let src_rel = ch.cover_rel.as_deref()?;
                let src_path = paths.covers_dir.join(src_rel);
                if !src_path.is_file() {
                    return None;
                }
                let dst_rel = format!("{}.webp", item.id);
                let dst_path = paths.covers_dir.join(&dst_rel);
                fs::copy(&src_path, &dst_path)
                    .ok()
                    .map(|_| (dst_rel, ch.cover_crop_json.clone()))
            })
        } else {
            None
        }
    } else {
        let abs = resolve_item_abs(paths, &item)?;
        let order = db::get_item_volume_order(conn, &item.id).unwrap_or_default();
        scanner::extract_cover_for_item_with_order(
            &abs,
            "comic",
            abs.is_file(),
            &item.id,
            paths,
            None,
            &order,
        )
    };

    let Some((cover_rel, crop_json)) = extracted else {
        return Ok(false);
    };
    if force && raw_backup.exists() {
        let _ = fs::remove_file(&raw_backup);
    }
    db::update_item_cover_with_crop(conn, item_id, Some(&cover_rel), crop_json.as_deref())?;
    Ok(true)
}

#[tauri::command]
pub fn reorder_comic_folder_volumes(
    state: State<'_, AppState>,
    item_id: String,
    volume_names: Vec<String>,
) -> Result<Item, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let prev_order = db::get_item_volume_order(&conn, &item_id).unwrap_or_default();
    let item_before = db::get_item(&conn, &state.paths, &item_id)?;
    let prev_first = prev_order.first().cloned().or_else(|| {
        resolve_item_abs(&state.paths, &item_before)
            .ok()
            .and_then(|abs| {
                scanner::find_folder_comic_archives(&abs)
                    .first()
                    .and_then(|p| p.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string()))
            })
    });

    db::set_item_volume_order(&conn, &item_id, &volume_names)?;
    state.invalidate_comic(&item_id);

    let next_first = volume_names.first().cloned();
    if next_first != prev_first {
        let _ = refresh_comic_cover_from_first_volume(&conn, &state.paths, &item_id, false);
    }
    db::get_item(&conn, &state.paths, &item_id)
}

#[tauri::command]
pub fn reorder_collection_volumes(
    state: State<'_, AppState>,
    collection_id: String,
    child_ids: Vec<String>,
) -> Result<Item, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let prev_first = db::get_collection_volumes(&conn, &state.paths, &collection_id)?
        .into_iter()
        .next()
        .map(|v| v.id);

    db::reorder_collection_volumes(&conn, &collection_id, &child_ids)?;
    state.invalidate_comic(&collection_id);

    let next_first = db::get_collection_volumes(&conn, &state.paths, &collection_id)?
        .into_iter()
        .next()
        .map(|v| v.id);
    if next_first != prev_first {
        let _ = refresh_comic_cover_from_first_volume(&conn, &state.paths, &collection_id, false);
    }
    db::get_item(&conn, &state.paths, &collection_id)
}

#[tauri::command]
pub fn append_comic_volumes_to_collection(
    state: State<'_, AppState>,
    collection_id: String,
    item_ids: Vec<String>,
) -> Result<Item, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let updated =
        db::append_comic_volumes_to_collection(&conn, &state.paths, &collection_id, &item_ids)?;
    state.invalidate_comic(&collection_id);
    Ok(updated)
}

#[tauri::command]
pub fn remove_volume_from_collection(
    state: State<'_, AppState>,
    collection_id: String,
    child_id: String,
) -> Result<Option<Item>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let prev_first = db::get_collection_volumes(&conn, &state.paths, &collection_id)?
        .into_iter()
        .next()
        .map(|v| v.id);
    let result =
        db::remove_volume_from_collection(&conn, &state.paths, &collection_id, &child_id)?;
    state.invalidate_comic(&collection_id);
    if result.is_some() && prev_first.as_deref() == Some(child_id.as_str()) {
        let _ = refresh_comic_cover_from_first_volume(&conn, &state.paths, &collection_id, false);
        return db::get_item(&conn, &state.paths, &collection_id).map(Some);
    }
    Ok(result)
}

#[tauri::command]
pub fn preview_comic_volume_groups(
    state: State<'_, AppState>,
) -> Result<Vec<ComicVolumeGroupProposal>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let items = db::query_items(
        &conn,
        &state.paths,
        &ItemQuery {
            media_type: Some("comic".to_string()),
            sort_by: Some("title_asc".to_string()),
            limit: Some(5000),
            ..Default::default()
        },
    )?;
    let mut collection_children = std::collections::HashMap::new();
    for it in &items {
        if it.is_collection {
            if let Ok(vols) = db::get_collection_volumes(&conn, &state.paths, &it.id) {
                collection_children.insert(it.id.clone(), vols);
            }
        }
    }
    Ok(scanner::suggest_comic_volume_groups(
        &items,
        &collection_children,
    ))
}

#[tauri::command]
pub fn apply_comic_volume_groups(
    state: State<'_, AppState>,
    entries: Vec<ComicVolumeGroupApplyEntry>,
) -> Result<usize, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let mut applied = 0usize;
    let mut cache = state.comic_cache.lock().ok();
    for entry in entries {
        if entry.item_ids.is_empty() {
            continue;
        }
        let target_id = if let Some(col_id) = entry.existing_collection_id.as_deref() {
            let updated = db::append_comic_volumes_to_collection(
                &conn,
                &state.paths,
                col_id,
                &entry.item_ids,
            )?;
            if let Some(c) = cache.as_mut() {
                c.entries.remove(&updated.id);
            }
            updated.id
        } else {
            if entry.item_ids.len() < 2 {
                continue;
            }
            let created = db::create_comic_collection(
                &conn,
                &state.paths,
                &entry.item_ids,
                &entry.title,
            )?;
            if let Some(c) = cache.as_mut() {
                c.entries.remove(&created.id);
            }
            created.id
        };
        if let Some(author) = entry
            .author_tag
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let _ = db::batch_update_item_tags(
                &conn,
                &[target_id],
                &format!("circle:{author}"),
                "add",
            );
        }
        applied += 1;
    }
    Ok(applied)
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
    if item.media_type == "comic" {
        if !refresh_comic_cover_from_first_volume(&conn, &state.paths, &item_id, true)? {
            return Err("未能从分卷目录的第 1 卷提取到封面图".to_string());
        }
        return db::get_item(&conn, &state.paths, &item_id);
    }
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

fn resolve_raw_cover_source(
    conn: &Connection,
    paths: &AppPaths,
    item: &Item,
) -> (Option<PathBuf>, bool) {
    let raw_backup = paths.covers_raw_dir.join(format!("{}.webp", item.id));
    if raw_backup.is_file() {
        return (Some(raw_backup), true);
    }
    if item.media_type == "comic" {
        let target_item = if item.is_collection {
            db::get_collection_volumes(conn, paths, &item.id)
                .ok()
                .and_then(|v| v.into_iter().next())
        } else {
            Some(item.clone())
        };
        if let Some(t) = target_item {
            if let Ok(abs) = resolve_item_abs(paths, &t) {
                if abs.is_dir() {
                    let archives = scanner::find_folder_comic_archives(&abs);
                    if archives.len() < 2 {
                        if let Some(folder_img) = scanner::find_folder_cover(&abs) {
                            return (Some(folder_img), true);
                        }
                    }
                }
            }
        }
    } else if let Ok(abs) = resolve_item_abs(paths, item) {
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

fn load_raw_cover_image(
    conn: &Connection,
    paths: &AppPaths,
    item: &Item,
) -> Result<image::DynamicImage, String> {
    let raw_backup = paths.covers_raw_dir.join(format!("{}.webp", item.id));
    if raw_backup.is_file() {
        let bytes = fs::read(&raw_backup).map_err(|e| format!("读取原图失败: {e}"))?;
        return image::load_from_memory(&bytes).map_err(|e| format!("解码原图失败: {e}"));
    }

    if item.media_type == "comic" {
        let target = if item.is_collection {
            db::get_collection_volumes(conn, paths, &item.id)?
                .into_iter()
                .next()
                .unwrap_or_else(|| item.clone())
        } else {
            item.clone()
        };
        if let Ok(abs) = resolve_item_abs(paths, &target) {
            if abs.is_file() {
                if let Some(bytes) = scanner::extract_zip_first_image(&abs) {
                    return image::load_from_memory(&bytes)
                        .map_err(|e| format!("解码压缩包封面失败: {e}"));
                }
            } else {
                let mut archives = scanner::find_folder_comic_archives(&abs);
                if archives.len() >= 2 {
                    let order = db::get_item_volume_order(conn, &target.id).unwrap_or_default();
                    media::apply_custom_volume_order(&mut archives, &order, |p| {
                        p.file_stem().and_then(|s| s.to_str()).unwrap_or("")
                    });
                }
                if let Some(first_arc) = archives.first() {
                    if let Some(bytes) = scanner::extract_zip_first_image(first_arc) {
                        return image::load_from_memory(&bytes)
                            .map_err(|e| format!("解码压缩包封面失败: {e}"));
                    }
                }
            }
        }
    }

    let (source_path, _) = resolve_raw_cover_source(conn, paths, item);
    if let Some(p) = source_path {
        let bytes = fs::read(&p).map_err(|e| format!("读取原图失败: {e}"))?;
        return image::load_from_memory(&bytes).map_err(|e| format!("解码原图失败: {e}"));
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
    let (source_path, has_raw_source) = resolve_raw_cover_source(&conn, &state.paths, &item);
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
    let raw_img = load_raw_cover_image(&conn, &state.paths, &item)?;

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
    let raw_img = load_raw_cover_image(&conn, &state.paths, &item)?;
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
pub fn preview_title_cleanup(
    state: State<'_, AppState>,
    media_type: Option<String>,
) -> Result<Vec<CleanupProposal>, String> {
    let mt = match media_type.as_deref() {
        Some("comic") => "comic",
        _ => "game",
    };
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let items = db::query_items(
        &conn,
        &state.paths,
        &ItemQuery {
            media_type: Some(mt.to_string()),
            sort_by: Some("title_asc".to_string()),
            limit: Some(5000),
            ..Default::default()
        },
    )?;
    let mut proposals: Vec<CleanupProposal> = items
        .iter()
        .filter_map(|it| {
            if mt == "comic" {
                if let Some(p) = scanner::analyze_comic_title_cleanup(it) {
                    return Some(p);
                }
                // 对已有合集卡片或子卷文件夹，若本身尚无作者 Tag，则尝试从子卷名/压缩包名中提取作者 Tag
                let has_circle = it.tags.iter().any(|t| t.namespace == "circle");
                if !has_circle {
                    let detected_author = if it.is_collection {
                        db::get_collection_volumes(&conn, &state.paths, &it.id)
                            .ok()
                            .and_then(|vols| {
                                vols.iter().find_map(|v| {
                                    v.tags
                                        .iter()
                                        .find(|t| t.namespace == "circle")
                                        .map(|t| t.name.clone())
                                        .or_else(|| {
                                            scanner::parse_comic_title_and_author(&v.title).1
                                        })
                                        .or_else(|| {
                                            let stem = Path::new(&v.rel_path)
                                                .file_stem()
                                                .and_then(|s| s.to_str())
                                                .unwrap_or(&v.rel_path);
                                            scanner::parse_comic_title_and_author(stem).1
                                        })
                                })
                            })
                    } else if !it.is_archive {
                        resolve_item_abs(&state.paths, it).ok().and_then(|abs| {
                            scanner::find_folder_comic_archives(&abs)
                                .into_iter()
                                .find_map(|p| {
                                    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                                    scanner::parse_comic_title_and_author(stem).1
                                })
                        })
                    } else {
                        None
                    };
                    if let Some(author) = detected_author {
                        return Some(CleanupProposal {
                            item_id: it.id.clone(),
                            current_title: it.title.clone(),
                            rel_path: it.rel_path.clone(),
                            proposed_title: it.title.clone(),
                            proposed_review: None,
                            existing_summary: it.summary.clone().filter(|s| !s.trim().is_empty()),
                            proposed_circle_tag: Some(author),
                            reason: "从分卷补全作者 Tag".to_string(),
                        });
                    }
                }
                None
            } else {
                scanner::analyze_title_cleanup(it)
            }
        })
        .collect();
    // 含评价拆分或缺失社团/作者的排在最前面，方便用户一眼核对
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

#[tauri::command]
pub fn get_backup_info(state: State<'_, AppState>) -> Result<BackupInfo, String> {
    db::get_backup_info(&state.paths)
}

#[tauri::command]
pub fn create_manual_backup(state: State<'_, AppState>) -> Result<BackupInfo, String> {
    let _conn = state.conn.lock().map_err(|e| e.to_string())?;
    let _ = db::backup_snapshot(&state.paths, "manual", 10)?;
    db::get_backup_info(&state.paths)
}

#[tauri::command]
pub fn open_backups_folder(state: State<'_, AppState>) -> Result<(), String> {
    let dir = &state.paths.backups_dir;
    fs::create_dir_all(dir).map_err(|e| format!("创建备份目录失败: {e}"))?;
    Command::new("explorer")
        .arg(dir)
        .spawn()
        .map_err(|e| format!("打开备份目录失败: {e}"))?;
    Ok(())
}

#[tauri::command]
pub fn list_missing_items(state: State<'_, AppState>) -> Result<Vec<MissingItemSummary>, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::list_missing_items(&conn)
}

#[tauri::command]
pub fn cleanup_missing_items(
    state: State<'_, AppState>,
    item_ids: Option<Vec<String>>,
) -> Result<usize, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    let _ = db::backup_snapshot(&state.paths, "before_cleanup_missing", 10);
    db::cleanup_missing_items(&conn, item_ids.as_deref())
}

#[tauri::command]
pub fn get_library_stats(state: State<'_, AppState>) -> Result<LibraryStats, String> {
    let conn = state.conn.lock().map_err(|e| e.to_string())?;
    db::get_library_stats(&conn, &state.paths)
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
        let tag_a = db::create_tag(&conn, "game", "circle:OldCircle").unwrap();
        let _tag_b = db::create_tag(&conn, "game", "纯爱").unwrap();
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

    #[test]
    fn test_collect_sidecar_candidates() {
        let zip_path = Path::new(r"F:\漫画\test.zip");
        let file_sc = collect_sidecar_candidates(zip_path, true, true);
        assert_eq!(
            file_sc,
            vec![PathBuf::from(r"F:\漫画\.driveshelf-test.zip.json")]
        );

        let dir_path = Path::new(r"F:\漫画\TestFolder");
        assert!(collect_sidecar_candidates(dir_path, true, false).is_empty());

        let missing_sc = collect_sidecar_candidates(zip_path, false, false);
        assert_eq!(missing_sc.len(), 2);
        assert_eq!(
            missing_sc[0],
            PathBuf::from(r"F:\漫画\.driveshelf-test.zip.json")
        );
        assert_eq!(missing_sc[1], PathBuf::from(r"F:\漫画\test.zip\.driveshelf.json"));
    }

    #[cfg(windows)]
    #[test]
    fn test_recycle_bin_path_encoding() {
        let p = Path::new(r"\\?\F:\漫画\[作者] 测试.zip");
        let normalized = recycle_bin::normalize_for_shell(p);
        assert_eq!(normalized, PathBuf::from(r"F:\漫画\[作者] 测试.zip"));
        let wide = recycle_bin::encode_double_null_utf16(p);
        assert!(wide.len() >= 2);
        assert_eq!(wide[wide.len() - 1], 0);
        assert_eq!(wide[wide.len() - 2], 0);
        assert_ne!(wide[wide.len() - 3], 0);
    }
}
