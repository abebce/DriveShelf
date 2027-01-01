use driveshelf_lib::commands;
use driveshelf_lib::db;
use driveshelf_lib::media;
use driveshelf_lib::models::{AppConfig, ItemQuery, ItemUpdate};
use driveshelf_lib::portable::AppPaths;
use driveshelf_lib::scanner;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

struct McpServer {
    paths: AppPaths,
    conn: Connection,
    backed_up: bool,
}

impl McpServer {
    fn new(paths: AppPaths) -> Result<Self, String> {
        let conn = db::open_db(&paths.db_path)?;
        Ok(Self {
            paths,
            conn,
            backed_up: false,
        })
    }

    fn ensure_backup_once(&mut self) {
        if !self.backed_up {
            if let Err(e) = db::backup_snapshot(&self.paths, "mcp", 10) {
                eprintln!("[driveshelf-mcp] backup warning: {e}");
            }
            self.backed_up = true;
        }
    }

    fn write_sidecar_enabled(&self) -> bool {
        fs::read_to_string(&self.paths.config_path)
            .ok()
            .and_then(|s| serde_json::from_str::<AppConfig>(&s).ok())
            .map(|c| c.write_sidecar)
            .unwrap_or(true)
    }

    fn handle_message(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

        // Notifications carry no id and expect no response.
        id.as_ref()?;

        let response = match method {
            "initialize" => {
                let requested = params
                    .get("protocolVersion")
                    .and_then(|v| v.as_str())
                    .unwrap_or("2024-11-05");
                let negotiated = match requested {
                    "2025-03-26" | "2024-11-05" => requested,
                    _ => "2024-11-05",
                };
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "protocolVersion": negotiated,
                        "capabilities": {
                            "tools": {}
                        },
                        "serverInfo": {
                            "name": "driveshelf-mcp",
                            "version": "0.1.0"
                        }
                    }
                })
            }
            "ping" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {}
            }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": tool_definitions()
                }
            }),
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                match self.call_tool(name, &args) {
                    Ok(val) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{
                                "type": "text",
                                "text": serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string())
                            }],
                            "isError": false
                        }
                    }),
                    Err(err_msg) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{
                                "type": "text",
                                "text": err_msg
                            }],
                            "isError": true
                        }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32601,
                    "message": format!("Method not found: {method}")
                }
            }),
        };

        Some(response)
    }

    fn call_tool(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "driveshelf_overview" => self.tool_overview(),
            "driveshelf_list_items" => self.tool_list_items(args),
            "driveshelf_list_tags" => self.tool_list_tags(args),
            "driveshelf_get_collection_volumes" => self.tool_get_collection_volumes(args),
            "driveshelf_preview_volume_groups" => self.tool_preview_volume_groups(),
            "driveshelf_batch_tag" => self.tool_batch_tag(args),
            "driveshelf_update_item" => self.tool_update_item(args),
            "driveshelf_manage_tag" => self.tool_manage_tag(args),
            "driveshelf_comic_volumes" => self.tool_comic_volumes(args),
            "driveshelf_refresh_library" => self.tool_refresh_library(args),
            _ => Err(format!("未知工具: {name}")),
        }
    }

    fn tool_overview(&self) -> Result<Value, String> {
        let libs = db::list_libraries(&self.conn)?;
        let tags = db::list_tags(&self.conn, None)?;
        let mut by_type = json!({});

        for mt in ["game", "comic", "novel", "video", "audio"] {
            let items = db::query_items(
                &self.conn,
                &self.paths,
                &ItemQuery {
                    media_type: Some(mt.to_string()),
                    limit: Some(5000),
                    ..Default::default()
                },
            )?;
            let total = items.len();
            let untagged = items.iter().filter(|i| i.tags.is_empty()).count();
            let rated = items.iter().filter(|i| i.rating.unwrap_or(0.0) > 0.0).count();
            let cleared = items.iter().filter(|i| i.is_cleared).count();
            let collections = items
                .iter()
                .filter(|i| i.is_collection || i.volume_count > 1)
                .count();
            by_type[mt] = json!({
                "total": total,
                "untagged": untagged,
                "rated": rated,
                "cleared": cleared,
                "multi_volume": collections,
            });
        }

        let circle_cnt = tags.iter().filter(|t| t.namespace == "circle").count();
        let series_cnt = tags.iter().filter(|t| t.namespace == "series").count();
        let tag_cnt = tags.iter().filter(|t| t.namespace == "tag").count();

        Ok(json!({
            "db_path": self.paths.db_path.to_string_lossy(),
            "libraries": libs.iter().map(|l| json!({
                "id": l.id,
                "name": l.name,
                "media_type": l.media_type,
                "rel_root": l.rel_root,
                "item_count": l.item_count,
                "enabled": l.enabled,
            })).collect::<Vec<_>>(),
            "counts": by_type,
            "tags_summary": {
                "circle": circle_cnt,
                "series": series_cnt,
                "tag": tag_cnt,
                "total": tags.len(),
            }
        }))
    }

    fn tool_list_items(&self, args: &Value) -> Result<Value, String> {
        let media_type = opt_str(args, "media_type");
        let search = opt_str(args, "search");
        let rating_filter = opt_str(args, "rating_filter");
        let untagged_only = args.get("untagged_only").and_then(|v| v.as_bool());
        let is_cleared_filter = args.get("is_cleared").and_then(|v| v.as_bool());
        let is_collection_filter = args.get("is_collection").and_then(|v| v.as_bool());
        let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(200).clamp(1, 2000);
        let offset = args.get("offset").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
        let tag_filters = opt_str_vec(args, "tag_filters");

        let mut items = db::query_items(
            &self.conn,
            &self.paths,
            &ItemQuery {
                media_type,
                search,
                tag_filters,
                rating_filter,
                untagged_only,
                sort_by: opt_str(args, "sort_by").or_else(|| Some("title_asc".to_string())),
                limit: Some(5000),
                ..Default::default()
            },
        )?;

        if let Some(want) = is_cleared_filter {
            items.retain(|i| i.is_cleared == want);
        }
        if let Some(want) = is_collection_filter {
            items.retain(|i| i.is_collection == want);
        }
        let total_matched = items.len();
        let slice: Vec<Value> = items
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .map(|i| {
                json!({
                    "id": i.id,
                    "media_type": i.media_type,
                    "category": i.category,
                    "title": i.title,
                    "rel_path": i.rel_path,
                    "external_code": i.external_code,
                    "rating": i.rating,
                    "is_cleared": i.is_cleared,
                    "play_time_sec": i.play_time_sec,
                    "is_collection": i.is_collection,
                    "volume_count": i.volume_count,
                    "summary": i.summary,
                    "tags": i.tags.iter().map(|t| {
                        if t.namespace == "tag" { t.name.clone() } else { format!("{}:{}", t.namespace, t.name) }
                    }).collect::<Vec<_>>(),
                })
            })
            .collect();

        Ok(json!({
            "total_matched": total_matched,
            "returned": slice.len(),
            "offset": offset,
            "items": slice,
        }))
    }

    fn tool_list_tags(&self, args: &Value) -> Result<Value, String> {
        let mt = opt_str(args, "media_type");
        let tags = db::list_tags(&self.conn, mt.as_deref())?;
        let mut circles = Vec::new();
        let mut series = Vec::new();
        let mut normal = Vec::new();
        for t in tags {
            let entry = json!({ "id": t.id, "media_type": t.media_type, "name": t.name, "count": t.count });
            match t.namespace.as_str() {
                "circle" => circles.push(entry),
                "series" => series.push(entry),
                _ => normal.push(entry),
            }
        }
        Ok(json!({
            "circle": circles,
            "series": series,
            "tag": normal,
        }))
    }

    fn tool_get_collection_volumes(&self, args: &Value) -> Result<Value, String> {
        let item_id = req_str(args, "item_id")?;
        let item = db::get_item(&self.conn, &self.paths, &item_id)?;
        if item.is_collection {
            let vols = db::get_collection_volumes(&self.conn, &self.paths, &item.id)?;
            let locked = db::is_volume_order_locked(&self.conn, &item.id).unwrap_or(false);
            Ok(json!({
                "collection_id": item.id,
                "title": item.title,
                "kind": "collection",
                "order_locked": locked,
                "volumes": vols.iter().enumerate().map(|(idx, v)| json!({
                    "index": idx,
                    "id": v.id,
                    "title": v.title,
                    "rel_path": v.rel_path,
                })).collect::<Vec<_>>()
            }))
        } else {
            let abs = commands::resolve_item_abs(&self.paths, &item)?;
            let order = db::get_item_volume_order(&self.conn, &item.id).unwrap_or_default();
            let locked = db::is_volume_order_locked(&self.conn, &item.id).unwrap_or(false);
            let mut names: Vec<String> = scanner::find_folder_comic_archives(&abs)
                .into_iter()
                .map(|p| {
                    p.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Volume")
                        .to_string()
                })
                .collect();
            media::apply_custom_volume_order(&mut names, &order, |s| s.as_str());
            Ok(json!({
                "item_id": item.id,
                "title": item.title,
                "kind": "folder",
                "order_locked": locked,
                "volumes": names.iter().enumerate().map(|(idx, n)| json!({
                    "index": idx,
                    "name": n,
                })).collect::<Vec<_>>()
            }))
        }
    }

    fn tool_preview_volume_groups(&self) -> Result<Value, String> {
        let items = db::query_items(
            &self.conn,
            &self.paths,
            &ItemQuery {
                media_type: Some("comic".to_string()),
                sort_by: Some("title_asc".to_string()),
                limit: Some(5000),
                ..Default::default()
            },
        )?;
        let mut collection_children = HashMap::new();
        for it in &items {
            if it.is_collection {
                if let Ok(vols) = db::get_collection_volumes(&self.conn, &self.paths, &it.id) {
                    collection_children.insert(it.id.clone(), vols);
                }
            }
        }
        let groups = scanner::suggest_comic_volume_groups(&items, &collection_children);
        Ok(json!({
            "count": groups.len(),
            "groups": groups,
        }))
    }

    fn tool_batch_tag(&mut self, args: &Value) -> Result<Value, String> {
        self.ensure_backup_once();
        let item_ids = opt_str_vec(args, "item_ids");
        if item_ids.is_empty() {
            return Err("item_ids 不能为空".to_string());
        }
        let raw_tag = req_str(args, "tag")?;
        let mode = opt_str(args, "mode").unwrap_or_else(|| "add".to_string());
        let updated_ids = db::batch_update_item_tags(&self.conn, &item_ids, &raw_tag, &mode)?;
        if self.write_sidecar_enabled() {
            commands::sync_items_sidecar(&self.conn, &self.paths, &updated_ids);
        }
        Ok(json!({
            "mode": mode,
            "tag": raw_tag,
            "updated_count": updated_ids.len(),
            "updated_ids": updated_ids,
        }))
    }

    fn tool_update_item(&mut self, args: &Value) -> Result<Value, String> {
        self.ensure_backup_once();
        let item_id = req_str(args, "item_id")?;
        let upd = ItemUpdate {
            title: opt_str(args, "title"),
            category: opt_str(args, "category"),
            external_code: opt_str(args, "external_code"),
            release_date: opt_str(args, "release_date"),
            rating: args.get("rating").and_then(|v| v.as_f64()),
            summary: opt_str(args, "summary"),
            launch_target: None,
            launch_args: None,
            play_time_sec: None,
            tags: args.get("tags").and_then(|v| {
                v.as_array().map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
            }),
        };
        let mut item = db::update_item(&self.conn, &self.paths, &item_id, &upd)?;
        if let Some(cleared) = args.get("is_cleared").and_then(|v| v.as_bool()) {
            item = db::set_item_cleared(&self.conn, &self.paths, &item_id, cleared)?;
        }
        if self.write_sidecar_enabled() {
            commands::sync_item_sidecar(&self.paths, &item);
        }
        Ok(json!({
            "id": item.id,
            "title": item.title,
            "rating": item.rating,
            "is_cleared": item.is_cleared,
            "category": item.category,
            "summary": item.summary,
            "tags": item.tags.iter().map(|t| {
                if t.namespace == "tag" { t.name.clone() } else { format!("{}:{}", t.namespace, t.name) }
            }).collect::<Vec<_>>(),
        }))
    }

    fn tool_manage_tag(&mut self, args: &Value) -> Result<Value, String> {
        self.ensure_backup_once();
        let action = req_str(args, "action")?;
        let sync_sc = self.write_sidecar_enabled();
        match action.as_str() {
            "create" => {
                let raw = req_str(args, "tag")?;
                let mt = opt_str(args, "media_type").unwrap_or_else(|| "game".to_string());
                let created = db::create_tag(&self.conn, &mt, &raw)?;
                Ok(json!({ "action": "create", "tag": created }))
            }
            "rename" => {
                let tag_id = req_i64(args, "tag_id")?;
                let new_name = req_str(args, "new_name")?;
                let (tag, affected) = db::rename_tag(&self.conn, tag_id, &new_name)?;
                if sync_sc {
                    commands::sync_items_sidecar(&self.conn, &self.paths, &affected);
                }
                Ok(json!({ "action": "rename", "tag": tag, "affected_count": affected.len() }))
            }
            "merge" => {
                let src = req_i64(args, "source_tag_id")?;
                let dst = req_i64(args, "target_tag_id")?;
                let (tag, affected) = db::merge_tags(&self.conn, src, dst)?;
                if sync_sc {
                    commands::sync_items_sidecar(&self.conn, &self.paths, &affected);
                }
                Ok(json!({ "action": "merge", "tag": tag, "affected_count": affected.len() }))
            }
            "delete" => {
                let tag_id = req_i64(args, "tag_id")?;
                let affected = db::delete_tag(&self.conn, tag_id)?;
                if sync_sc {
                    commands::sync_items_sidecar(&self.conn, &self.paths, &affected);
                }
                Ok(json!({ "action": "delete", "affected_count": affected.len() }))
            }
            other => Err(format!("不支持的 action: {other}（可选 create/rename/merge/delete）")),
        }
    }

    fn tool_comic_volumes(&mut self, args: &Value) -> Result<Value, String> {
        self.ensure_backup_once();
        let action = req_str(args, "action")?;
        match action.as_str() {
            "merge" => {
                let item_ids = opt_str_vec(args, "item_ids");
                let title = opt_str(args, "title").unwrap_or_default();
                let col = db::create_comic_collection(&self.conn, &self.paths, &item_ids, &title)?;
                Ok(json!({ "action": "merge", "collection_id": col.id, "title": col.title, "volume_count": col.volume_count }))
            }
            "append" => {
                let col_id = req_str(args, "collection_id")?;
                let item_ids = opt_str_vec(args, "item_ids");
                let col = db::append_comic_volumes_to_collection(&self.conn, &self.paths, &col_id, &item_ids)?;
                Ok(json!({ "action": "append", "collection_id": col.id, "title": col.title, "volume_count": col.volume_count }))
            }
            "remove" => {
                let col_id = req_str(args, "collection_id")?;
                let child_id = req_str(args, "child_id")?;
                let res = db::remove_volume_from_collection(&self.conn, &self.paths, &col_id, &child_id)?;
                Ok(json!({
                    "action": "remove",
                    "dissolved": res.is_none(),
                    "remaining_volume_count": res.map(|c| c.volume_count).unwrap_or(0),
                }))
            }
            "split" => {
                let col_id = req_str(args, "collection_id")?;
                let restored = db::split_comic_collection(&self.conn, &col_id)?;
                Ok(json!({ "action": "split", "restored_count": restored }))
            }
            "reorder" => {
                let col_id = req_str(args, "collection_id")?;
                let ordered_ids = opt_str_vec(args, "ordered_ids");
                db::reorder_collection_volumes(&self.conn, &col_id, &ordered_ids)?;
                Ok(json!({ "action": "reorder", "collection_id": col_id, "count": ordered_ids.len() }))
            }
            "auto_sort" => {
                let col_id = req_str(args, "collection_id")?;
                let mut vols = db::get_collection_volumes(&self.conn, &self.paths, &col_id)?;
                vols.sort_by(|a, b| {
                    scanner::comic_volume_sort_cmp(&a.title, &a.rel_path, &b.title, &b.rel_path)
                });
                let ids: Vec<String> = vols.iter().map(|v| v.id.clone()).collect();
                db::reorder_collection_volumes_auto(&self.conn, &col_id, &ids)?;
                Ok(json!({
                    "action": "auto_sort",
                    "collection_id": col_id,
                    "ordered_titles": vols.iter().map(|v| v.title.clone()).collect::<Vec<_>>(),
                }))
            }
            other => Err(format!("不支持的 action: {other}（可选 merge/append/remove/split/reorder/auto_sort）")),
        }
    }

    fn tool_refresh_library(&mut self, args: &Value) -> Result<Value, String> {
        self.ensure_backup_once();
        let cfg: AppConfig = fs::read_to_string(&self.paths.config_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let ffmpeg = media::resolve_ffmpeg(&cfg.ffmpeg_path, &self.paths.tools_dir);
        let mt_filter = opt_str(args, "media_type")
            .map(|s| s.to_lowercase())
            .filter(|s| !s.is_empty() && s != "all");
        let libs: Vec<_> = db::list_libraries(&self.conn)?
            .into_iter()
            .filter(|l| l.enabled && mt_filter.as_deref().map_or(true, |mt| l.media_type == mt))
            .collect();
        let mut results = Vec::new();
        for lib in libs {
            let res = scanner::scan_library(
                &self.conn,
                &self.paths,
                &lib,
                cfg.write_sidecar,
                ffmpeg.as_deref(),
            )?;
            results.push(res);
        }
        Ok(json!({ "results": results }))
    }
}

fn opt_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn req_str(args: &Value, key: &str) -> Result<String, String> {
    opt_str(args, key)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("缺少必填参数: {key}"))
}

fn req_i64(args: &Value, key: &str) -> Result<i64, String> {
    args.get(key)
        .and_then(|v| v.as_i64())
        .ok_or_else(|| format!("缺少必填整数参数: {key}"))
}

fn opt_str_vec(args: &Value, key: &str) -> Vec<String> {
    args.get(key)
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "driveshelf_overview",
            "description": "总览 DriveShelf 各分类（游戏/漫画/小说/视频/ASMR）的资源数、未打标数、已评分/已通关数与 Tag 统计（只读）。",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "driveshelf_list_items",
            "description": "按分类、关键词、Tag、未打标、评分、已通关或是否合集筛选资源条目（只读）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "media_type": { "type": "string", "enum": ["game", "comic", "novel", "video", "audio"] },
                    "search": { "type": "string" },
                    "tag_filters": { "type": "array", "items": { "type": "string" }, "description": "如 ['circle:坂井', 'RPG']" },
                    "rating_filter": { "type": "string", "enum": ["5", "4plus", "rated", "unrated"] },
                    "untagged_only": { "type": "boolean" },
                    "is_cleared": { "type": "boolean" },
                    "is_collection": { "type": "boolean" },
                    "sort_by": { "type": "string", "enum": ["title_asc", "title_desc", "updated_desc", "created_desc", "rating_desc", "play_time_desc", "recent_open"] },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 2000 },
                    "offset": { "type": "integer", "minimum": 0 }
                }
            }
        }),
        json!({
            "name": "driveshelf_list_tags",
            "description": "列出所有或指定分类下的 Tag（分为 circle 社团/作者、series 系列、tag 普通标签）及使用次数（只读）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "media_type": { "type": "string", "enum": ["game", "comic", "novel", "video", "audio"] }
                }
            }
        }),
        json!({
            "name": "driveshelf_get_collection_volumes",
            "description": "查看某个漫画合集或多卷文件夹内的所有分卷顺序、统一显示名及原始文件名（只读）。",
            "inputSchema": {
                "type": "object",
                "required": ["item_id"],
                "properties": {
                    "item_id": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "driveshelf_preview_volume_groups",
            "description": "预览自动识别出的同系列漫画分卷分组（包含可追加到已有合集的新卷）（只读）。",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "driveshelf_batch_tag",
            "description": "批量给多个条目添加或移除 Tag（社团用 circle:名称，系列用 series:名称，普通标签直接写名称），自动同步 .driveshelf.json 侧边文件。",
            "inputSchema": {
                "type": "object",
                "required": ["item_ids", "tag"],
                "properties": {
                    "item_ids": { "type": "array", "items": { "type": "string" } },
                    "tag": { "type": "string" },
                    "mode": { "type": "string", "enum": ["add", "remove"], "default": "add" }
                }
            }
        }),
        json!({
            "name": "driveshelf_update_item",
            "description": "更新单个资源的标题、个人评价(summary)、评分(1-5)、已通关状态(is_cleared)、视频分类(movie/series)或标签。",
            "inputSchema": {
                "type": "object",
                "required": ["item_id"],
                "properties": {
                    "item_id": { "type": "string" },
                    "title": { "type": "string" },
                    "summary": { "type": "string" },
                    "rating": { "type": "number" },
                    "is_cleared": { "type": "boolean" },
                    "category": { "type": "string", "enum": ["movie", "series"] },
                    "external_code": { "type": "string" },
                    "tags": { "type": "array", "items": { "type": "string" } }
                }
            }
        }),
        json!({
            "name": "driveshelf_manage_tag",
            "description": "管理标签：create(新建，可指定 media_type，按分类严格隔离)、rename(重命名)、merge(同分类合并重复标签)、delete(仅删除所属分类的标签)，并同步受影响条目的侧边文件。",
            "inputSchema": {
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["create", "rename", "merge", "delete"] },
                    "media_type": { "type": "string", "enum": ["game", "comic", "novel", "video", "audio"] },
                    "tag": { "type": "string" },
                    "tag_id": { "type": "integer" },
                    "new_name": { "type": "string" },
                    "source_tag_id": { "type": "integer" },
                    "target_tag_id": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "driveshelf_comic_volumes",
            "description": "管理漫画多卷合集（绝不移动或修改硬盘原文件）：merge(合并新建)、append(追加新卷)、remove(移出单卷)、split(拆分为独立卡片)、reorder(手动指定顺序)、auto_sort(按正篇数字从小到大/外伝排后自动重排)。",
            "inputSchema": {
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["merge", "append", "remove", "split", "reorder", "auto_sort"] },
                    "collection_id": { "type": "string" },
                    "child_id": { "type": "string" },
                    "title": { "type": "string" },
                    "item_ids": { "type": "array", "items": { "type": "string" } },
                    "ordered_ids": { "type": "array", "items": { "type": "string" } }
                }
            }
        }),
        json!({
            "name": "driveshelf_refresh_library",
            "description": "扫描刷新指定分类（或全部）的资源库，并自动清理标题/评价/作者标签与纠正未锁定合集排序（绝不修改硬盘原文件）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "media_type": { "type": "string", "enum": ["all", "game", "comic", "novel", "video", "audio"] }
                }
            }
        }),
    ]
}

fn parse_exe_dir_arg() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--exe-dir" {
            if let Some(dir) = args.next() {
                return Some(PathBuf::from(dir));
            }
        }
    }
    None
}

fn main() {
    let paths = match parse_exe_dir_arg() {
        Some(dir) => AppPaths::from_exe_dir(&dir),
        None => AppPaths::resolve(),
    };
    let paths = match paths {
        Ok(p) => p,
        Err(e) => {
            eprintln!("[driveshelf-mcp] init paths failed: {e}");
            std::process::exit(1);
        }
    };

    let mut server = match McpServer::new(paths) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[driveshelf-mcp] open db failed: {e}");
            std::process::exit(1);
        }
    };

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[driveshelf-mcp] invalid json: {e}");
                continue;
            }
        };
        if let Some(resp) = server.handle_message(&msg) {
            if let Ok(s) = serde_json::to_string(&resp) {
                let _ = writeln!(out, "{s}");
                let _ = out.flush();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    #[test]
    fn test_mcp_initialize_and_classification_tools() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let mut server = McpServer::new(paths.clone()).unwrap();

        let lib = db::add_library(&server.conn, "Games", "game", Some("E"), None, "Games", "auto").unwrap();
        let now = db::now_unix();
        for (id, title) in [("g1", "RPG A"), ("g2", "RPG B")] {
            server
                .conn
                .execute(
                    "INSERT INTO items (id, library_id, media_type, title, rel_path, created_at, updated_at)
                     VALUES (?1, ?2, 'game', ?3, ?3, ?4, ?4)",
                    params![id, lib.id, title, now],
                )
                .unwrap();
        }

        // 1. initialize
        let init_resp = server
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2024-11-05" }
            }))
            .unwrap();
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "driveshelf-mcp");

        // 2. notification returns None
        assert!(server
            .handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .is_none());

        // 3. tools/list returns 10 tools
        let list_resp = server
            .handle_message(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))
            .unwrap();
        assert_eq!(list_resp["result"]["tools"].as_array().unwrap().len(), 10);

        // 4. overview
        let ov = server.tool_overview().unwrap();
        assert_eq!(ov["counts"]["game"]["total"], 2);
        assert_eq!(ov["counts"]["game"]["untagged"], 2);

        // 5. batch tag & update item (including is_cleared)
        let bt = server
            .tool_batch_tag(&json!({ "item_ids": ["g1", "g2"], "tag": "传统RPG", "mode": "add" }))
            .unwrap();
        assert_eq!(bt["updated_count"], 2);

        let upd = server
            .tool_update_item(&json!({ "item_id": "g1", "is_cleared": true, "rating": 5.0 }))
            .unwrap();
        assert_eq!(upd["is_cleared"], true);
        assert_eq!(upd["rating"], 5.0);

        // 6. list cleared items
        let listed = server
            .tool_list_items(&json!({ "media_type": "game", "is_cleared": true }))
            .unwrap();
        assert_eq!(listed["total_matched"], 1);
        assert_eq!(listed["items"][0]["id"], "g1");

        // 7. manage_tag merge
        let t1 = db::create_tag(&server.conn, "game", "rpg").unwrap();
        let t2 = db::create_tag(&server.conn, "game", "传统RPG").unwrap();
        if t1.id != t2.id {
            let mg = server
                .tool_manage_tag(&json!({ "action": "merge", "source_tag_id": t1.id, "target_tag_id": t2.id }))
                .unwrap();
            assert_eq!(mg["action"], "merge");
        }
    }
}
