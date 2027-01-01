pub mod commands;
pub mod cover_crop;
pub mod db;
pub mod media;
pub mod models;
pub mod novel;
pub mod portable;
pub mod scanner;

use commands::AppState;
use media::{ComicCache, ComicPagePool};
use novel::NovelCache;
use std::sync::Mutex;
use tauri::http::{header, Response, StatusCode};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WindowEvent};

fn allowed_origin(origin: Option<&str>) -> Option<&str> {
    let raw = origin?.trim();
    match raw {
        "http://tauri.localhost"
        | "https://tauri.localhost"
        | "http://localhost:1420"
        | "http://127.0.0.1:1420" => Some(raw),
        _ => None,
    }
}

fn serve_comic_page(state: &AppState, path: &str, origin: Option<&str>) -> Response<Vec<u8>> {
    let trimmed = path.trim_start_matches('/');
    let mut parts = trimmed.split('/');
    let Some(item_id) = parts.next().filter(|s| !s.is_empty()) else {
        return text_resp(StatusCode::BAD_REQUEST, "missing item_id");
    };
    let Some(page_idx) = parts.next().and_then(|s| s.parse::<usize>().ok()) else {
        return text_resp(StatusCode::BAD_REQUEST, "invalid page_index");
    };

    // 优先命中内存缓存；若缓存缺失则自动从 DB 重建
    let cached_src = {
        let mut cache = match state.comic_cache.lock() {
            Ok(c) => c,
            Err(_) => return text_resp(StatusCode::INTERNAL_SERVER_ERROR, "cache lock failed"),
        };
        if !cache.entries.contains_key(item_id) {
            let loaded = match state.conn.lock().ok() {
                Some(conn) => match db::get_item(&conn, &state.paths, item_id).ok() {
                    Some(i) if i.is_collection => {
                        let children = db::get_collection_volumes(&conn, &state.paths, &i.id)
                            .unwrap_or_default();
                        let pairs: Vec<(String, std::path::PathBuf)> = children
                            .into_iter()
                            .filter_map(|ch| {
                                commands::resolve_item_abs(&state.paths, &ch)
                                    .ok()
                                    .map(|abs| (ch.title, abs))
                            })
                            .collect();
                        Some((i, Some(pairs), Vec::new()))
                    }
                    Some(i) => {
                        let order = db::get_item_volume_order(&conn, &i.id).unwrap_or_default();
                        Some((i, None, order))
                    }
                    None => None,
                },
                None => None,
            };
            let Some((item, pairs_opt, folder_order)) = loaded else {
                return text_resp(StatusCode::NOT_FOUND, "item not found");
            };
            if let Some(pairs) = pairs_opt {
                let _ = media::load_comic_collection_manifest(
                    &item.id,
                    &item.title,
                    &pairs,
                    &mut cache,
                );
            } else if let Ok(abs) = commands::resolve_item_abs(&state.paths, &item) {
                let _ = media::load_comic_manifest_with_order(
                    &item.id,
                    &item.title,
                    &abs,
                    &folder_order,
                    &mut cache,
                );
            }
        }
        cache.get(item_id).cloned()
    };

    let Some(src) = cached_src else {
        return text_resp(StatusCode::NOT_FOUND, "comic not loaded");
    };

    let page_result = {
        match state.comic_page_pool.lock() {
            Ok(mut pool) => pool.read_page(item_id, &src, page_idx),
            Err(_) => media::read_comic_page(&src, page_idx),
        }
    };

    match page_result {
        Ok((bytes, mime)) => {
            let mut builder = Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime)
                .header(header::CACHE_CONTROL, "private, max-age=86400, immutable");
            if let Some(allowed) = allowed_origin(origin) {
                builder = builder.header(header::ACCESS_CONTROL_ALLOW_ORIGIN, allowed);
            }
            builder
                .body(bytes)
                .unwrap_or_else(|_| text_resp(StatusCode::INTERNAL_SERVER_ERROR, "response build error"))
        }
        Err(msg) => text_resp(StatusCode::NOT_FOUND, &msg),
    }
}

fn text_resp(status: StatusCode, msg: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(msg.as_bytes().to_vec())
        .unwrap()
}

fn run_bootstrap_if_requested(paths: &portable::AppPaths, conn: &rusqlite::Connection) -> bool {
    let args: Vec<String> = std::env::args().collect();
    if !args.iter().any(|a| a == "--bootstrap") {
        return false;
    }
    let cfg: models::AppConfig = std::fs::read_to_string(&paths.config_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let ffmpeg = media::resolve_ffmpeg(&cfg.ffmpeg_path, &paths.tools_dir);
    let mut log_lines: Vec<String> = Vec::new();

    for arg in args.iter().skip(1) {
        if arg == "--bootstrap" {
            continue;
        }
        let parts: Vec<&str> = arg.splitn(3, '=').collect();
        if parts.len() != 3 {
            continue;
        }
        let (name, media_type, abs_str) = (parts[0], parts[1], parts[2]);
        let p = std::path::Path::new(abs_str);
        if !p.exists() {
            log_lines.push(format!("SKIP missing: {abs_str}"));
            continue;
        }
        match portable::split_drive_and_rel(p) {
            Ok((dl, vs, rel)) => {
                let existing = db::list_libraries(conn).unwrap_or_default();
                let already = existing
                    .iter()
                    .find(|l| l.rel_root == rel && l.volume_serial == vs);
                if already.is_none() {
                    match db::add_library(
                        conn,
                        name,
                        media_type,
                        dl.as_deref(),
                        vs.as_deref(),
                        &rel,
                        "auto",
                    ) {
                        Ok(l) => log_lines.push(format!(
                            "ADDED lib={} type={} drive={:?} serial={:?} rel={}",
                            l.name, l.media_type, l.drive_letter, l.volume_serial, l.rel_root
                        )),
                        Err(e) => log_lines.push(format!("ERR add {name}: {e}")),
                    }
                }
            }
            Err(e) => log_lines.push(format!("ERR path {abs_str}: {e}")),
        }
    }

    if let Ok(libs) = db::list_libraries(conn) {
        for lib in libs.into_iter().filter(|l| l.enabled) {
            match scanner::scan_library(conn, paths, &lib, cfg.write_sidecar, ffmpeg.as_deref()) {
                Ok(r) => log_lines.push(format!(
                    "SCANNED {}: added={} updated={} recovered={} unchanged={} missing={} errs={}",
                    r.library_name,
                    r.added,
                    r.updated,
                    r.recovered,
                    r.unchanged,
                    r.marked_missing,
                    r.errors.len()
                )),
                Err(e) => log_lines.push(format!("ERR scan {}: {e}", lib.name)),
            }
        }
    }

    let _ = std::fs::write(paths.data_dir.join("bootstrap.log"), log_lines.join("\n"));
    true
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let paths = portable::AppPaths::resolve().expect("无法初始化便携路径");

    if std::env::args().any(|a| a == "--bootstrap") {
        let _ = db::backup_db(&paths, 7);
        let conn = db::open_db(&paths.db_path).expect("无法打开 SQLite 数据库");
        run_bootstrap_if_requested(&paths, &conn);
        return;
    }

    tauri::Builder::default()
        // 单实例插件必须最先注册：二次启动时仅唤醒已有主窗口并立即退出，不重复备份或打开数据库
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let _ = db::backup_db(&paths, 7);
            let conn = db::open_db(&paths.db_path).expect("无法打开 SQLite 数据库");
            app.manage(AppState {
                paths,
                conn: Mutex::new(conn),
                comic_cache: Mutex::new(ComicCache::default()),
                comic_page_pool: Mutex::new(ComicPagePool::default()),
                novel_cache: Mutex::new(NovelCache::default()),
            });
            commands::reattach_running_games(app.handle().clone());

            let show_item = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出 DriveShelf", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &quit_item])?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("DriveShelf")
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show_main_window(app),
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _ = tray_builder.build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    let state = window.app_handle().state::<AppState>();
                    let close_to_tray = std::fs::read_to_string(&state.paths.config_path)
                        .ok()
                        .and_then(|s| serde_json::from_str::<models::AppConfig>(&s).ok())
                        .map(|c| c.close_to_tray)
                        .unwrap_or(false);
                    if close_to_tray {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
        })
        .register_asynchronous_uri_scheme_protocol("comic", |ctx, request, responder| {
            let app_handle = ctx.app_handle().clone();
            let path = request.uri().path().to_string();
            let origin = request
                .headers()
                .get(header::ORIGIN)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            tauri::async_runtime::spawn_blocking(move || {
                let state = app_handle.state::<AppState>();
                let resp = serve_comic_page(&state, &path, origin.as_deref());
                responder.respond(resp);
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_env_info,
            commands::get_config,
            commands::save_config,
            commands::list_libraries,
            commands::add_library,
            commands::remove_library,
            commands::scan_library,
            commands::scan_all_libraries,
            commands::query_items,
            commands::list_tags,
            commands::create_tag,
            commands::rename_tag,
            commands::merge_tags,
            commands::delete_tag,
            commands::reorder_tags,
            commands::reorder_items,
            commands::batch_update_item_tags,
            commands::toggle_item_tag,
            commands::set_item_rating,
            commands::set_item_cleared,
            commands::update_item,
            commands::open_item_folder,
            commands::delete_comic_item,
            commands::delete_comic_volume,
            commands::launch_item,
            commands::get_running_games,
            commands::list_game_executables,
            commands::get_comic_pages,
            commands::merge_comic_collection,
            commands::split_comic_collection,
            commands::get_comic_volumes,
            commands::list_comic_folder_volumes,
            commands::reorder_comic_folder_volumes,
            commands::reorder_collection_volumes,
            commands::append_comic_volumes_to_collection,
            commands::remove_volume_from_collection,
            commands::preview_comic_volume_groups,
            commands::apply_comic_volume_groups,
            commands::get_audio_tracks,
            commands::open_novel,
            commands::get_novel_chapter,
            commands::search_novel_text,
            commands::get_video_episodes,
            commands::play_video_episode,
            commands::save_item_progress,
            commands::regenerate_cover,
            commands::set_item_cover_from_file,
            commands::set_item_cover_from_bytes,
            commands::get_cover_source_info,
            commands::apply_cover_crop,
            commands::auto_crop_cover,
            commands::preview_title_cleanup,
            commands::apply_title_cleanup,
            commands::open_external_file,
            commands::get_backup_info,
            commands::create_manual_backup,
            commands::open_backups_folder,
            commands::list_missing_items,
            commands::cleanup_missing_items,
            commands::get_library_stats,
        ])
        .run(tauri::generate_context!())
        .expect("启动 DriveShelf 失败");
}
