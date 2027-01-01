use crate::models::{
    BackupInfo, Item, ItemQuery, ItemUpdate, Library, LibraryStats, MediaTypeStats,
    MissingItemSummary, NamedCount, RatingBucket, Tag,
};
use crate::portable::AppPaths;
use rusqlite::{params, Connection, OptionalExtension};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn open_db(db_path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(db_path)
        .map_err(|e| format!("打开 SQLite 数据库失败 {}: {e}", db_path.display()))?;
    // 移动硬盘安全策略：保持 DELETE 日志模式避免热拔插损坏 -wal，并设置 busy_timeout 支持 GUI 与 MCP 安全并发读写
    conn.execute_batch(
        "PRAGMA journal_mode = DELETE;
         PRAGMA synchronous = FULL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;",
    )
    .map_err(|e| format!("设置 SQLite PRAGMA 失败: {e}"))?;
    init_schema(&conn)?;
    Ok(conn)
}

/// 将 Unix 时间戳转换为 `YYYYMMDD`（Howard Hinnant 公历换算，零外部依赖）。
pub fn yyyymmdd_from_unix(ts: i64) -> String {
    let days = ts.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}{m:02}{d:02}")
}

fn prune_backups_with_prefix(dir: &Path, prefix: &str, max_keep: usize) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd
        .filter_map(|e| e.ok())
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with(prefix) && name.ends_with(".db")
        })
        .collect();
    entries.sort_by_key(|e| e.file_name());
    while entries.len() > max_keep {
        let oldest = entries.remove(0);
        let _ = fs::remove_file(oldest.path());
    }
}

/// 每日自动备份：同一天最多生成 1 份 `library_daily_YYYYMMDD.db`，避免连续重启冲掉旧备份。
pub fn backup_db(paths: &AppPaths, max_keep_days: usize) -> Result<(), String> {
    if !paths.db_path.exists() {
        return Ok(());
    }
    let _ = fs::create_dir_all(&paths.backups_dir);
    let day_tag = yyyymmdd_from_unix(now_unix());
    let dst = paths.backups_dir.join(format!("library_daily_{day_tag}.db"));
    if !dst.exists() {
        fs::copy(&paths.db_path, &dst).map_err(|e| format!("备份数据库失败: {e}"))?;
    }
    prune_backups_with_prefix(&paths.backups_dir, "library_daily_", max_keep_days.max(1));
    Ok(())
}

/// 关键操作前/手动触发的独立快照备份：`library_snapshot_<reason>_<ts>.db`。
pub fn backup_snapshot(paths: &AppPaths, reason: &str, max_keep: usize) -> Result<String, String> {
    if !paths.db_path.exists() {
        return Err("数据库文件尚未创建，无需备份".to_string());
    }
    let _ = fs::create_dir_all(&paths.backups_dir);
    let clean_reason: String = reason
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let tag = if clean_reason.is_empty() {
        "manual"
    } else {
        clean_reason.as_str()
    };
    let ts = now_unix();
    let file_name = format!("library_snapshot_{tag}_{ts}.db");
    let dst = paths.backups_dir.join(&file_name);
    fs::copy(&paths.db_path, &dst).map_err(|e| format!("创建快照备份失败: {e}"))?;
    prune_backups_with_prefix(&paths.backups_dir, "library_snapshot_", max_keep.max(1));
    Ok(file_name)
}

pub fn get_backup_info(paths: &AppPaths) -> Result<BackupInfo, String> {
    let mut count = 0usize;
    let mut daily_count = 0usize;
    let mut snapshot_count = 0usize;
    let mut total_size = 0i64;
    let mut latest: Option<(i64, String)> = None;

    if let Ok(rd) = fs::read_dir(&paths.backups_dir) {
        for entry in rd.filter_map(|e| e.ok()) {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("db") {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            count += 1;
            if name.starts_with("library_daily_") {
                daily_count += 1;
            } else if name.starts_with("library_snapshot_") || name.starts_with("library_before_") {
                snapshot_count += 1;
            }
            total_size += meta.len() as i64;
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            if latest.as_ref().map(|(prev, _)| mtime >= *prev).unwrap_or(true) {
                latest = Some((mtime, name));
            }
        }
    }

    Ok(BackupInfo {
        backups_dir: paths.backups_dir.to_string_lossy().into_owned(),
        count,
        daily_count,
        snapshot_count,
        total_size,
        latest_name: latest.as_ref().map(|(_, n)| n.clone()),
        latest_mtime: latest.map(|(t, _)| t),
    })
}

fn init_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS libraries (
            id            INTEGER PRIMARY KEY AUTOINCREMENT,
            name          TEXT NOT NULL,
            media_type    TEXT NOT NULL CHECK (media_type IN ('game','comic','video','audio','novel')),
            drive_letter  TEXT,
            volume_serial TEXT,
            rel_root      TEXT NOT NULL,
            scan_mode     TEXT NOT NULL DEFAULT 'auto',
            enabled       INTEGER NOT NULL DEFAULT 1,
            last_scan     INTEGER,
            UNIQUE(volume_serial, rel_root)
        );

        CREATE TABLE IF NOT EXISTS items (
            id              TEXT PRIMARY KEY,
            library_id      INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
            media_type      TEXT NOT NULL CHECK (media_type IN ('game','comic','video','audio','novel')),
            category        TEXT,
            title           TEXT NOT NULL,
            sort_title      TEXT,
            rel_path        TEXT NOT NULL,
            is_archive      INTEGER NOT NULL DEFAULT 0,
            archive_group   TEXT,
            external_code   TEXT,
            file_size       INTEGER NOT NULL DEFAULT 0,
            file_count      INTEGER NOT NULL DEFAULT 1,
            mtime           INTEGER NOT NULL DEFAULT 0,
            cover_rel       TEXT,
            cover_crop_json TEXT,
            launch_target   TEXT,
            launch_args     TEXT,
            release_date    TEXT,
            rating          REAL,
            summary         TEXT,
            meta_source     TEXT,
            meta_source_id  TEXT,
            play_count      INTEGER NOT NULL DEFAULT 0,
            play_time_sec   INTEGER NOT NULL DEFAULT 0,
            sort_order      INTEGER NOT NULL DEFAULT 0,
            is_collection   INTEGER NOT NULL DEFAULT 0,
            parent_id       TEXT REFERENCES items(id) ON DELETE SET NULL,
            volume_order    INTEGER NOT NULL DEFAULT 0,
            volume_count    INTEGER NOT NULL DEFAULT 0,
            last_opened_at  INTEGER,
            progress_json   TEXT,
            created_at      INTEGER NOT NULL,
            updated_at      INTEGER NOT NULL,
            missing         INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS tags (
            id         INTEGER PRIMARY KEY AUTOINCREMENT,
            media_type TEXT NOT NULL DEFAULT 'game' CHECK (media_type IN ('game','comic','video','audio','novel')),
            namespace  TEXT NOT NULL DEFAULT 'tag',
            name       TEXT NOT NULL,
            sort_order INTEGER NOT NULL DEFAULT 0,
            UNIQUE(media_type, namespace, name)
        );

        CREATE TABLE IF NOT EXISTS item_tags (
            item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
            tag_id  INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
            PRIMARY KEY (item_id, tag_id)
        );

        CREATE TABLE IF NOT EXISTS organize_batches (
            id          TEXT PRIMARY KEY,
            summary     TEXT NOT NULL,
            created_at  INTEGER NOT NULL,
            undone_at   INTEGER
        );

        CREATE TABLE IF NOT EXISTS organize_ops (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            batch_id    TEXT NOT NULL REFERENCES organize_batches(id) ON DELETE CASCADE,
            item_id     TEXT REFERENCES items(id),
            op_type     TEXT NOT NULL CHECK (op_type IN ('rename','move','write_sidecar','extract')),
            src_rel     TEXT NOT NULL,
            dst_rel     TEXT NOT NULL,
            status      TEXT NOT NULL DEFAULT 'done'
        );

        CREATE INDEX IF NOT EXISTS idx_items_lib_type ON items(library_id, media_type);
        CREATE INDEX IF NOT EXISTS idx_items_code ON items(external_code);
        CREATE INDEX IF NOT EXISTS idx_items_missing ON items(missing);
        DROP INDEX IF EXISTS idx_tags_ns_name;",
    )
    .map_err(|e| format!("初始化数据库结构失败: {e}"))?;

    // 兼容旧库：若缺少 progress_json 或 category 列则平滑迁移
    let mut item_cols = std::collections::HashSet::new();
    {
        let mut stmt = conn
            .prepare("PRAGMA table_info(items)")
            .map_err(|e| e.to_string())?;
        let cols = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| e.to_string())?;
        for col in cols.filter_map(|c| c.ok()) {
            item_cols.insert(col);
        }
    }
    if !item_cols.contains("progress_json") {
        conn.execute("ALTER TABLE items ADD COLUMN progress_json TEXT", [])
            .map_err(|e| format!("迁移 progress_json 列失败: {e}"))?;
    }
    if !item_cols.contains("category") {
        conn.execute("ALTER TABLE items ADD COLUMN category TEXT", [])
            .map_err(|e| format!("迁移 category 列失败: {e}"))?;
    }
    if !item_cols.contains("cover_crop_json") {
        conn.execute("ALTER TABLE items ADD COLUMN cover_crop_json TEXT", [])
            .map_err(|e| format!("迁移 cover_crop_json 列失败: {e}"))?;
    }
    if !item_cols.contains("play_time_sec") {
        conn.execute(
            "ALTER TABLE items ADD COLUMN play_time_sec INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|e| format!("迁移 play_time_sec 列失败: {e}"))?;
    }
    if !item_cols.contains("sort_order") {
        conn.execute(
            "ALTER TABLE items ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|e| format!("迁移 items.sort_order 列失败: {e}"))?;
    }

    // 兼容旧库：为 libraries 表平滑补齐 drive_letter 与 volume_serial 列
    let mut lib_cols = std::collections::HashSet::new();
    {
        let mut stmt = conn
            .prepare("PRAGMA table_info(libraries)")
            .map_err(|e| e.to_string())?;
        let cols = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| e.to_string())?;
        for col in cols.filter_map(|c| c.ok()) {
            lib_cols.insert(col);
        }
    }
    if !lib_cols.contains("drive_letter") {
        conn.execute("ALTER TABLE libraries ADD COLUMN drive_letter TEXT", [])
            .map_err(|e| format!("迁移 drive_letter 列失败: {e}"))?;
    }
    if !lib_cols.contains("volume_serial") {
        conn.execute("ALTER TABLE libraries ADD COLUMN volume_serial TEXT", [])
            .map_err(|e| format!("迁移 volume_serial 列失败: {e}"))?;
    }

    // 兼容旧库：为 tags 表平滑补齐 sort_order 列并归并至 3 大固定分类（circle / series / tag）
    let mut tag_cols = std::collections::HashSet::new();
    {
        let mut stmt = conn
            .prepare("PRAGMA table_info(tags)")
            .map_err(|e| e.to_string())?;
        let cols = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| e.to_string())?;
        for col in cols.filter_map(|c| c.ok()) {
            tag_cols.insert(col);
        }
    }
    if !tag_cols.contains("sort_order") {
        conn.execute(
            "ALTER TABLE tags ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|e| format!("迁移 tags.sort_order 列失败: {e}"))?;
    }

    migrate_media_type_check_constraint(conn)?;
    migrate_tag_namespaces_and_order(conn)?;
    migrate_tags_media_type_isolation(conn)?;
    migrate_comic_collection_columns(conn)?;
    Ok(())
}

/// 兼容旧库：为漫画多卷合集功能平滑补齐 `is_collection` / `parent_id` / `volume_order` / `volume_count` 列。
fn migrate_comic_collection_columns(conn: &Connection) -> Result<(), String> {
    let mut item_cols = std::collections::HashSet::new();
    {
        let mut stmt = conn
            .prepare("PRAGMA table_info(items)")
            .map_err(|e| e.to_string())?;
        let cols = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| e.to_string())?;
        for col in cols.filter_map(|c| c.ok()) {
            item_cols.insert(col);
        }
    }
    if !item_cols.contains("is_collection") {
        conn.execute(
            "ALTER TABLE items ADD COLUMN is_collection INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|e| format!("迁移 is_collection 列失败: {e}"))?;
    }
    if !item_cols.contains("parent_id") {
        conn.execute(
            "ALTER TABLE items ADD COLUMN parent_id TEXT REFERENCES items(id) ON DELETE SET NULL",
            [],
        )
        .map_err(|e| format!("迁移 parent_id 列失败: {e}"))?;
    }
    if !item_cols.contains("volume_order") {
        conn.execute(
            "ALTER TABLE items ADD COLUMN volume_order INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|e| format!("迁移 volume_order 列失败: {e}"))?;
    }
    if !item_cols.contains("volume_count") {
        conn.execute(
            "ALTER TABLE items ADD COLUMN volume_count INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|e| format!("迁移 volume_count 列失败: {e}"))?;
    }
    if !item_cols.contains("volume_order_json") {
        conn.execute(
            "ALTER TABLE items ADD COLUMN volume_order_json TEXT",
            [],
        )
        .map_err(|e| format!("迁移 volume_order_json 列失败: {e}"))?;
    }
    if !item_cols.contains("volume_order_locked") {
        conn.execute(
            "ALTER TABLE items ADD COLUMN volume_order_locked INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|e| format!("迁移 volume_order_locked 列失败: {e}"))?;
    }
    if !item_cols.contains("is_cleared") {
        conn.execute(
            "ALTER TABLE items ADD COLUMN is_cleared INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|e| format!("迁移 is_cleared 列失败: {e}"))?;
        // 平滑迁移之前误存为 tag 的「已通关 / 通关 / cleared」状态到独立列
        let _ = conn.execute(
            "UPDATE items SET is_cleared = 1
             WHERE media_type = 'game' AND EXISTS (
               SELECT 1 FROM item_tags it JOIN tags t ON t.id = it.tag_id
               WHERE it.item_id = items.id AND LOWER(TRIM(t.name)) IN ('已通关', '通关', 'cleared')
             )",
            [],
        );
        let _ = conn.execute(
            "DELETE FROM item_tags
             WHERE item_id IN (SELECT id FROM items WHERE media_type = 'game')
               AND tag_id IN (SELECT id FROM tags WHERE LOWER(TRIM(name)) IN ('已通关', '通关', 'cleared'))",
            [],
        );
    }
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_items_parent_id ON items(parent_id)",
        [],
    )
    .map_err(|e| format!("创建 idx_items_parent_id 索引失败: {e}"))?;
    Ok(())
}

/// 平滑迁移旧版 `libraries` / `items` 表的 `CHECK (media_type IN (...))` 约束，允许 `'novel'` 类型，
/// 完整保留全部已有数据、封面、标签与外键关联。
fn migrate_media_type_check_constraint(conn: &Connection) -> Result<(), String> {
    let lib_sql: Option<String> = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='libraries'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let item_sql: Option<String> = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='items'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;

    let need_lib = lib_sql.as_deref().map(|s| !s.contains("'novel'")).unwrap_or(false);
    let need_item = item_sql.as_deref().map(|s| !s.contains("'novel'")).unwrap_or(false);
    if !need_lib && !need_item {
        return Ok(());
    }

    conn.execute_batch("PRAGMA foreign_keys = OFF;")
        .map_err(|e| format!("关闭外键约束失败: {e}"))?;

    let mig_res = (|| -> Result<(), String> {
        conn.execute_batch("BEGIN IMMEDIATE TRANSACTION;")
            .map_err(|e| format!("开启迁移事务失败: {e}"))?;

        if need_lib {
            conn.execute_batch(
                "CREATE TABLE libraries_new (
                    id            INTEGER PRIMARY KEY AUTOINCREMENT,
                    name          TEXT NOT NULL,
                    media_type    TEXT NOT NULL CHECK (media_type IN ('game','comic','video','audio','novel')),
                    drive_letter  TEXT,
                    volume_serial TEXT,
                    rel_root      TEXT NOT NULL,
                    scan_mode     TEXT NOT NULL DEFAULT 'auto',
                    enabled       INTEGER NOT NULL DEFAULT 1,
                    last_scan     INTEGER,
                    UNIQUE(volume_serial, rel_root)
                );
                INSERT INTO libraries_new (id, name, media_type, drive_letter, volume_serial, rel_root, scan_mode, enabled, last_scan)
                SELECT id, name, media_type, drive_letter, volume_serial, rel_root, scan_mode, enabled, last_scan FROM libraries;
                DROP TABLE libraries;
                ALTER TABLE libraries_new RENAME TO libraries;",
            )
            .map_err(|e| format!("迁移 libraries media_type 约束失败: {e}"))?;
        }

        if need_item {
            conn.execute_batch(
                "CREATE TABLE items_new (
                    id              TEXT PRIMARY KEY,
                    library_id      INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
                    media_type      TEXT NOT NULL CHECK (media_type IN ('game','comic','video','audio','novel')),
                    category        TEXT,
                    title           TEXT NOT NULL,
                    sort_title      TEXT,
                    rel_path        TEXT NOT NULL,
                    is_archive      INTEGER NOT NULL DEFAULT 0,
                    archive_group   TEXT,
                    external_code   TEXT,
                    file_size       INTEGER NOT NULL DEFAULT 0,
                    file_count      INTEGER NOT NULL DEFAULT 1,
                    mtime           INTEGER NOT NULL DEFAULT 0,
                    cover_rel       TEXT,
                    cover_crop_json TEXT,
                    launch_target   TEXT,
                    launch_args     TEXT,
                    release_date    TEXT,
                    rating          REAL,
                    summary         TEXT,
                    meta_source     TEXT,
                    meta_source_id  TEXT,
                    play_count      INTEGER NOT NULL DEFAULT 0,
                    play_time_sec   INTEGER NOT NULL DEFAULT 0,
                    sort_order      INTEGER NOT NULL DEFAULT 0,
                    last_opened_at  INTEGER,
                    progress_json   TEXT,
                    created_at      INTEGER NOT NULL,
                    updated_at      INTEGER NOT NULL,
                    missing         INTEGER NOT NULL DEFAULT 0
                );
                INSERT INTO items_new (
                    id, library_id, media_type, category, title, sort_title, rel_path,
                    is_archive, archive_group, external_code, file_size, file_count, mtime,
                    cover_rel, cover_crop_json, launch_target, launch_args, release_date,
                    rating, summary, meta_source, meta_source_id, play_count, play_time_sec, sort_order, last_opened_at,
                    progress_json, created_at, updated_at, missing
                )
                SELECT
                    id, library_id, media_type, category, title, sort_title, rel_path,
                    is_archive, archive_group, external_code, file_size, file_count, mtime,
                    cover_rel, cover_crop_json, launch_target, launch_args, release_date,
                    rating, summary, meta_source, meta_source_id, play_count, play_time_sec, sort_order, last_opened_at,
                    progress_json, created_at, updated_at, missing
                FROM items;
                DROP TABLE items;
                ALTER TABLE items_new RENAME TO items;
                CREATE INDEX IF NOT EXISTS idx_items_lib_type ON items(library_id, media_type);
                CREATE INDEX IF NOT EXISTS idx_items_code ON items(external_code);
                CREATE INDEX IF NOT EXISTS idx_items_missing ON items(missing);",
            )
            .map_err(|e| format!("迁移 items media_type 约束失败: {e}"))?;
        }

        conn.execute_batch("COMMIT;")
            .map_err(|e| format!("提交迁移事务失败: {e}"))?;
        Ok(())
    })();

    if mig_res.is_err() {
        let _ = conn.execute_batch("ROLLBACK;");
    }
    let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
    mig_res
}

pub fn parse_known_namespace(ns: &str) -> Option<&'static str> {
    match ns.trim().to_lowercase().as_str() {
        "circle" | "artist" | "author" | "社团" | "作者" | "社团/作者" => Some("circle"),
        "series" | "系列" => Some("series"),
        "tag" | "标签" | "genre" | "cv" => Some("tag"),
        _ => None,
    }
}

pub fn normalize_tag_namespace(ns: &str) -> &'static str {
    parse_known_namespace(ns).unwrap_or("tag")
}

pub fn validate_media_type(mt: &str) -> Result<&'static str, String> {
    match mt.trim().to_lowercase().as_str() {
        "game" => Ok("game"),
        "comic" => Ok("comic"),
        "video" => Ok("video"),
        "audio" => Ok("audio"),
        "novel" => Ok("novel"),
        other => Err(format!("不支持的资源分类: {other}")),
    }
}

fn tags_has_media_type_column(conn: &Connection) -> Result<bool, String> {
    let mut stmt = conn
        .prepare("PRAGMA table_info(tags)")
        .map_err(|e| e.to_string())?;
    let cols = stmt
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(|e| e.to_string())?;
    for col in cols.filter_map(|c| c.ok()) {
        if col == "media_type" {
            return Ok(true);
        }
    }
    Ok(false)
}

fn migrate_tag_namespaces_and_order(conn: &Connection) -> Result<(), String> {
    let has_mt = tags_has_media_type_column(conn)?;
    // 若已升级到按 media_type 隔离的标签表，直接跳过旧表归并（避免跨分类误合并）
    if has_mt {
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_tags_mt_ns_name ON tags(media_type, namespace, name)",
            [],
        )
        .map_err(|e| format!("创建 idx_tags_mt_ns_name 索引失败: {e}"))?;
        return Ok(());
    }

    // 1. 归并旧分类（如 artist -> circle，genre/cv -> tag），冲突时安全合并关联关系
    let legacy_tags: Vec<(i64, String, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, namespace, name FROM tags WHERE namespace NOT IN ('circle', 'series', 'tag')")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    for (old_id, old_ns, name) in legacy_tags {
        let target_ns = normalize_tag_namespace(&old_ns);
        let existing_target: Option<i64> = conn
            .query_row(
                "SELECT id FROM tags WHERE namespace = ?1 AND name = ?2",
                params![target_ns, name],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(target_id) = existing_target {
            conn.execute(
                "INSERT OR IGNORE INTO item_tags (item_id, tag_id)
                 SELECT item_id, ?2 FROM item_tags WHERE tag_id = ?1",
                params![old_id, target_id],
            )
            .map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM tags WHERE id = ?1", params![old_id])
                .map_err(|e| e.to_string())?;
        } else {
            conn.execute(
                "UPDATE tags SET namespace = ?1 WHERE id = ?2",
                params![target_ns, old_id],
            )
            .map_err(|e| e.to_string())?;
        }
    }

    // 2. 为 sort_order <= 0 的已有 Tag 按各分类内数量降序/名称升序补齐顺序值
    for ns in ["circle", "series", "tag"] {
        let max_order: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), 0) FROM tags WHERE namespace = ?1",
                params![ns],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let uninitialized: Vec<i64> = {
            let mut stmt = conn
                .prepare(
                    "SELECT t.id
                     FROM tags t
                     LEFT JOIN item_tags it ON it.tag_id = t.id
                     WHERE t.namespace = ?1 AND t.sort_order <= 0
                     GROUP BY t.id
                     ORDER BY COUNT(it.item_id) DESC, t.name COLLATE NOCASE ASC, t.id ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![ns], |r| r.get(0))
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
        };
        let mut next_order = max_order + 1;
        for tid in uninitialized {
            conn.execute(
                "UPDATE tags SET sort_order = ?1 WHERE id = ?2",
                params![next_order, tid],
            )
            .map_err(|e| e.to_string())?;
            next_order += 1;
        }
    }

    Ok(())
}

/// 将全局共享的旧版 `tags` 表无损迁移为按 `media_type` 严格隔离的标签表：
/// - 同一标签名在不同分类（如 game 与 comic）中拆分为独立行，删改互不影响；
/// - 若某个标签同时关联多个分类的资源（如 NTR / 后宫），自动按分类拆分并保留全部关联；
/// - 未关联任何资源的孤立标签保留在 `'game'` 分类下，不丢失。
fn migrate_tags_media_type_isolation(conn: &Connection) -> Result<(), String> {
    if tags_has_media_type_column(conn)? {
        return Ok(());
    }

    conn.execute_batch("PRAGMA foreign_keys = OFF;")
        .map_err(|e| format!("关闭外键检查以迁移 tags 表失败: {e}"))?;

    let migration_res: Result<(), String> = (|| {
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| format!("开启 tags 隔离迁移事务失败: {e}"))?;

        tx.execute_batch(
            "CREATE TABLE tags_new (
                id         INTEGER PRIMARY KEY AUTOINCREMENT,
                media_type TEXT NOT NULL DEFAULT 'game' CHECK (media_type IN ('game','comic','video','audio','novel')),
                namespace  TEXT NOT NULL DEFAULT 'tag',
                name       TEXT NOT NULL,
                sort_order INTEGER NOT NULL DEFAULT 0,
                UNIQUE(media_type, namespace, name)
            );
            CREATE TABLE item_tags_new (
                item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
                tag_id  INTEGER NOT NULL REFERENCES tags_new(id) ON DELETE CASCADE,
                PRIMARY KEY (item_id, tag_id)
            );",
        )
        .map_err(|e| format!("创建新版 tags_new 表失败: {e}"))?;

        let old_tags: Vec<(i64, String, String, i64)> = {
            let mut stmt = tx
                .prepare("SELECT id, namespace, name, sort_order FROM tags ORDER BY id ASC")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
        };

        for (old_id, old_ns, name, sort_order) in old_tags {
            let norm_ns = normalize_tag_namespace(&old_ns);
            let linked_mts: Vec<String> = {
                let mut stmt = tx
                    .prepare(
                        "SELECT DISTINCT i.media_type
                         FROM item_tags it
                         JOIN items i ON i.id = it.item_id
                         WHERE it.tag_id = ?1
                         ORDER BY i.media_type ASC",
                    )
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![old_id], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
            };

            if linked_mts.is_empty() {
                tx.execute(
                    "INSERT OR IGNORE INTO tags_new (media_type, namespace, name, sort_order)
                     VALUES ('game', ?1, ?2, ?3)",
                    params![norm_ns, name, sort_order],
                )
                .map_err(|e| format!("迁移孤立标签失败: {e}"))?;
                continue;
            }

            for raw_mt in linked_mts {
                let Ok(mt) = validate_media_type(&raw_mt) else {
                    continue;
                };
                tx.execute(
                    "INSERT OR IGNORE INTO tags_new (media_type, namespace, name, sort_order)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![mt, norm_ns, name, sort_order],
                )
                .map_err(|e| format!("拆分迁移标签失败: {e}"))?;
                let new_tag_id: i64 = tx
                    .query_row(
                        "SELECT id FROM tags_new WHERE media_type = ?1 AND namespace = ?2 AND name = ?3 COLLATE NOCASE",
                        params![mt, norm_ns, name],
                        |r| r.get(0),
                    )
                    .map_err(|e| format!("查询迁移后标签 ID 失败: {e}"))?;
                tx.execute(
                    "INSERT OR IGNORE INTO item_tags_new (item_id, tag_id)
                     SELECT it.item_id, ?2
                     FROM item_tags it
                     JOIN items i ON i.id = it.item_id
                     WHERE it.tag_id = ?1 AND i.media_type = ?3",
                    params![old_id, new_tag_id, mt],
                )
                .map_err(|e| format!("迁移标签关联失败: {e}"))?;
            }
        }

        // 在各 (media_type, namespace) 内重新紧凑编号 sort_order，保持原相对顺序
        let groups: Vec<(String, String)> = {
            let mut stmt = tx
                .prepare("SELECT DISTINCT media_type, namespace FROM tags_new")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
        };
        for (mt, ns) in groups {
            let ids: Vec<i64> = {
                let mut stmt = tx
                    .prepare(
                        "SELECT id FROM tags_new
                         WHERE media_type = ?1 AND namespace = ?2
                         ORDER BY CASE WHEN sort_order <= 0 THEN 1 ELSE 0 END ASC, sort_order ASC, id ASC",
                    )
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![mt, ns], |r| r.get(0))
                    .map_err(|e| e.to_string())?;
                rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
            };
            for (idx, tid) in ids.into_iter().enumerate() {
                tx.execute(
                    "UPDATE tags_new SET sort_order = ?1 WHERE id = ?2",
                    params![(idx as i64) + 1, tid],
                )
                .map_err(|e| e.to_string())?;
            }
        }

        tx.execute_batch(
            "DROP TABLE item_tags;
             DROP TABLE tags;
             ALTER TABLE tags_new RENAME TO tags;
             ALTER TABLE item_tags_new RENAME TO item_tags;
             DROP INDEX IF EXISTS idx_tags_ns_name;
             CREATE INDEX IF NOT EXISTS idx_tags_mt_ns_name ON tags(media_type, namespace, name);",
        )
        .map_err(|e| format!("替换新版 tags 表失败: {e}"))?;

        tx.commit().map_err(|e| format!("提交 tags 隔离迁移事务失败: {e}"))?;
        Ok(())
    })();

    let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
    migration_res?;

    let fk_err: Option<String> = conn
        .query_row("PRAGMA foreign_key_check", [], |r| r.get::<_, String>(0))
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(tbl) = fk_err {
        return Err(format!("tags 迁移后外键校验失败: {tbl}"));
    }
    Ok(())
}

pub fn list_libraries(conn: &Connection) -> Result<Vec<Library>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT l.id, l.name, l.media_type, l.drive_letter, l.volume_serial, l.rel_root,
                    l.scan_mode, l.enabled, l.last_scan,
                    (SELECT COUNT(*) FROM items i WHERE i.library_id = l.id AND i.missing = 0 AND i.parent_id IS NULL)
             FROM libraries l
             ORDER BY l.media_type, l.name",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Library {
                id: r.get(0)?,
                name: r.get(1)?,
                media_type: r.get(2)?,
                drive_letter: r.get(3)?,
                volume_serial: r.get(4)?,
                rel_root: r.get(5)?,
                scan_mode: r.get(6)?,
                enabled: r.get::<_, i64>(7)? != 0,
                last_scan: r.get(8)?,
                item_count: r.get(9)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn add_library(
    conn: &Connection,
    name: &str,
    media_type: &str,
    drive_letter: Option<&str>,
    volume_serial: Option<&str>,
    rel_root: &str,
    scan_mode: &str,
) -> Result<Library, String> {
    conn.execute(
        "INSERT INTO libraries (name, media_type, drive_letter, volume_serial, rel_root, scan_mode, enabled)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)",
        params![
            name.trim(),
            media_type,
            drive_letter,
            volume_serial,
            rel_root.trim(),
            scan_mode
        ],
    )
    .map_err(|e| format!("添加资源库失败: {e}"))?;
    let id = conn.last_insert_rowid();
    Ok(Library {
        id,
        name: name.trim().to_string(),
        media_type: media_type.to_string(),
        drive_letter: drive_letter.map(|s| s.to_string()),
        volume_serial: volume_serial.map(|s| s.to_string()),
        rel_root: rel_root.trim().to_string(),
        scan_mode: scan_mode.to_string(),
        enabled: true,
        last_scan: None,
        item_count: 0,
    })
}

pub fn remove_library(conn: &Connection, library_id: i64) -> Result<(), String> {
    conn.execute("DELETE FROM libraries WHERE id = ?1", params![library_id])
        .map_err(|e| format!("移除资源库失败: {e}"))?;
    Ok(())
}

pub fn get_library(conn: &Connection, library_id: i64) -> Result<Library, String> {
    conn.query_row(
        "SELECT l.id, l.name, l.media_type, l.drive_letter, l.volume_serial, l.rel_root,
                l.scan_mode, l.enabled, l.last_scan,
                (SELECT COUNT(*) FROM items i WHERE i.library_id = l.id AND i.missing = 0 AND i.parent_id IS NULL)
         FROM libraries l WHERE l.id = ?1",
        params![library_id],
        |r| {
            Ok(Library {
                id: r.get(0)?,
                name: r.get(1)?,
                media_type: r.get(2)?,
                drive_letter: r.get(3)?,
                volume_serial: r.get(4)?,
                rel_root: r.get(5)?,
                scan_mode: r.get(6)?,
                enabled: r.get::<_, i64>(7)? != 0,
                last_scan: r.get(8)?,
                item_count: r.get(9)?,
            })
        },
    )
    .map_err(|e| format!("未找到资源库 {library_id}: {e}"))
}

pub fn parse_tag_str(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((ns, name)) = trimmed.split_once(':') {
        let name = name.trim().to_string();
        if let Some(norm_ns) = parse_known_namespace(ns) {
            if !name.is_empty() {
                return Some((norm_ns.to_string(), name));
            }
        }
    }
    Some(("tag".to_string(), trimmed.to_string()))
}

fn get_item_media_type(conn: &Connection, item_id: &str) -> Result<String, String> {
    conn.query_row(
        "SELECT media_type FROM items WHERE id = ?1",
        params![item_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("未找到条目 {item_id}: {e}"))
}

fn ensure_tag_id(conn: &Connection, media_type: &str, ns: &str, name: &str) -> Result<i64, String> {
    let mt = validate_media_type(media_type)?;
    let norm_ns = normalize_tag_namespace(ns);
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM tags WHERE media_type = ?1 AND namespace = ?2 AND name = ?3 COLLATE NOCASE",
            params![mt, norm_ns, name],
            |r| r.get::<_, i64>(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
    {
        return Ok(id);
    }
    let next_order: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(sort_order), 0) + 1 FROM tags WHERE media_type = ?1 AND namespace = ?2",
            params![mt, norm_ns],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR IGNORE INTO tags (media_type, namespace, name, sort_order) VALUES (?1, ?2, ?3, ?4)",
        params![mt, norm_ns, name, next_order],
    )
    .map_err(|e| format!("创建标签失败: {e}"))?;
    conn.query_row(
        "SELECT id FROM tags WHERE media_type = ?1 AND namespace = ?2 AND name = ?3 COLLATE NOCASE",
        params![mt, norm_ns, name],
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}

pub fn set_item_tags(conn: &Connection, item_id: &str, raw_tags: &[String]) -> Result<(), String> {
    let media_type = get_item_media_type(conn, item_id)?;
    conn.execute("DELETE FROM item_tags WHERE item_id = ?1", params![item_id])
        .map_err(|e| e.to_string())?;
    let mut best_circle: Option<String> = None;
    let mut other_tags: Vec<(String, String)> = Vec::new();
    for raw in raw_tags {
        let Some((ns, name)) = parse_tag_str(raw) else {
            continue;
        };
        if ns == "circle" {
            // 每部作品最多只允许一个社团/作者标签；若同时出现多个，优先保留更完整的名称（如含括号组合名）
            let replace = match &best_circle {
                None => true,
                Some(prev) => {
                    let prev_has_paren = prev.contains('(') || prev.contains('（');
                    let cur_has_paren = name.contains('(') || name.contains('（');
                    (cur_has_paren && !prev_has_paren)
                        || (cur_has_paren == prev_has_paren && name.chars().count() > prev.chars().count())
                }
            };
            if replace {
                best_circle = Some(name);
            }
        } else {
            other_tags.push((ns, name));
        }
    }
    if let Some(circle_name) = best_circle {
        let tag_id = ensure_tag_id(conn, &media_type, "circle", &circle_name)?;
        conn.execute(
            "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?1, ?2)",
            params![item_id, tag_id],
        )
        .map_err(|e| e.to_string())?;
    }
    for (ns, name) in other_tags {
        let tag_id = ensure_tag_id(conn, &media_type, &ns, &name)?;
        conn.execute(
            "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?1, ?2)",
            params![item_id, tag_id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn get_item_tags(conn: &Connection, item_id: &str) -> Result<Vec<Tag>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT t.id, t.media_type, t.namespace, t.name, t.sort_order
             FROM tags t
             JOIN item_tags it ON it.tag_id = t.id
             WHERE it.item_id = ?1
             ORDER BY CASE t.namespace WHEN 'circle' THEN 0 WHEN 'series' THEN 1 ELSE 2 END,
                      t.sort_order ASC, t.id ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![item_id], |r| {
            Ok(Tag {
                id: r.get(0)?,
                media_type: r.get(1)?,
                namespace: r.get(2)?,
                name: r.get(3)?,
                count: 1,
                sort_order: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn create_tag(conn: &Connection, media_type: &str, raw: &str) -> Result<Tag, String> {
    let mt = validate_media_type(media_type)?;
    let (ns, name) = parse_tag_str(raw).ok_or_else(|| "标签不能为空".to_string())?;
    let tag_id = ensure_tag_id(conn, mt, &ns, &name)?;
    get_tag_by_id(conn, tag_id)
}

fn get_tag_by_id(conn: &Connection, tag_id: i64) -> Result<Tag, String> {
    conn.query_row(
        "SELECT t.id, t.media_type, t.namespace, t.name,
                (SELECT COUNT(*) FROM item_tags it JOIN items i ON i.id = it.item_id
                 WHERE it.tag_id = t.id AND i.missing = 0 AND i.parent_id IS NULL AND i.media_type = t.media_type),
                t.sort_order
         FROM tags t WHERE t.id = ?1",
        params![tag_id],
        |r| {
            Ok(Tag {
                id: r.get(0)?,
                media_type: r.get(1)?,
                namespace: r.get(2)?,
                name: r.get(3)?,
                count: r.get(4)?,
                sort_order: r.get(5)?,
            })
        },
    )
    .map_err(|e| format!("未找到标签 {tag_id}: {e}"))
}

pub fn get_item_ids_for_tag(conn: &Connection, tag_id: i64) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare("SELECT item_id FROM item_tags WHERE tag_id = ?1")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![tag_id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn rename_tag(conn: &Connection, tag_id: i64, raw_new: &str) -> Result<(Tag, Vec<String>), String> {
    let (new_ns, new_name) = parse_tag_str(raw_new).ok_or_else(|| "新标签名不能为空".to_string())?;
    let old_tag = get_tag_by_id(conn, tag_id)?;

    let conflict: Option<i64> = conn
        .query_row(
            "SELECT id FROM tags WHERE media_type = ?1 AND namespace = ?2 AND name = ?3 COLLATE NOCASE AND id != ?4",
            params![old_tag.media_type, new_ns, new_name, tag_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if conflict.is_some() {
        return Err("当前分类下已存在同名标签，如需将两个标签合并，请使用「合并」功能".to_string());
    }

    let affected_items = get_item_ids_for_tag(conn, tag_id)?;
    let new_sort_order = if old_tag.namespace != new_ns {
        conn.query_row(
            "SELECT COALESCE(MAX(sort_order), 0) + 1 FROM tags WHERE media_type = ?1 AND namespace = ?2",
            params![old_tag.media_type, new_ns],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|e| e.to_string())?
    } else {
        old_tag.sort_order
    };

    conn.execute(
        "UPDATE tags SET namespace = ?1, name = ?2, sort_order = ?3 WHERE id = ?4",
        params![new_ns, new_name, new_sort_order, tag_id],
    )
    .map_err(|e| format!("重命名标签失败: {e}"))?;

    let now = now_unix();
    for item_id in &affected_items {
        conn.execute(
            "UPDATE items SET updated_at = ?1 WHERE id = ?2",
            params![now, item_id],
        )
        .map_err(|e| e.to_string())?;
    }

    let updated = get_tag_by_id(conn, tag_id)?;
    Ok((updated, affected_items))
}

pub fn merge_tags(
    conn: &Connection,
    source_tag_id: i64,
    target_tag_id: i64,
) -> Result<(Tag, Vec<String>), String> {
    if source_tag_id == target_tag_id {
        return Err("不能将标签合并到自身".to_string());
    }
    let src = get_tag_by_id(conn, source_tag_id)?;
    let dst = get_tag_by_id(conn, target_tag_id)?;
    if src.media_type != dst.media_type {
        return Err("不能跨分类合并标签".to_string());
    }
    let affected_items = get_item_ids_for_tag(conn, source_tag_id)?;

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("开启事务失败: {e}"))?;
    tx.execute(
        "INSERT OR IGNORE INTO item_tags (item_id, tag_id)
         SELECT item_id, ?2 FROM item_tags WHERE tag_id = ?1",
        params![source_tag_id, target_tag_id],
    )
    .map_err(|e| format!("合并标签关联失败: {e}"))?;
    tx.execute("DELETE FROM tags WHERE id = ?1", params![source_tag_id])
        .map_err(|e| format!("删除源标签失败: {e}"))?;

    let now = now_unix();
    for item_id in &affected_items {
        tx.execute(
            "UPDATE items SET updated_at = ?1 WHERE id = ?2",
            params![now, item_id],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| format!("提交合并失败: {e}"))?;

    let updated = get_tag_by_id(conn, target_tag_id)?;
    Ok((updated, affected_items))
}

pub fn delete_tag(conn: &Connection, tag_id: i64) -> Result<Vec<String>, String> {
    let affected_items = get_item_ids_for_tag(conn, tag_id)?;
    conn.execute("DELETE FROM tags WHERE id = ?1", params![tag_id])
        .map_err(|e| format!("删除标签失败: {e}"))?;
    let now = now_unix();
    for item_id in &affected_items {
        conn.execute(
            "UPDATE items SET updated_at = ?1 WHERE id = ?2",
            params![now, item_id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(affected_items)
}

/// 仅在指定分类（media_type + circle / series / tag）内重排 Tag 顺序并持久化，严格禁止跨分类修改。
pub fn reorder_tags(
    conn: &Connection,
    media_type: &str,
    namespace: &str,
    ordered_ids: &[i64],
) -> Result<(), String> {
    let mt = validate_media_type(media_type)?;
    let norm_ns = normalize_tag_namespace(namespace);
    let existing_ids: Vec<i64> = {
        let mut stmt = conn
            .prepare(
                "SELECT id FROM tags WHERE media_type = ?1 AND namespace = ?2 ORDER BY sort_order ASC, id ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![mt, norm_ns], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    let existing_set: std::collections::HashSet<i64> = existing_ids.iter().copied().collect();
    let mut final_order: Vec<i64> = Vec::with_capacity(existing_ids.len());
    let mut seen: std::collections::HashSet<i64> = std::collections::HashSet::new();

    for &id in ordered_ids {
        if existing_set.contains(&id) && seen.insert(id) {
            final_order.push(id);
        }
    }
    for id in existing_ids {
        if seen.insert(id) {
            final_order.push(id);
        }
    }

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("开启排序事务失败: {e}"))?;
    for (idx, tag_id) in final_order.into_iter().enumerate() {
        tx.execute(
            "UPDATE tags SET sort_order = ?1 WHERE id = ?2 AND media_type = ?3 AND namespace = ?4",
            params![(idx as i64) + 1, tag_id, mt, norm_ns],
        )
        .map_err(|e| format!("保存标签排序失败: {e}"))?;
    }
    tx.commit().map_err(|e| format!("提交排序失败: {e}"))?;
    Ok(())
}

pub fn batch_update_item_tags(
    conn: &Connection,
    item_ids: &[String],
    raw_tag: &str,
    mode: &str,
) -> Result<Vec<String>, String> {
    if item_ids.is_empty() {
        return Ok(Vec::new());
    }
    let (ns, name) = parse_tag_str(raw_tag).ok_or_else(|| "标签不能为空".to_string())?;
    let now = now_unix();
    let mut updated_ids = Vec::new();
    let mut tag_id_cache: std::collections::HashMap<String, Option<i64>> =
        std::collections::HashMap::new();

    match mode {
        "add" => {
            let tx = conn
                .unchecked_transaction()
                .map_err(|e| format!("开启批量事务失败: {e}"))?;
            for item_id in item_ids {
                let Ok(mt) = get_item_media_type(&tx, item_id) else {
                    continue;
                };
                let tag_id = if let Some(Some(id)) = tag_id_cache.get(&mt) {
                    *id
                } else {
                    let id = ensure_tag_id(&tx, &mt, &ns, &name)?;
                    tag_id_cache.insert(mt, Some(id));
                    id
                };
                if ns == "circle" {
                    // 社团/作者标签唯一：批量添加新作者时自动替换该条目原有的其他作者标签
                    let removed = tx
                        .execute(
                            "DELETE FROM item_tags
                             WHERE item_id = ?1 AND tag_id != ?2
                               AND tag_id IN (SELECT id FROM tags WHERE namespace = 'circle')",
                            params![item_id, tag_id],
                        )
                        .map_err(|e| e.to_string())?;
                    if removed > 0 {
                        tx.execute(
                            "UPDATE items SET updated_at = ?1 WHERE id = ?2",
                            params![now, item_id],
                        )
                        .map_err(|e| e.to_string())?;
                        if !updated_ids.contains(item_id) {
                            updated_ids.push(item_id.clone());
                        }
                    }
                }
                let inserted = tx
                    .execute(
                        "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?1, ?2)",
                        params![item_id, tag_id],
                    )
                    .map_err(|e| e.to_string())?;
                if inserted > 0 {
                    tx.execute(
                        "UPDATE items SET updated_at = ?1 WHERE id = ?2",
                        params![now, item_id],
                    )
                    .map_err(|e| e.to_string())?;
                    if !updated_ids.contains(item_id) {
                        updated_ids.push(item_id.clone());
                    }
                }
            }
            tx.commit().map_err(|e| format!("提交批量添加失败: {e}"))?;
        }
        "remove" => {
            let tx = conn
                .unchecked_transaction()
                .map_err(|e| format!("开启批量事务失败: {e}"))?;
            for item_id in item_ids {
                let Ok(mt) = get_item_media_type(&tx, item_id) else {
                    continue;
                };
                let tid_opt = if let Some(cached) = tag_id_cache.get(&mt) {
                    *cached
                } else {
                    let found: Option<i64> = tx
                        .query_row(
                            "SELECT id FROM tags WHERE media_type = ?1 AND namespace = ?2 AND name = ?3 COLLATE NOCASE",
                            params![mt, ns, name],
                            |r| r.get(0),
                        )
                        .optional()
                        .map_err(|e| e.to_string())?;
                    tag_id_cache.insert(mt, found);
                    found
                };
                if let Some(tid) = tid_opt {
                    let deleted = tx
                        .execute(
                            "DELETE FROM item_tags WHERE item_id = ?1 AND tag_id = ?2",
                            params![item_id, tid],
                        )
                        .map_err(|e| e.to_string())?;
                    if deleted > 0 {
                        tx.execute(
                            "UPDATE items SET updated_at = ?1 WHERE id = ?2",
                            params![now, item_id],
                        )
                        .map_err(|e| e.to_string())?;
                        updated_ids.push(item_id.clone());
                    }
                }
            }
            tx.commit().map_err(|e| format!("提交批量移除失败: {e}"))?;
        }
        other => return Err(format!("不支持的批量操作模式: {other}")),
    }

    Ok(updated_ids)
}

pub fn toggle_item_tag(
    conn: &Connection,
    paths: &AppPaths,
    item_id: &str,
    raw_tag: &str,
) -> Result<Item, String> {
    let media_type = get_item_media_type(conn, item_id)?;
    let tag = create_tag(conn, &media_type, raw_tag)?;
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM item_tags WHERE item_id = ?1 AND tag_id = ?2",
            params![item_id, tag.id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if exists > 0 {
        conn.execute(
            "DELETE FROM item_tags WHERE item_id = ?1 AND tag_id = ?2",
            params![item_id, tag.id],
        )
        .map_err(|e| e.to_string())?;
    } else {
        // 每部作品只有一个社团/作者标签：添加新社团/作者时自动替换原有的，避免出现两个作者标签
        if tag.namespace == "circle" {
            conn.execute(
                "DELETE FROM item_tags
                 WHERE item_id = ?1 AND tag_id != ?2
                   AND tag_id IN (SELECT id FROM tags WHERE namespace = 'circle')",
                params![item_id, tag.id],
            )
            .map_err(|e| e.to_string())?;
        }
        conn.execute(
            "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?1, ?2)",
            params![item_id, tag.id],
        )
        .map_err(|e| e.to_string())?;
    }
    let now = now_unix();
    conn.execute(
        "UPDATE items SET updated_at = ?1 WHERE id = ?2",
        params![now, item_id],
    )
    .map_err(|e| e.to_string())?;
    get_item(conn, paths, item_id)
}

pub fn list_tags(conn: &Connection, media_type: Option<&str>) -> Result<Vec<Tag>, String> {
    // 标签按 media_type 严格隔离：切换分区时只展示该分区自己的标签（含尚未关联资源的自建空标签）
    let sql = if media_type.is_some() {
        "SELECT t.id, t.media_type, t.namespace, t.name,
                COUNT(CASE WHEN i.missing = 0 AND i.parent_id IS NULL AND i.media_type = t.media_type THEN 1 END) as cnt,
                t.sort_order
         FROM tags t
         LEFT JOIN item_tags it ON it.tag_id = t.id
         LEFT JOIN items i ON i.id = it.item_id
         WHERE t.media_type = ?1
         GROUP BY t.id
         ORDER BY CASE t.namespace WHEN 'circle' THEN 0 WHEN 'series' THEN 1 ELSE 2 END,
                  t.sort_order ASC, t.id ASC"
    } else {
        "SELECT t.id, t.media_type, t.namespace, t.name,
                COUNT(CASE WHEN i.missing = 0 AND i.parent_id IS NULL AND i.media_type = t.media_type THEN 1 END) as cnt,
                t.sort_order
         FROM tags t
         LEFT JOIN item_tags it ON it.tag_id = t.id
         LEFT JOIN items i ON i.id = it.item_id
         GROUP BY t.id
         ORDER BY t.media_type ASC,
                  CASE t.namespace WHEN 'circle' THEN 0 WHEN 'series' THEN 1 ELSE 2 END,
                  t.sort_order ASC, t.id ASC"
    };
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let map_tag = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Tag> {
        Ok(Tag {
            id: r.get(0)?,
            media_type: r.get(1)?,
            namespace: r.get(2)?,
            name: r.get(3)?,
            count: r.get(4)?,
            sort_order: r.get(5)?,
        })
    };
    let rows = if let Some(mt) = media_type {
        stmt.query_map(params![mt], map_tag)
    } else {
        stmt.query_map([], map_tag)
    }
    .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

pub fn parse_search_tokens(raw: &str) -> (Vec<String>, Vec<(String, String)>) {
    let mut free_terms = Vec::new();
    let mut ns_terms = Vec::new();
    for token in raw.split_whitespace() {
        if let Some((ns, val)) = token.split_once(':') {
            let val = val.trim().to_string();
            if parse_known_namespace(ns).is_some() && !val.is_empty() {
                ns_terms.push((ns.trim().to_lowercase(), val));
                continue;
            }
        }
        free_terms.push(token.to_string());
    }
    (free_terms, ns_terms)
}

pub fn query_items(
    conn: &Connection,
    paths: &AppPaths,
    q: &ItemQuery,
) -> Result<Vec<Item>, String> {
    let mut where_clauses = Vec::new();
    let mut args: Vec<rusqlite::types::Value> = Vec::new();

    if !q.include_missing.unwrap_or(false) {
        where_clauses.push("i.missing = 0".to_string());
    }
    where_clauses.push("i.parent_id IS NULL".to_string());
    if let Some(mt) = &q.media_type {
        if !mt.is_empty() && mt != "all" {
            where_clauses.push("i.media_type = ?".to_string());
            args.push(mt.clone().into());
        }
    }
    if let Some(cat) = &q.category {
        if !cat.is_empty() && cat != "all" {
            where_clauses.push("IFNULL(i.category, '') = ?".to_string());
            args.push(cat.clone().into());
        }
    }
    if let Some(lib_id) = q.library_id {
        where_clauses.push("i.library_id = ?".to_string());
        args.push(lib_id.into());
    }

    if let Some(rating_filter) = q.rating_filter.as_deref() {
        match rating_filter {
            "5" => where_clauses.push("IFNULL(i.rating, 0) >= 5.0".to_string()),
            "4" => where_clauses.push("(i.rating >= 4.0 AND i.rating < 5.0)".to_string()),
            "3" => where_clauses.push("(i.rating >= 3.0 AND i.rating < 4.0)".to_string()),
            "2" => where_clauses.push("(i.rating >= 2.0 AND i.rating < 3.0)".to_string()),
            "1" => where_clauses.push("(i.rating >= 1.0 AND i.rating < 2.0)".to_string()),
            "4plus" => where_clauses.push("IFNULL(i.rating, 0) >= 4.0".to_string()),
            "3plus" => where_clauses.push("IFNULL(i.rating, 0) >= 3.0".to_string()),
            "rated" => where_clauses.push("i.rating IS NOT NULL AND i.rating > 0".to_string()),
            "unrated" => where_clauses.push("(i.rating IS NULL OR i.rating <= 0)".to_string()),
            _ => {}
        }
    }
    if let Some(cleared_filter) = q.cleared_filter.as_deref() {
        match cleared_filter {
            "cleared" => where_clauses.push("i.is_cleared = 1".to_string()),
            "uncleared" => where_clauses.push("i.is_cleared = 0".to_string()),
            _ => {}
        }
    }
    if q.untagged_only.unwrap_or(false) {
        where_clauses.push(
            "NOT EXISTS (SELECT 1 FROM item_tags it WHERE it.item_id = i.id)".to_string(),
        );
    }
    if let Some(review_filter) = q.review_filter.as_deref() {
        match review_filter {
            "has_review" => where_clauses.push("TRIM(IFNULL(i.summary, '')) != ''".to_string()),
            "no_review" => where_clauses.push("TRIM(IFNULL(i.summary, '')) = ''".to_string()),
            _ => {}
        }
    }

    let mut tag_filters = q.tag_filters.clone();
    if let Some(search) = &q.search {
        let (free_terms, ns_terms) = parse_search_tokens(search);
        for term in free_terms {
            let like = format!("%{term}%");
            where_clauses.push(
                "(i.title LIKE ? OR IFNULL(i.summary,'') LIKE ? OR IFNULL(i.external_code,'') LIKE ? OR i.rel_path LIKE ? OR EXISTS (SELECT 1 FROM item_tags it JOIN tags t ON t.id = it.tag_id WHERE it.item_id = i.id AND t.name LIKE ?))"
                    .to_string(),
            );
            args.push(like.clone().into());
            args.push(like.clone().into());
            args.push(like.clone().into());
            args.push(like.clone().into());
            args.push(like.into());
        }
        for (ns, val) in ns_terms {
            tag_filters.push(format!("{ns}:{val}"));
        }
    }

    for raw in tag_filters {
        if let Some((ns, name)) = parse_tag_str(&raw) {
            where_clauses.push(
                "EXISTS (
                    SELECT 1 FROM item_tags it
                    JOIN tags t ON t.id = it.tag_id
                    WHERE it.item_id = i.id AND t.media_type = i.media_type AND t.namespace = ? AND t.name = ? COLLATE NOCASE
                )"
                .to_string(),
            );
            args.push(ns.into());
            args.push(name.into());
        }
    }

    let where_sql = if where_clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", where_clauses.join(" AND "))
    };

    let order_sql = match q.sort_by.as_deref() {
        Some("default") => "CASE WHEN (SELECT MIN(t.name) FROM item_tags it JOIN tags t ON t.id = it.tag_id WHERE it.item_id = i.id AND t.namespace = 'circle') IS NULL THEN 1 ELSE 0 END ASC, LOWER(COALESCE((SELECT MIN(t.name) FROM item_tags it JOIN tags t ON t.id = it.tag_id WHERE it.item_id = i.id AND t.namespace = 'circle'), '')) ASC, i.title COLLATE NOCASE ASC",
        Some("manual") => "CASE WHEN i.sort_order > 0 THEN 0 ELSE 1 END ASC, i.sort_order ASC, MAX(i.updated_at, i.created_at) DESC, i.title COLLATE NOCASE ASC",
        Some("title_asc") => "i.title COLLATE NOCASE ASC",
        Some("title_desc") => "i.title COLLATE NOCASE DESC",
        Some("size_desc") => "i.file_size DESC",
        Some("recent_open") => "IFNULL(i.last_opened_at, 0) DESC, MAX(i.updated_at, i.created_at) DESC",
        Some("created_desc") | Some("updated_desc") => "MAX(i.updated_at, i.created_at) DESC, i.title COLLATE NOCASE ASC",
        Some("rating_desc") => "IFNULL(i.rating, -1) DESC, i.title COLLATE NOCASE ASC",
        Some("play_time_desc") => "i.play_time_sec DESC, i.title COLLATE NOCASE ASC",
        _ => "MAX(i.updated_at, i.created_at) DESC, i.title COLLATE NOCASE ASC",
    };

    let limit = q.limit.unwrap_or(500).clamp(1, 5000);
    let offset = q.offset.unwrap_or(0).max(0);

    let sql = format!(
        "SELECT i.id, i.library_id, l.drive_letter, l.volume_serial, l.rel_root, i.media_type,
                i.category, i.title, i.sort_title, i.rel_path, i.is_archive, i.archive_group,
                i.external_code, i.file_size, i.file_count, i.mtime, i.cover_rel, i.cover_crop_json,
                i.launch_target, i.launch_args, i.release_date, i.rating, i.summary, i.meta_source,
                i.meta_source_id, i.play_count, i.play_time_sec, i.last_opened_at, i.progress_json, i.created_at,
                i.updated_at, i.missing, i.is_collection, i.parent_id, i.volume_count, i.is_cleared
         FROM items i
         JOIN libraries l ON l.id = i.library_id
         {where_sql}
         ORDER BY {order_sql}
         LIMIT {limit} OFFSET {offset}"
    );

    let mut stmt = conn.prepare(&sql).map_err(|e| format!("查询失败: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(args), |r| {
            let cover_rel: Option<String> = r.get(16)?;
            let cover_abs = cover_rel
                .as_deref()
                .map(|rel| paths.covers_dir.join(rel).to_string_lossy().into_owned());
            Ok(Item {
                id: r.get(0)?,
                library_id: r.get(1)?,
                library_drive_letter: r.get(2)?,
                library_volume_serial: r.get(3)?,
                library_rel_root: r.get(4)?,
                media_type: r.get(5)?,
                category: r.get(6)?,
                title: r.get(7)?,
                sort_title: r.get(8)?,
                rel_path: r.get(9)?,
                is_archive: r.get::<_, i64>(10)? != 0,
                archive_group: r.get(11)?,
                external_code: r.get(12)?,
                file_size: r.get(13)?,
                file_count: r.get(14)?,
                mtime: r.get(15)?,
                cover_rel,
                cover_abs,
                cover_crop_json: r.get(17)?,
                launch_target: r.get(18)?,
                launch_args: r.get(19)?,
                release_date: r.get(20)?,
                rating: r.get(21)?,
                summary: r.get(22)?,
                meta_source: r.get(23)?,
                meta_source_id: r.get(24)?,
                play_count: r.get(25)?,
                play_time_sec: r.get(26)?,
                last_opened_at: r.get(27)?,
                progress_json: r.get(28)?,
                created_at: r.get(29)?,
                updated_at: r.get(30)?,
                missing: r.get::<_, i64>(31)? != 0,
                is_collection: r.get::<_, i64>(32)? != 0,
                parent_id: r.get(33)?,
                volume_count: r.get(34)?,
                is_cleared: r.get::<_, i64>(35)? != 0,
                tags: Vec::new(),
            })
        })
        .map_err(|e| format!("映射结果失败: {e}"))?;

    let mut items = rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    batch_load_item_tags(conn, &mut items)?;
    Ok(items)
}

/// 批量加载所有条目的标签，消除列表查询 N+1 SQL 瓶颈。
fn batch_load_item_tags(conn: &Connection, items: &mut [Item]) -> Result<(), String> {
    if items.is_empty() {
        return Ok(());
    }
    let idx_map: std::collections::HashMap<String, usize> = items
        .iter()
        .enumerate()
        .map(|(i, it)| (it.id.clone(), i))
        .collect();
    let mut stmt = conn
        .prepare(
            "SELECT it.item_id, t.id, t.media_type, t.namespace, t.name, t.sort_order
             FROM item_tags it
             JOIN tags t ON t.id = it.tag_id
             ORDER BY CASE t.namespace WHEN 'circle' THEN 0 WHEN 'series' THEN 1 ELSE 2 END,
                      t.sort_order ASC, t.id ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                Tag {
                    id: r.get(1)?,
                    media_type: r.get(2)?,
                    namespace: r.get(3)?,
                    name: r.get(4)?,
                    count: 1,
                    sort_order: r.get(5)?,
                },
            ))
        })
        .map_err(|e| e.to_string())?;
    for row in rows {
        let (item_id, tag) = row.map_err(|e| e.to_string())?;
        if let Some(&idx) = idx_map.get(&item_id) {
            items[idx].tags.push(tag);
        }
    }
    Ok(())
}

pub fn get_item(conn: &Connection, paths: &AppPaths, item_id: &str) -> Result<Item, String> {
    let mut item = conn
        .query_row(
            "SELECT i.id, i.library_id, l.drive_letter, l.volume_serial, l.rel_root, i.media_type,
                    i.category, i.title, i.sort_title, i.rel_path, i.is_archive, i.archive_group,
                    i.external_code, i.file_size, i.file_count, i.mtime, i.cover_rel, i.cover_crop_json,
                    i.launch_target, i.launch_args, i.release_date, i.rating, i.summary, i.meta_source,
                    i.meta_source_id, i.play_count, i.play_time_sec, i.last_opened_at, i.progress_json, i.created_at,
                    i.updated_at, i.missing, i.is_collection, i.parent_id, i.volume_count, i.is_cleared
             FROM items i
             JOIN libraries l ON l.id = i.library_id
             WHERE i.id = ?1",
            params![item_id],
            |r| {
                let cover_rel: Option<String> = r.get(16)?;
                let cover_abs = cover_rel
                    .as_deref()
                    .map(|rel| paths.covers_dir.join(rel).to_string_lossy().into_owned());
                Ok(Item {
                    id: r.get(0)?,
                    library_id: r.get(1)?,
                    library_drive_letter: r.get(2)?,
                    library_volume_serial: r.get(3)?,
                    library_rel_root: r.get(4)?,
                    media_type: r.get(5)?,
                    category: r.get(6)?,
                    title: r.get(7)?,
                    sort_title: r.get(8)?,
                    rel_path: r.get(9)?,
                    is_archive: r.get::<_, i64>(10)? != 0,
                    archive_group: r.get(11)?,
                    external_code: r.get(12)?,
                    file_size: r.get(13)?,
                    file_count: r.get(14)?,
                    mtime: r.get(15)?,
                    cover_rel,
                    cover_abs,
                    cover_crop_json: r.get(17)?,
                    launch_target: r.get(18)?,
                    launch_args: r.get(19)?,
                    release_date: r.get(20)?,
                    rating: r.get(21)?,
                    summary: r.get(22)?,
                    meta_source: r.get(23)?,
                    meta_source_id: r.get(24)?,
                    play_count: r.get(25)?,
                    play_time_sec: r.get(26)?,
                    last_opened_at: r.get(27)?,
                    progress_json: r.get(28)?,
                    created_at: r.get(29)?,
                    updated_at: r.get(30)?,
                    missing: r.get::<_, i64>(31)? != 0,
                    is_collection: r.get::<_, i64>(32)? != 0,
                    parent_id: r.get(33)?,
                    volume_count: r.get(34)?,
                    is_cleared: r.get::<_, i64>(35)? != 0,
                    tags: Vec::new(),
                })
            },
        )
        .map_err(|e| format!("未找到资源 {item_id}: {e}"))?;
    item.tags = get_item_tags(conn, &item.id)?;
    Ok(item)
}

pub fn update_item(
    conn: &Connection,
    paths: &AppPaths,
    item_id: &str,
    upd: &ItemUpdate,
) -> Result<Item, String> {
    let now = now_unix();
    if let Some(title) = &upd.title {
        conn.execute(
            "UPDATE items SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![title.trim(), now, item_id],
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(cat) = &upd.category {
        let v = if cat.trim().is_empty() {
            None
        } else {
            Some(cat.trim().to_string())
        };
        conn.execute(
            "UPDATE items SET category = ?1, updated_at = ?2 WHERE id = ?3",
            params![v, now, item_id],
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(code) = &upd.external_code {
        let v = if code.trim().is_empty() {
            None
        } else {
            Some(code.trim().to_string())
        };
        conn.execute(
            "UPDATE items SET external_code = ?1, updated_at = ?2 WHERE id = ?3",
            params![v, now, item_id],
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(date) = &upd.release_date {
        let v = if date.trim().is_empty() {
            None
        } else {
            Some(date.trim().to_string())
        };
        conn.execute(
            "UPDATE items SET release_date = ?1, updated_at = ?2 WHERE id = ?3",
            params![v, now, item_id],
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(rating) = upd.rating {
        let v = if rating <= 0.0 { None } else { Some(rating.clamp(1.0, 5.0)) };
        conn.execute(
            "UPDATE items SET rating = ?1, updated_at = ?2 WHERE id = ?3",
            params![v, now, item_id],
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(summary) = &upd.summary {
        conn.execute(
            "UPDATE items SET summary = ?1, updated_at = ?2 WHERE id = ?3",
            params![summary, now, item_id],
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(lt) = &upd.launch_target {
        conn.execute(
            "UPDATE items SET launch_target = ?1, updated_at = ?2 WHERE id = ?3",
            params![lt.trim(), now, item_id],
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(la) = &upd.launch_args {
        conn.execute(
            "UPDATE items SET launch_args = ?1, updated_at = ?2 WHERE id = ?3",
            params![la.trim(), now, item_id],
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(secs) = upd.play_time_sec {
        let clamped = secs.max(0);
        conn.execute(
            "UPDATE items SET play_time_sec = ?1, updated_at = ?2 WHERE id = ?3",
            params![clamped, now, item_id],
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(tags) = &upd.tags {
        set_item_tags(conn, item_id, tags)?;
        conn.execute(
            "UPDATE items SET updated_at = ?1 WHERE id = ?2",
            params![now, item_id],
        )
        .map_err(|e| e.to_string())?;
    }
    get_item(conn, paths, item_id)
}

pub fn record_open(conn: &Connection, item_id: &str) -> Result<(), String> {
    let now = now_unix();
    conn.execute(
        "UPDATE items SET play_count = play_count + 1, last_opened_at = ?1 WHERE id = ?2",
        params![now, item_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn add_play_time(conn: &Connection, item_id: &str, delta_sec: i64) -> Result<i64, String> {
    if delta_sec <= 0 {
        return conn
            .query_row(
                "SELECT play_time_sec FROM items WHERE id = ?1",
                params![item_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string());
    }
    let now = now_unix();
    conn.execute(
        "UPDATE items SET play_time_sec = play_time_sec + ?1, last_opened_at = ?2 WHERE id = ?3",
        params![delta_sec, now, item_id],
    )
    .map_err(|e| e.to_string())?;
    conn.query_row(
        "SELECT play_time_sec FROM items WHERE id = ?1",
        params![item_id],
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}

/// 持久化同类型资源的自定义拖拽顺序（如小说列表）
pub fn reorder_items(
    conn: &Connection,
    media_type: &str,
    ordered_ids: &[String],
) -> Result<(), String> {
    let existing_ids: Vec<String> = {
        let mut stmt = conn
            .prepare(
                "SELECT id FROM items WHERE media_type = ?1
                 ORDER BY CASE WHEN sort_order > 0 THEN 0 ELSE 1 END ASC, sort_order ASC, updated_at DESC, title COLLATE NOCASE ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![media_type], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    let existing_set: std::collections::HashSet<String> = existing_ids.iter().cloned().collect();
    let mut final_order: Vec<String> = Vec::with_capacity(existing_ids.len());
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    for id in ordered_ids {
        if existing_set.contains(id) && seen.insert(id.clone()) {
            final_order.push(id.clone());
        }
    }
    for id in existing_ids {
        if seen.insert(id.clone()) {
            final_order.push(id);
        }
    }

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("开启条目排序事务失败: {e}"))?;
    for (idx, item_id) in final_order.into_iter().enumerate() {
        tx.execute(
            "UPDATE items SET sort_order = ?1 WHERE id = ?2 AND media_type = ?3",
            params![(idx as i64) + 1, item_id, media_type],
        )
        .map_err(|e| format!("更新条目顺序失败: {e}"))?;
    }
    tx.commit().map_err(|e| format!("提交条目排序失败: {e}"))?;
    Ok(())
}

pub fn save_item_progress(
    conn: &Connection,
    item_id: &str,
    progress_json: &str,
) -> Result<(), String> {
    let now = now_unix();
    conn.execute(
        "UPDATE items SET progress_json = ?1, last_opened_at = ?2 WHERE id = ?3",
        params![progress_json, now, item_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn set_item_rating(
    conn: &Connection,
    paths: &AppPaths,
    item_id: &str,
    rating: Option<f64>,
) -> Result<Item, String> {
    let now = now_unix();
    let v = rating.filter(|r| *r > 0.0).map(|r| r.clamp(1.0, 5.0));
    conn.execute(
        "UPDATE items SET rating = ?1, updated_at = ?2 WHERE id = ?3",
        params![v, now, item_id],
    )
    .map_err(|e| e.to_string())?;
    get_item(conn, paths, item_id)
}

pub fn set_item_cleared(
    conn: &Connection,
    paths: &AppPaths,
    item_id: &str,
    cleared: bool,
) -> Result<Item, String> {
    let now = now_unix();
    conn.execute(
        "UPDATE items SET is_cleared = ?1, updated_at = ?2 WHERE id = ?3",
        params![if cleared { 1 } else { 0 }, now, item_id],
    )
    .map_err(|e| e.to_string())?;
    get_item(conn, paths, item_id)
}

pub fn update_item_cover(
    conn: &Connection,
    item_id: &str,
    cover_rel: Option<&str>,
) -> Result<(), String> {
    let now = now_unix();
    conn.execute(
        "UPDATE items SET cover_rel = ?1, updated_at = ?2 WHERE id = ?3",
        params![cover_rel, now, item_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn update_item_cover_with_crop(
    conn: &Connection,
    item_id: &str,
    cover_rel: Option<&str>,
    cover_crop_json: Option<&str>,
) -> Result<(), String> {
    let now = now_unix();
    conn.execute(
        "UPDATE items SET cover_rel = ?1, cover_crop_json = ?2, updated_at = ?3 WHERE id = ?4",
        params![cover_rel, cover_crop_json, now, item_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn get_item_cover_rel(conn: &Connection, item_id: &str) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT cover_rel FROM items WHERE id = ?1",
        params![item_id],
        |r| r.get(0),
    )
    .optional()
    .map(|opt| opt.flatten())
    .map_err(|e| e.to_string())
}

pub fn find_item_id_by_path(
    conn: &Connection,
    library_id: i64,
    rel_path: &str,
) -> Result<Option<(String, i64, i64, Option<String>)>, String> {
    conn.query_row(
        "SELECT id, mtime, file_size, cover_rel FROM items WHERE library_id = ?1 AND rel_path = ?2",
        params![library_id, rel_path],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .optional()
    .map_err(|e| e.to_string())
}

pub fn item_exists(conn: &Connection, item_id: &str) -> Result<bool, String> {
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM items WHERE id = ?1",
            params![item_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(count > 0)
}

pub fn get_item_scan_state(
    conn: &Connection,
    item_id: &str,
) -> Result<Option<(i64, String, i64, i64, i64, Option<String>)>, String> {
    conn.query_row(
        "SELECT library_id, rel_path, file_size, file_count, mtime, cover_rel FROM items WHERE id = ?1",
        params![item_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// 读取普通文件夹型多卷漫画保存的自定义卷顺序（卷名列表）。
pub fn get_item_volume_order(conn: &Connection, item_id: &str) -> Result<Vec<String>, String> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT volume_order_json FROM items WHERE id = ?1",
            params![item_id],
            |r| r.get(0),
        )
        .optional()
        .map(|opt| opt.flatten())
        .map_err(|e| e.to_string())?;
    Ok(raw
        .as_deref()
        .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .unwrap_or_default())
}

/// 检查某多卷漫画/合集是否已被用户手动拖动锁定顺序。
pub fn is_volume_order_locked(conn: &Connection, item_id: &str) -> Result<bool, String> {
    let v: Option<i64> = conn
        .query_row(
            "SELECT volume_order_locked FROM items WHERE id = ?1",
            params![item_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(v.unwrap_or(0) != 0)
}

/// 持久化普通文件夹型多卷漫画的自定义卷顺序（用户手动拖动，标记锁定）。
pub fn set_item_volume_order(
    conn: &Connection,
    item_id: &str,
    ordered_names: &[String],
) -> Result<(), String> {
    let json = serde_json::to_string(ordered_names).map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE items SET volume_order_json = ?1, volume_order_locked = 1 WHERE id = ?2",
        params![json, item_id],
    )
    .map_err(|e| format!("保存文件夹分卷顺序失败: {e}"))?;
    Ok(())
}

/// 自动纠正未锁定文件夹型多卷漫画的卷顺序（不设置锁定标记）。
pub fn set_item_volume_order_auto(
    conn: &Connection,
    item_id: &str,
    ordered_names: &[String],
) -> Result<(), String> {
    let json = serde_json::to_string(ordered_names).map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE items SET volume_order_json = ?1 WHERE id = ?2",
        params![json, item_id],
    )
    .map_err(|e| format!("自动保存文件夹分卷顺序失败: {e}"))?;
    Ok(())
}

/// 更新普通漫画文件夹的内置压缩包卷数（0/1 表示单卷或纯散图文件夹）。
pub fn update_item_volume_count(
    conn: &Connection,
    item_id: &str,
    volume_count: i64,
) -> Result<(), String> {
    conn.execute(
        "UPDATE items SET volume_count = ?1 WHERE id = ?2",
        params![volume_count.max(0), item_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 将多张单卷漫画卡片合并为一个虚拟合集卡片（绝不修改/移动硬盘文件）。
pub fn create_comic_collection(
    conn: &Connection,
    paths: &AppPaths,
    item_ids: &[String],
    title: &str,
) -> Result<Item, String> {
    let mut unique_ids = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for id in item_ids {
        if seen.insert(id.clone()) {
            unique_ids.push(id.clone());
        }
    }
    if unique_ids.len() < 2 {
        return Err("至少选择 2 本漫画才能合并为合集".to_string());
    }

    let mut children: Vec<Item> = Vec::with_capacity(unique_ids.len());
    for id in &unique_ids {
        let item = get_item(conn, paths, id)?;
        if item.media_type != "comic" {
            return Err("只能合并漫画类型的资源".to_string());
        }
        if item.is_collection {
            return Err("不能将已有合集再次嵌套合并，请先拆分后再重新合并".to_string());
        }
        if item.parent_id.is_some() {
            return Err("所选漫画已属于其他合集".to_string());
        }
        children.push(item);
    }

    children.sort_by(|a, b| {
        crate::scanner::comic_volume_sort_cmp(&a.title, &a.rel_path, &b.title, &b.rel_path)
    });
    let first = &children[0];
    let collection_id = uuid::Uuid::new_v4().to_string();
    let clean_title = if title.trim().is_empty() {
        first.title.clone()
    } else {
        title.trim().to_string()
    };
    let rel_path = format!("__collection__/{collection_id}");
    let now = now_unix();
    let total_size: i64 = children.iter().map(|c| c.file_size.max(0)).sum();
    let vol_count = children.len() as i64;
    let max_rating = children
        .iter()
        .filter_map(|c| c.rating)
        .fold(None::<f64>, |acc, r| Some(acc.map_or(r, |a| a.max(r))));

    // 复制首卷封面给合集独立使用，避免以后重裁/更换合集封面影响子卷原备份
    let mut cover_rel: Option<String> = None;
    let mut cover_crop_json: Option<String> = None;
    if let Some(src_rel) = first.cover_rel.as_deref() {
        let src_path = paths.covers_dir.join(src_rel);
        if src_path.is_file() {
            let dst_rel = format!("{collection_id}.webp");
            let dst_path = paths.covers_dir.join(&dst_rel);
            if fs::copy(&src_path, &dst_path).is_ok() {
                cover_rel = Some(dst_rel);
                cover_crop_json = first.cover_crop_json.clone();
            }
        }
    }
    if cover_rel.is_none() {
        if let Ok(lib_root) = paths.resolve_library_root(
            first.library_drive_letter.as_deref(),
            first.library_volume_serial.as_deref(),
            &first.library_rel_root,
        ) {
            if let Ok(first_abs) = crate::portable::safe_join_rel(&lib_root, &first.rel_path) {
                let first_order = get_item_volume_order(conn, &first.id).unwrap_or_default();
                if let Some((rel, crop)) = crate::scanner::extract_cover_for_item_with_order(
                    &first_abs,
                    "comic",
                    first_abs.is_file(),
                    &collection_id,
                    paths,
                    None,
                    &first_order,
                ) {
                    cover_rel = Some(rel);
                    cover_crop_json = crop;
                }
            }
        }
    }

    // 汇总子卷所有不重复标签
    let mut merged_tags: Vec<String> = Vec::new();
    let mut tag_seen = std::collections::HashSet::new();
    let mut has_circle = false;
    for child in &children {
        for t in &child.tags {
            if t.namespace == "circle" {
                has_circle = true;
            }
            let formatted = if t.namespace == "tag" {
                t.name.clone()
            } else {
                format!("{}:{}", t.namespace, t.name)
            };
            if tag_seen.insert(formatted.to_lowercase()) {
                merged_tags.push(formatted);
            }
        }
    }
    // 若子卷尚未打作者 Tag，自动从子卷标题/文件名中识别 `[作者]` 补齐到合集卡片
    if !has_circle {
        for child in &children {
            let detected = crate::scanner::parse_comic_title_and_author(&child.title)
                .1
                .or_else(|| {
                    let stem = std::path::Path::new(&child.rel_path)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&child.rel_path);
                    crate::scanner::parse_comic_title_and_author(stem).1
                });
            if let Some(author) = detected {
                let raw = format!("circle:{author}");
                if tag_seen.insert(raw.to_lowercase()) {
                    merged_tags.push(raw);
                    break;
                }
            }
        }
    }

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("开启合并合集事务失败: {e}"))?;
    tx.execute(
        "INSERT INTO items (
            id, library_id, media_type, category, title, rel_path, is_archive, archive_group,
            external_code, file_size, file_count, mtime, cover_rel, cover_crop_json,
            release_date, rating, summary, meta_source, created_at, updated_at, missing,
            is_collection, parent_id, volume_order, volume_count
        ) VALUES (
            ?1, ?2, 'comic', NULL, ?3, ?4, 0, NULL,
            NULL, ?5, ?6, ?7, ?8, ?9,
            NULL, ?10, NULL, 'local', ?7, ?7, 0,
            1, NULL, 0, ?6
        )",
        params![
            collection_id,
            first.library_id,
            clean_title,
            rel_path,
            total_size,
            vol_count,
            now,
            cover_rel,
            cover_crop_json,
            max_rating,
        ],
    )
    .map_err(|e| format!("创建合集记录失败: {e}"))?;

    for (idx, child) in children.iter().enumerate() {
        tx.execute(
            "UPDATE items SET parent_id = ?1, volume_order = ?2 WHERE id = ?3",
            params![collection_id, (idx as i64) + 1, child.id],
        )
        .map_err(|e| format!("关联子卷失败: {e}"))?;
    }
    tx.commit().map_err(|e| format!("提交合并合集失败: {e}"))?;

    if !merged_tags.is_empty() {
        set_item_tags(conn, &collection_id, &merged_tags)?;
    }

    get_item(conn, paths, &collection_id)
}

/// 获取某个虚拟合集下的所有未丢失子卷（按用户排序）。
pub fn get_collection_volumes(
    conn: &Connection,
    paths: &AppPaths,
    collection_id: &str,
) -> Result<Vec<Item>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id FROM items
             WHERE parent_id = ?1 AND missing = 0
             ORDER BY volume_order ASC, rel_path COLLATE NOCASE ASC",
        )
        .map_err(|e| e.to_string())?;
    let ids: Vec<String> = stmt
        .query_map(params![collection_id], |r| r.get(0))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if let Ok(item) = get_item(conn, paths, &id) {
            out.push(item);
        }
    }
    Ok(out)
}

/// 调整合集内各分卷的先后顺序（用户手动拖动，标记锁定）。
pub fn reorder_collection_volumes(
    conn: &Connection,
    collection_id: &str,
    ordered_child_ids: &[String],
) -> Result<(), String> {
    reorder_collection_volumes_inner(conn, collection_id, ordered_child_ids, true)
}

/// 刷新时自动纠正未锁定合集的分卷顺序（不设置锁定标记）。
pub fn reorder_collection_volumes_auto(
    conn: &Connection,
    collection_id: &str,
    ordered_child_ids: &[String],
) -> Result<(), String> {
    reorder_collection_volumes_inner(conn, collection_id, ordered_child_ids, false)
}

fn reorder_collection_volumes_inner(
    conn: &Connection,
    collection_id: &str,
    ordered_child_ids: &[String],
    lock_order: bool,
) -> Result<(), String> {
    let existing: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT id FROM items WHERE parent_id = ?1 ORDER BY volume_order ASC, rel_path COLLATE NOCASE ASC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![collection_id], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    let existing_set: std::collections::HashSet<String> = existing.iter().cloned().collect();
    let mut final_order = Vec::with_capacity(existing.len());
    let mut seen = std::collections::HashSet::new();
    for id in ordered_child_ids {
        if existing_set.contains(id) && seen.insert(id.clone()) {
            final_order.push(id.clone());
        }
    }
    for id in existing {
        if seen.insert(id.clone()) {
            final_order.push(id);
        }
    }

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("开启分卷排序事务失败: {e}"))?;
    for (idx, child_id) in final_order.into_iter().enumerate() {
        tx.execute(
            "UPDATE items SET volume_order = ?1 WHERE id = ?2 AND parent_id = ?3",
            params![(idx as i64) + 1, child_id, collection_id],
        )
        .map_err(|e| format!("更新分卷顺序失败: {e}"))?;
    }
    if lock_order {
        tx.execute(
            "UPDATE items SET volume_order_locked = 1 WHERE id = ?1",
            params![collection_id],
        )
        .map_err(|e| format!("锁定合集分卷顺序失败: {e}"))?;
    }
    tx.commit().map_err(|e| format!("提交分卷排序失败: {e}"))?;
    Ok(())
}

/// 将虚拟合集拆分为独立单卷卡片（绝不删除子卷或硬盘文件）。
pub fn split_comic_collection(conn: &Connection, collection_id: &str) -> Result<usize, String> {
    let is_col: Option<i64> = conn
        .query_row(
            "SELECT is_collection FROM items WHERE id = ?1",
            params![collection_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if is_col != Some(1) {
        return Err("该条目不是可拆分的合并合集".to_string());
    }

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("开启拆分事务失败: {e}"))?;
    let restored = tx
        .execute(
            "UPDATE items SET parent_id = NULL, volume_order = 0 WHERE parent_id = ?1",
            params![collection_id],
        )
        .map_err(|e| format!("解除子卷关联失败: {e}"))?;
    tx.execute("DELETE FROM items WHERE id = ?1", params![collection_id])
        .map_err(|e| format!("删除合集外壳失败: {e}"))?;
    tx.commit().map_err(|e| format!("提交拆分失败: {e}"))?;
    Ok(restored)
}

/// 将新的未归组单卷漫画追加到已有合集末尾（不修改/移动硬盘文件，保留已有分卷自定义顺序）。
pub fn append_comic_volumes_to_collection(
    conn: &Connection,
    paths: &AppPaths,
    collection_id: &str,
    item_ids: &[String],
) -> Result<Item, String> {
    let collection = get_item(conn, paths, collection_id)?;
    if !collection.is_collection {
        return Err("目标条目不是可追加分卷的合集".to_string());
    }

    let existing_children = get_collection_volumes(conn, paths, collection_id)?;
    let existing_set: std::collections::HashSet<String> =
        existing_children.iter().map(|c| c.id.clone()).collect();

    let mut to_add: Vec<Item> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for id in item_ids {
        if existing_set.contains(id) || !seen.insert(id.clone()) {
            continue;
        }
        let item = get_item(conn, paths, id)?;
        if item.media_type != "comic" {
            return Err("只能将漫画条目追加到漫画合集".to_string());
        }
        if item.is_collection {
            return Err("不能将已有合集嵌套追加到其他合集".to_string());
        }
        if item.parent_id.is_some() {
            return Err("所选漫画已属于其他合集".to_string());
        }
        to_add.push(item);
    }

    if to_add.is_empty() {
        return Ok(collection);
    }

    to_add.sort_by(|a, b| {
        crate::scanner::comic_volume_sort_cmp(&a.title, &a.rel_path, &b.title, &b.rel_path)
    });

    let base_order = existing_children.len() as i64;
    let total_count = (existing_children.len() + to_add.len()) as i64;
    let total_size: i64 = existing_children
        .iter()
        .chain(to_add.iter())
        .map(|c| c.file_size.max(0))
        .sum();
    let now = now_unix();

    // 合并新增子卷的标签（不重复），若合集尚无作者 Tag 则尝试自动提取
    let mut merged_tags: Vec<String> = Vec::new();
    let mut tag_seen = std::collections::HashSet::new();
    let mut has_circle = false;
    for t in &collection.tags {
        if t.namespace == "circle" {
            has_circle = true;
        }
        let fmt = if t.namespace == "tag" {
            t.name.clone()
        } else {
            format!("{}:{}", t.namespace, t.name)
        };
        if tag_seen.insert(fmt.to_lowercase()) {
            merged_tags.push(fmt);
        }
    }
    for child in &to_add {
        for t in &child.tags {
            if t.namespace == "circle" {
                has_circle = true;
            }
            let fmt = if t.namespace == "tag" {
                t.name.clone()
            } else {
                format!("{}:{}", t.namespace, t.name)
            };
            if tag_seen.insert(fmt.to_lowercase()) {
                merged_tags.push(fmt);
            }
        }
    }
    if !has_circle {
        for child in &to_add {
            let detected = crate::scanner::parse_comic_title_and_author(&child.title)
                .1
                .or_else(|| {
                    let stem = std::path::Path::new(&child.rel_path)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&child.rel_path);
                    crate::scanner::parse_comic_title_and_author(stem).1
                });
            if let Some(author) = detected {
                let raw = format!("circle:{author}");
                if tag_seen.insert(raw.to_lowercase()) {
                    merged_tags.push(raw);
                    break;
                }
            }
        }
    }

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("开启追加分卷事务失败: {e}"))?;
    for (idx, child) in to_add.iter().enumerate() {
        tx.execute(
            "UPDATE items SET parent_id = ?1, volume_order = ?2 WHERE id = ?3",
            params![collection_id, base_order + (idx as i64) + 1, child.id],
        )
        .map_err(|e| format!("追加子卷失败: {e}"))?;
    }
    tx.execute(
        "UPDATE items SET volume_count = ?1, file_count = ?2, file_size = ?3, updated_at = ?4, missing = 0
         WHERE id = ?5",
        params![total_count, total_count.max(1), total_size, now, collection_id],
    )
    .map_err(|e| format!("更新合集统计失败: {e}"))?;
    tx.commit().map_err(|e| format!("提交追加分卷失败: {e}"))?;

    if !merged_tags.is_empty() {
        set_item_tags(conn, collection_id, &merged_tags)?;
    }

    get_item(conn, paths, collection_id)
}

/// 从合集中移出单个分卷；若移出后剩余不足 2 卷，自动解散合集外壳并恢复为独立卡片。
/// 返回 `Ok(Some(updated_collection))` 或 `Ok(None)`（表示合集已自动解散）。
pub fn remove_volume_from_collection(
    conn: &Connection,
    paths: &AppPaths,
    collection_id: &str,
    child_id: &str,
) -> Result<Option<Item>, String> {
    let is_col: Option<i64> = conn
        .query_row(
            "SELECT is_collection FROM items WHERE id = ?1",
            params![collection_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if is_col != Some(1) {
        return Err("目标条目不是合集".to_string());
    }

    let belongs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM items WHERE id = ?1 AND parent_id = ?2",
            params![child_id, collection_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if belongs == 0 {
        return Err("该分卷不属于此合集".to_string());
    }

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("开启移出分卷事务失败: {e}"))?;
    tx.execute(
        "UPDATE items SET parent_id = NULL, volume_order = 0 WHERE id = ?1 AND parent_id = ?2",
        params![child_id, collection_id],
    )
    .map_err(|e| format!("移出分卷失败: {e}"))?;

    let remaining_ids: Vec<String> = {
        let mut stmt = tx
            .prepare(
                "SELECT id FROM items WHERE parent_id = ?1 ORDER BY volume_order ASC, rel_path COLLATE NOCASE ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![collection_id], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    if remaining_ids.len() < 2 {
        tx.execute(
            "UPDATE items SET parent_id = NULL, volume_order = 0 WHERE parent_id = ?1",
            params![collection_id],
        )
        .map_err(|e| format!("恢复最后分卷失败: {e}"))?;
        tx.execute("DELETE FROM items WHERE id = ?1", params![collection_id])
            .map_err(|e| format!("删除空合集外壳失败: {e}"))?;
        tx.commit().map_err(|e| format!("提交移出分卷失败: {e}"))?;
        return Ok(None);
    }

    for (idx, rid) in remaining_ids.iter().enumerate() {
        tx.execute(
            "UPDATE items SET volume_order = ?1 WHERE id = ?2",
            params![(idx as i64) + 1, rid],
        )
        .map_err(|e| format!("重排剩余分卷失败: {e}"))?;
    }
    let (cnt, total_size): (i64, i64) = tx
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(file_size), 0)
             FROM items WHERE parent_id = ?1 AND missing = 0",
            params![collection_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| e.to_string())?;
    let now = now_unix();
    tx.execute(
        "UPDATE items SET volume_count = ?1, file_count = ?2, file_size = ?3, updated_at = ?4
         WHERE id = ?5",
        params![cnt, cnt.max(1), total_size, now, collection_id],
    )
    .map_err(|e| format!("更新合集统计失败: {e}"))?;
    tx.commit().map_err(|e| format!("提交移出分卷失败: {e}"))?;

    get_item(conn, paths, collection_id).map(Some)
}

/// 扫描结束后同步所有虚拟合集的卷数、总大小与 missing 状态（不刷 updated_at）。
pub fn sync_collection_statuses(conn: &Connection, library_id: i64) -> Result<(), String> {
    let mut stmt = conn
        .prepare("SELECT id FROM items WHERE library_id = ?1 AND is_collection = 1")
        .map_err(|e| e.to_string())?;
    let col_ids: Vec<String> = stmt
        .query_map(params![library_id], |r| r.get(0))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    for cid in col_ids {
        let (cnt, total_size): (i64, i64) = conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(file_size), 0)
                 FROM items WHERE parent_id = ?1 AND missing = 0",
                params![cid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| e.to_string())?;
        let missing = if cnt > 0 { 0 } else { 1 };
        conn.execute(
            "UPDATE items SET volume_count = ?1, file_count = ?2, file_size = ?3, missing = ?4 WHERE id = ?5",
            params![cnt, cnt.max(1), total_size, missing, cid],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 列出数据库中所有标记为 missing = 1 的失效记录（仅供核对与按需清理，绝不触碰磁盘文件）。
pub fn list_missing_items(conn: &Connection) -> Result<Vec<MissingItemSummary>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, media_type, title, rel_path, is_collection, parent_id, file_size, updated_at
             FROM items
             WHERE missing = 1
             ORDER BY media_type ASC, title COLLATE NOCASE ASC",
        )
        .map_err(|e| format!("查询缺失记录失败: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(MissingItemSummary {
                id: r.get(0)?,
                media_type: r.get(1)?,
                title: r.get(2)?,
                rel_path: r.get(3)?,
                is_collection: r.get::<_, i64>(4)? != 0,
                parent_id: r.get(5)?,
                file_size: r.get(6)?,
                updated_at: r.get(7)?,
            })
        })
        .map_err(|e| format!("读取缺失记录失败: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

/// 删除数据库中的缺失记录（强制限定 `WHERE missing = 1`，绝不可能误删正常条目，也不会动硬盘文件）。
pub fn cleanup_missing_items(
    conn: &Connection,
    item_ids: Option<&[String]>,
) -> Result<usize, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let deleted = if let Some(ids) = item_ids {
        let mut total = 0usize;
        for id in ids {
            total += tx
                .execute(
                    "DELETE FROM items WHERE id = ?1 AND missing = 1",
                    params![id],
                )
                .map_err(|e| format!("删除缺失记录失败: {e}"))?;
        }
        total
    } else {
        tx.execute("DELETE FROM items WHERE missing = 1", [])
            .map_err(|e| format!("批量清理缺失记录失败: {e}"))?
    };
    tx.commit().map_err(|e| format!("提交清理缺失记录失败: {e}"))?;
    Ok(deleted)
}

fn resolve_cover_abs(paths: &AppPaths, cover_rel: Option<String>) -> Option<String> {
    let rel = cover_rel.filter(|s| !s.trim().is_empty())?;
    let abs = paths.covers_dir.join(rel);
    if abs.exists() {
        Some(abs.to_string_lossy().into_owned())
    } else {
        None
    }
}

fn query_media_detail_stats(
    conn: &Connection,
    paths: &AppPaths,
    media_type: &str,
    summary: Option<&MediaTypeStats>,
) -> Result<crate::models::MediaDetailStats, String> {
    let base = summary.cloned().unwrap_or(MediaTypeStats {
        media_type: media_type.to_string(),
        cards: 0,
        child_volumes: 0,
        total_size: 0,
        play_time_sec: 0,
        rated_count: 0,
        tagged_count: 0,
        cleared_count: 0,
        missing_count: 0,
    });

    let (collection_count, avg_rating): (i64, Option<f64>) = conn
        .query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN is_collection = 1 THEN 1 ELSE 0 END), 0),
                AVG(CASE WHEN rating IS NOT NULL AND rating > 0 THEN rating ELSE NULL END)
             FROM items
             WHERE media_type = ?1 AND missing = 0 AND parent_id IS NULL",
            params![media_type],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| format!("查询 {media_type} 详情统计失败: {e}"))?;

    let circle_count: i64 = conn
        .query_row(
            "SELECT COUNT(DISTINCT t.id)
             FROM tags t
             JOIN item_tags it ON it.tag_id = t.id
             JOIN items i ON i.id = it.item_id
             WHERE t.media_type = ?1 AND t.namespace = 'circle'
               AND i.media_type = ?1 AND i.missing = 0 AND i.parent_id IS NULL",
            params![media_type],
            |r| r.get(0),
        )
        .map_err(|e| format!("查询 {media_type} 社团统计失败: {e}"))?;

    let mut star_counts = [0i64; 5];
    {
        let mut stmt = conn
            .prepare(
                "SELECT CAST(ROUND(rating) AS INTEGER) AS s, COUNT(*)
                 FROM items
                 WHERE media_type = ?1 AND missing = 0 AND parent_id IS NULL AND rating IS NOT NULL AND rating > 0
                 GROUP BY s",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![media_type], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .map_err(|e| e.to_string())?;
        for row in rows.filter_map(|r| r.ok()) {
            if (1..=5).contains(&row.0) {
                star_counts[(row.0 - 1) as usize] += row.1;
            }
        }
    }
    let rating_buckets: Vec<RatingBucket> = (1..=5)
        .rev()
        .map(|s| RatingBucket {
            stars: s,
            count: star_counts[(s - 1) as usize],
        })
        .collect();

    let top_circles: Vec<NamedCount> = {
        let mut stmt = conn
            .prepare(
                "SELECT t.media_type, t.name, COUNT(DISTINCT i.id) AS cnt
                 FROM tags t
                 JOIN item_tags it ON it.tag_id = t.id
                 JOIN items i ON i.id = it.item_id
                 WHERE t.media_type = ?1 AND t.namespace = 'circle'
                   AND i.media_type = ?1 AND i.missing = 0 AND i.parent_id IS NULL
                 GROUP BY t.id
                 ORDER BY cnt DESC, t.name COLLATE NOCASE ASC
                 LIMIT 8",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![media_type], |r| {
                Ok(NamedCount {
                    media_type: r.get(0)?,
                    name: r.get(1)?,
                    count: r.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    let top_tags: Vec<NamedCount> = {
        let mut stmt = conn
            .prepare(
                "SELECT t.media_type, t.name, COUNT(DISTINCT i.id) AS cnt
                 FROM tags t
                 JOIN item_tags it ON it.tag_id = t.id
                 JOIN items i ON i.id = it.item_id
                 WHERE t.media_type = ?1 AND t.namespace = 'tag'
                   AND i.media_type = ?1 AND i.missing = 0 AND i.parent_id IS NULL
                 GROUP BY t.id
                 ORDER BY cnt DESC, t.name COLLATE NOCASE ASC
                 LIMIT 12",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![media_type], |r| {
                Ok(NamedCount {
                    media_type: r.get(0)?,
                    name: r.get(1)?,
                    count: r.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    let quality_circles: Vec<crate::models::CircleQualityStat> = {
        let mut stmt = conn
            .prepare(
                "SELECT
                    t.media_type,
                    t.name,
                    COUNT(DISTINCT i.id) AS item_count,
                    SUM(CASE WHEN i.rating IS NOT NULL AND i.rating > 0 THEN 1 ELSE 0 END) AS rated_count,
                    AVG(CASE WHEN i.rating IS NOT NULL AND i.rating > 0 THEN i.rating ELSE NULL END) AS avg_rating,
                    COALESCE(SUM(i.play_time_sec), 0) AS total_play_time,
                    SUM(CASE WHEN i.is_cleared = 1 THEN 1 ELSE 0 END) AS cleared_count,
                    (
                        SELECT i2.cover_rel
                        FROM item_tags it2
                        JOIN items i2 ON i2.id = it2.item_id
                        WHERE it2.tag_id = t.id
                          AND i2.media_type = t.media_type
                          AND i2.missing = 0
                          AND i2.parent_id IS NULL
                          AND i2.cover_rel IS NOT NULL
                          AND i2.cover_rel != ''
                        ORDER BY COALESCE(i2.rating, 0) DESC, i2.play_time_sec DESC, i2.updated_at DESC
                        LIMIT 1
                    ) AS best_cover
                 FROM tags t
                 JOIN item_tags it ON it.tag_id = t.id
                 JOIN items i ON i.id = it.item_id
                 WHERE t.media_type = ?1 AND t.namespace = 'circle'
                   AND i.media_type = ?1 AND i.missing = 0 AND i.parent_id IS NULL
                 GROUP BY t.id
                 ORDER BY
                    (CASE WHEN avg_rating IS NOT NULL THEN 0 ELSE 1 END) ASC,
                    COALESCE(avg_rating, 0) DESC,
                    total_play_time DESC,
                    cleared_count DESC,
                    rated_count DESC,
                    t.name COLLATE NOCASE ASC
                 LIMIT 24",
            )
            .map_err(|e| format!("查询 {media_type} 社团质量排行失败: {e}"))?;
        let rows = stmt
            .query_map(params![media_type], |r| {
                let cover_rel: Option<String> = r.get(7)?;
                Ok(crate::models::CircleQualityStat {
                    media_type: r.get(0)?,
                    name: r.get(1)?,
                    item_count: r.get(2)?,
                    rated_count: r.get(3)?,
                    avg_rating: r.get(4)?,
                    play_time_sec: r.get(5)?,
                    cleared_count: r.get(6)?,
                    cover_abs: resolve_cover_abs(paths, cover_rel),
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    let top_items: Vec<crate::models::ShowcaseItem> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, media_type, title, rating, play_time_sec, is_cleared, cover_rel
                 FROM items
                 WHERE media_type = ?1 AND missing = 0 AND parent_id IS NULL
                   AND ((rating IS NOT NULL AND rating > 0) OR play_time_sec > 0 OR is_cleared = 1)
                 ORDER BY COALESCE(rating, 0) DESC, play_time_sec DESC, is_cleared DESC, updated_at DESC
                 LIMIT 4",
            )
            .map_err(|e| format!("查询 {media_type} 精选作品失败: {e}"))?;
        let rows = stmt
            .query_map(params![media_type], |r| {
                let cover_rel: Option<String> = r.get(6)?;
                Ok(crate::models::ShowcaseItem {
                    id: r.get(0)?,
                    media_type: r.get(1)?,
                    title: r.get(2)?,
                    rating: r.get(3)?,
                    play_time_sec: r.get(4)?,
                    is_cleared: r.get::<_, i64>(5)? != 0,
                    cover_abs: resolve_cover_abs(paths, cover_rel),
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    Ok(crate::models::MediaDetailStats {
        media_type: media_type.to_string(),
        cards: base.cards,
        child_volumes: base.child_volumes,
        collection_count,
        total_size: base.total_size,
        play_time_sec: base.play_time_sec,
        cleared_count: base.cleared_count,
        rated_count: base.rated_count,
        avg_rating,
        tagged_count: base.tagged_count,
        circle_count,
        missing_count: base.missing_count,
        rating_buckets,
        top_circles,
        quality_circles,
        top_items,
        top_tags,
    })
}

/// 统计全库概览（分类数量、体积、游玩时长、通关数、星级分布、按质量/时长排行的社团与精选封面）。
pub fn get_library_stats(conn: &Connection, paths: &AppPaths) -> Result<LibraryStats, String> {
    let order = ["game", "comic", "novel", "video", "audio"];
    let mut by_media_map: std::collections::HashMap<String, MediaTypeStats> = order
        .iter()
        .map(|mt| {
            (
                mt.to_string(),
                MediaTypeStats {
                    media_type: mt.to_string(),
                    cards: 0,
                    child_volumes: 0,
                    total_size: 0,
                    play_time_sec: 0,
                    rated_count: 0,
                    tagged_count: 0,
                    cleared_count: 0,
                    missing_count: 0,
                },
            )
        })
        .collect();

    {
        let mut stmt = conn
            .prepare(
                "SELECT
                    i.media_type,
                    SUM(CASE WHEN i.missing = 0 AND i.parent_id IS NULL THEN 1 ELSE 0 END),
                    SUM(CASE WHEN i.missing = 0 AND i.parent_id IS NOT NULL THEN 1 ELSE 0 END),
                    COALESCE(SUM(CASE WHEN i.missing = 0 AND i.parent_id IS NULL THEN i.file_size ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN i.missing = 0 AND i.parent_id IS NULL THEN i.play_time_sec ELSE 0 END), 0),
                    SUM(CASE WHEN i.missing = 0 AND i.parent_id IS NULL AND i.rating IS NOT NULL AND i.rating > 0 THEN 1 ELSE 0 END),
                    SUM(CASE WHEN i.missing = 0 AND i.parent_id IS NULL AND EXISTS(SELECT 1 FROM item_tags it WHERE it.item_id = i.id) THEN 1 ELSE 0 END),
                    SUM(CASE WHEN i.missing = 0 AND i.parent_id IS NULL AND i.is_cleared = 1 THEN 1 ELSE 0 END),
                    SUM(CASE WHEN i.missing = 1 THEN 1 ELSE 0 END)
                 FROM items i
                 GROUP BY i.media_type",
            )
            .map_err(|e| format!("查询分类统计失败: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(MediaTypeStats {
                    media_type: r.get(0)?,
                    cards: r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                    child_volumes: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                    total_size: r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    play_time_sec: r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                    rated_count: r.get::<_, Option<i64>>(5)?.unwrap_or(0),
                    tagged_count: r.get::<_, Option<i64>>(6)?.unwrap_or(0),
                    cleared_count: r.get::<_, Option<i64>>(7)?.unwrap_or(0),
                    missing_count: r.get::<_, Option<i64>>(8)?.unwrap_or(0),
                })
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let st = row.map_err(|e| e.to_string())?;
            by_media_map.insert(st.media_type.clone(), st);
        }
    }

    let by_media: Vec<MediaTypeStats> = order
        .iter()
        .filter_map(|mt| by_media_map.remove(*mt))
        .collect();

    let mut total_cards = 0i64;
    let mut total_size = 0i64;
    let mut total_play_time_sec = 0i64;
    let mut total_cleared = 0i64;
    let mut total_rated = 0i64;
    let mut total_tagged = 0i64;
    let mut total_missing = 0i64;
    for st in &by_media {
        total_cards += st.cards;
        total_size += st.total_size;
        total_play_time_sec += st.play_time_sec;
        total_cleared += st.cleared_count;
        total_rated += st.rated_count;
        total_tagged += st.tagged_count;
        total_missing += st.missing_count;
    }

    let mut star_counts = [0i64; 5];
    {
        let mut stmt = conn
            .prepare(
                "SELECT CAST(ROUND(rating) AS INTEGER) AS s, COUNT(*)
                 FROM items
                 WHERE missing = 0 AND parent_id IS NULL AND rating IS NOT NULL AND rating > 0
                 GROUP BY s",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .map_err(|e| e.to_string())?;
        for row in rows.filter_map(|r| r.ok()) {
            if (1..=5).contains(&row.0) {
                star_counts[(row.0 - 1) as usize] += row.1;
            }
        }
    }
    let rating_buckets: Vec<RatingBucket> = (1..=5)
        .rev()
        .map(|s| RatingBucket {
            stars: s,
            count: star_counts[(s - 1) as usize],
        })
        .collect();

    let top_circles: Vec<NamedCount> = {
        let mut stmt = conn
            .prepare(
                "SELECT t.media_type, t.name, COUNT(DISTINCT i.id) AS cnt
                 FROM tags t
                 JOIN item_tags it ON it.tag_id = t.id
                 JOIN items i ON i.id = it.item_id
                 WHERE t.namespace = 'circle' AND i.missing = 0 AND i.parent_id IS NULL AND i.media_type = t.media_type
                 GROUP BY t.id
                 ORDER BY cnt DESC, t.name COLLATE NOCASE ASC
                 LIMIT 10",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(NamedCount {
                    media_type: r.get(0)?,
                    name: r.get(1)?,
                    count: r.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    let top_tags: Vec<NamedCount> = {
        let mut stmt = conn
            .prepare(
                "SELECT t.media_type, t.name, COUNT(DISTINCT i.id) AS cnt
                 FROM tags t
                 JOIN item_tags it ON it.tag_id = t.id
                 JOIN items i ON i.id = it.item_id
                 WHERE t.namespace = 'tag' AND i.missing = 0 AND i.parent_id IS NULL AND i.media_type = t.media_type
                 GROUP BY t.id
                 ORDER BY cnt DESC, t.name COLLATE NOCASE ASC
                 LIMIT 12",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(NamedCount {
                    media_type: r.get(0)?,
                    name: r.get(1)?,
                    count: r.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    let game_summary = by_media.iter().find(|m| m.media_type == "game");
    let comic_summary = by_media.iter().find(|m| m.media_type == "comic");
    let game_stats = query_media_detail_stats(conn, paths, "game", game_summary)?;
    let comic_stats = query_media_detail_stats(conn, paths, "comic", comic_summary)?;

    Ok(LibraryStats {
        total_cards,
        total_size,
        total_play_time_sec,
        total_cleared,
        total_rated,
        total_tagged,
        total_missing,
        by_media,
        game_stats,
        comic_stats,
        rating_buckets,
        top_circles,
        top_tags,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_sort_groups_by_circle_and_merges_updated_created() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = open_db(&paths.db_path).unwrap();
        let lib = add_library(&conn, "Comics", "comic", None, None, "Comics", "auto").unwrap();

        let make = |id: &str, title: &str, created: i64, updated: i64, circle: Option<&str>| {
            conn.execute(
                "INSERT INTO items (id, library_id, media_type, title, rel_path, created_at, updated_at)
                 VALUES (?1, ?2, 'comic', ?3, ?4, ?5, ?6)",
                params![id, lib.id, title, format!("{id}.zip"), created, updated],
            )
            .unwrap();
            if let Some(c) = circle {
                let tag_id = ensure_tag_id(&conn, "comic", "circle", c).unwrap();
                conn.execute(
                    "INSERT INTO item_tags (item_id, tag_id) VALUES (?1, ?2)",
                    params![id, tag_id],
                )
                .unwrap();
            }
        };

        make("b1", "Work B1", 10, 100, Some("Beta"));
        make("u1", "Unlabeled", 500, 10, None);
        make("a2", "Work A2", 20, 200, Some("Alpha"));
        make("a1", "Work A1", 30, 30, Some("Alpha"));

        let by_default = query_items(
            &conn,
            &paths,
            &ItemQuery {
                media_type: Some("comic".to_string()),
                sort_by: Some("default".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        let ids_default: Vec<&str> = by_default.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids_default, vec!["a1", "a2", "b1", "u1"]);

        let by_updated = query_items(
            &conn,
            &paths,
            &ItemQuery {
                media_type: Some("comic".to_string()),
                sort_by: Some("updated_desc".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        let ids_updated: Vec<&str> = by_updated.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids_updated, vec!["u1", "a2", "b1", "a1"]);
    }

    #[test]
    fn test_parse_search_tokens_namespaces() {
        let (free, ns) = parse_search_tokens("summer artist:foo circle:bar RJ123456");
        assert_eq!(free, vec!["summer", "RJ123456"]);
        assert_eq!(
            ns,
            vec![
                ("artist".to_string(), "foo".to_string()),
                ("circle".to_string(), "bar".to_string())
            ]
        );
    }

    #[test]
    fn test_schema_and_tag_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = open_db(&paths.db_path).unwrap();
        let lib = add_library(&conn, "Games", "game", Some("E"), None, "Games", "auto").unwrap();
        let now = now_unix();
        conn.execute(
            "INSERT INTO items (id, library_id, media_type, title, rel_path, external_code, created_at, updated_at)
             VALUES (?1, ?2, 'game', ?3, ?4, ?5, ?6, ?7)",
            params!["id-1", lib.id, "Test VN", "TestVN", "RJ01234567", now, now],
        )
        .unwrap();
        set_item_tags(&conn, "id-1", &["circle:Sample".into(), "ADV".into()]).unwrap();
        let q = ItemQuery {
            search: Some("circle:Sample".into()),
            ..Default::default()
        };
        let res = query_items(&conn, &paths, &q).unwrap();
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].external_code.as_deref(), Some("RJ01234567"));
    }

    #[test]
    fn test_tag_sort_order_reorder_within_category_only() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = open_db(&paths.db_path).unwrap();

        let c1 = create_tag(&conn, "game", "circle:Alpha").unwrap();
        let c2 = create_tag(&conn, "game", "circle:Beta").unwrap();
        let c3 = create_tag(&conn, "game", "circle:Gamma").unwrap();
        let s1 = create_tag(&conn, "game", "series:SeriesA").unwrap();
        let t1 = create_tag(&conn, "game", "纯爱").unwrap();

        // 尝试把 series/tag 塞入 circle 排序，必须被严格忽略（不允许跨分类）
        reorder_tags(&conn, "game", "circle", &[c3.id, s1.id, c1.id, t1.id, c2.id]).unwrap();

        let all = list_tags(&conn, None).unwrap();
        let circles: Vec<&str> = all
            .iter()
            .filter(|t| t.namespace == "circle")
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(circles, vec!["Gamma", "Alpha", "Beta"]);
        // series 和 tag 分类保持原样
        assert!(all.iter().any(|t| t.id == s1.id && t.namespace == "series"));
        assert!(all.iter().any(|t| t.id == t1.id && t.namespace == "tag"));
    }

    #[test]
    fn test_comic_collection_merge_reorder_split() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = open_db(&paths.db_path).unwrap();
        let lib = add_library(&conn, "Comics", "comic", Some("E"), None, "Comics", "auto").unwrap();
        let now = now_unix();
        for (id, title, rel, size) in [
            ("v10", "Work 10", "Work 10.cbz", 100),
            ("v2", "Work 2", "Work 2.cbz", 200),
            ("v1", "Work 1", "Work 1.cbz", 300),
        ] {
            conn.execute(
                "INSERT INTO items (id, library_id, media_type, title, rel_path, is_archive, file_size, created_at, updated_at)
                 VALUES (?1, ?2, 'comic', ?3, ?4, 1, ?5, ?6, ?6)",
                params![id, lib.id, title, rel, size, now],
            )
            .unwrap();
        }
        set_item_tags(&conn, "v1", &["circle:坂井".into()]).unwrap();
        set_item_tags(&conn, "v2", &["纯爱".into()]).unwrap();

        let col = create_comic_collection(
            &conn,
            &paths,
            &["v10".into(), "v2".into(), "v1".into()],
            "Work 合集",
        )
        .unwrap();
        assert!(col.is_collection);
        assert_eq!(col.volume_count, 3);
        assert_eq!(col.file_size, 600);
        assert_eq!(col.tags.len(), 2);

        // 验证子卷未打标但文件名含 [作者] 时，合并合集自动识别并补上 circle:作者 Tag
        for (id, title, rel) in [
            ("u1", "[坂井] Test Vol 1", "[坂井] Test Vol 1.cbz"),
            ("u2", "[坂井] Test Vol 2", "[坂井] Test Vol 2.cbz"),
        ] {
            conn.execute(
                "INSERT INTO items (id, library_id, media_type, title, rel_path, is_archive, file_size, created_at, updated_at)
                 VALUES (?1, ?2, 'comic', ?3, ?4, 1, 50, ?5, ?5)",
                params![id, lib.id, title, rel, now],
            )
            .unwrap();
        }
        let col_auto = create_comic_collection(
            &conn,
            &paths,
            &["u1".into(), "u2".into()],
            "Test",
        )
        .unwrap();
        assert!(
            col_auto
                .tags
                .iter()
                .any(|t| t.namespace == "circle" && t.name == "坂井")
        );
        // 清理临时测试条目，保持下面书架数量断言准确
        split_comic_collection(&conn, &col_auto.id).unwrap();
        conn.execute("DELETE FROM items WHERE id IN ('u1', 'u2')", [])
            .unwrap();

        // 书架查询只看到合集卡片，隐藏 3 个子卷
        let shelf = query_items(
            &conn,
            &paths,
            &ItemQuery {
                media_type: Some("comic".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(shelf.len(), 1);
        assert_eq!(shelf[0].id, col.id);

        // 默认按自然排序：v1 -> v2 -> v10
        let vols = get_collection_volumes(&conn, &paths, &col.id).unwrap();
        let vol_ids: Vec<&str> = vols.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(vol_ids, vec!["v1", "v2", "v10"]);

        // 手动调整顺序为 v2 -> v1 -> v10
        reorder_collection_volumes(&conn, &col.id, &["v2".into(), "v1".into(), "v10".into()])
            .unwrap();
        let vols2 = get_collection_volumes(&conn, &paths, &col.id).unwrap();
        let vol_ids2: Vec<&str> = vols2.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(vol_ids2, vec!["v2", "v1", "v10"]);

        // 拆分后恢复 3 个独立子卷
        let restored = split_comic_collection(&conn, &col.id).unwrap();
        assert_eq!(restored, 3);
        let shelf_after = query_items(
            &conn,
            &paths,
            &ItemQuery {
                media_type: Some("comic".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(shelf_after.len(), 3);
    }

    #[test]
    fn test_append_and_remove_volume_from_collection() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = open_db(&paths.db_path).unwrap();
        let lib = add_library(&conn, "Comics", "comic", Some("E"), None, "Comics", "auto").unwrap();
        let now = now_unix();
        for (id, title, rel, size) in [
            ("a1", "Book 1", "Book 1.cbz", 100),
            ("a2", "Book 2", "Book 2.cbz", 200),
            ("a3", "Book 3", "Book 3.cbz", 300),
        ] {
            conn.execute(
                "INSERT INTO items (id, library_id, media_type, title, rel_path, is_archive, file_size, created_at, updated_at)
                 VALUES (?1, ?2, 'comic', ?3, ?4, 1, ?5, ?6, ?6)",
                params![id, lib.id, title, rel, size, now],
            )
            .unwrap();
        }
        let col = create_comic_collection(&conn, &paths, &["a1".into(), "a2".into()], "Book").unwrap();
        assert_eq!(col.volume_count, 2);
        assert_eq!(col.file_size, 300);

        // 追加第 3 卷
        let col2 = append_comic_volumes_to_collection(&conn, &paths, &col.id, &["a3".into()]).unwrap();
        assert_eq!(col2.volume_count, 3);
        assert_eq!(col2.file_size, 600);

        // 移出第 1 卷后剩 2 卷，合集继续保留
        let after_rm1 = remove_volume_from_collection(&conn, &paths, &col.id, "a1").unwrap().unwrap();
        assert_eq!(after_rm1.volume_count, 2);
        assert_eq!(after_rm1.file_size, 500);

        // 再移出 1 卷后只剩 1 卷，自动解散合集并还原所有独立卡片
        let after_rm2 = remove_volume_from_collection(&conn, &paths, &col.id, "a2").unwrap();
        assert!(after_rm2.is_none());
        let shelf = query_items(
            &conn,
            &paths,
            &ItemQuery {
                media_type: Some("comic".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(shelf.len(), 3);
    }

    #[test]
    fn test_tag_rename_merge_delete_and_legacy_migration() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = open_db(&paths.db_path).unwrap();
        let lib = add_library(&conn, "Games", "game", Some("F"), None, "黄油", "auto").unwrap();
        let now = now_unix();
        for (id, title) in [("g1", "Game1"), ("g2", "Game2")] {
            conn.execute(
                "INSERT INTO items (id, library_id, media_type, title, rel_path, created_at, updated_at)
                 VALUES (?1, ?2, 'game', ?3, ?3, ?4, ?4)",
                params![id, lib.id, title, now],
            )
            .unwrap();
        }

        // artist: 自动归并入 circle 分类
        let t_src = create_tag(&conn, "game", "artist:シコルスキー大").unwrap();
        assert_eq!(t_src.namespace, "circle");
        let t_dst = create_tag(&conn, "game", "circle:シコルスキー大佐").unwrap();
        set_item_tags(&conn, "g1", &["circle:シコルスキー大".into()]).unwrap();
        set_item_tags(&conn, "g2", &["circle:シコルスキー大佐".into()]).unwrap();

        // 合并两个社团 Tag
        let (merged, affected) = merge_tags(&conn, t_src.id, t_dst.id).unwrap();
        assert_eq!(merged.id, t_dst.id);
        assert_eq!(merged.count, 2);
        assert_eq!(affected, vec!["g1".to_string()]);

        // 重命名
        let (renamed, renamed_items) = rename_tag(&conn, t_dst.id, "circle:大佐社团").unwrap();
        assert_eq!(renamed.name, "大佐社团");
        assert_eq!(renamed_items.len(), 2);

        // 删除并返回受影响条目列表
        let deleted_items = delete_tag(&conn, t_dst.id).unwrap();
        assert_eq!(deleted_items.len(), 2);
        assert!(get_item_tags(&conn, "g1").unwrap().is_empty());
    }

    #[test]
    fn test_review_search_quick_filters_and_batch_tags() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = open_db(&paths.db_path).unwrap();
        let lib = add_library(&conn, "Games", "game", Some("F"), None, "黄油", "auto").unwrap();
        let now = now_unix();
        conn.execute(
            "INSERT INTO items (id, library_id, media_type, title, rel_path, rating, summary, created_at, updated_at)
             VALUES ('g1', ?1, 'game', '夏日狂想曲', 'g1', 5.0, '神作 剧情多 可玩性强', ?2, ?2)",
            params![lib.id, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO items (id, library_id, media_type, title, rel_path, rating, summary, created_at, updated_at)
             VALUES ('g2', ?1, 'game', '测试作品', 'g2', NULL, '', ?2, ?2)",
            params![lib.id, now],
        )
        .unwrap();

        // 评价全文检索
        let by_review = query_items(
            &conn,
            &paths,
            &ItemQuery {
                search: Some("可玩性强".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(by_review.len(), 1);
        assert_eq!(by_review[0].id, "g1");

        // 5星与未评分快速筛选
        let five_star = query_items(
            &conn,
            &paths,
            &ItemQuery {
                rating_filter: Some("5".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(five_star.len(), 1);
        assert_eq!(five_star[0].id, "g1");

        let unrated = query_items(
            &conn,
            &paths,
            &ItemQuery {
                rating_filter: Some("unrated".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(unrated.len(), 1);
        assert_eq!(unrated[0].id, "g2");

        // 精确星级 & 3星以上 & 通关状态筛选
        conn.execute("UPDATE items SET rating = 3.0, is_cleared = 1 WHERE id = 'g2'", [])
            .unwrap();
        let exact3 = query_items(
            &conn,
            &paths,
            &ItemQuery {
                rating_filter: Some("3".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(exact3.len(), 1);
        assert_eq!(exact3[0].id, "g2");

        let three_plus = query_items(
            &conn,
            &paths,
            &ItemQuery {
                rating_filter: Some("3plus".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(three_plus.len(), 2);

        let cleared_only = query_items(
            &conn,
            &paths,
            &ItemQuery {
                cleared_filter: Some("cleared".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(cleared_only.len(), 1);
        assert_eq!(cleared_only[0].id, "g2");

        let uncleared_only = query_items(
            &conn,
            &paths,
            &ItemQuery {
                cleared_filter: Some("uncleared".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(uncleared_only.len(), 1);
        assert_eq!(uncleared_only[0].id, "g1");
        conn.execute("UPDATE items SET rating = NULL, is_cleared = 0 WHERE id = 'g2'", [])
            .unwrap();

        // 未打标筛选 + 批量打标 + 批量移除
        let untagged = query_items(
            &conn,
            &paths,
            &ItemQuery {
                untagged_only: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(untagged.len(), 2);

        let added = batch_update_item_tags(
            &conn,
            &["g1".into(), "g2".into()],
            "series:狂想曲系列",
            "add",
        )
        .unwrap();
        assert_eq!(added.len(), 2);

        let untagged_after = query_items(
            &conn,
            &paths,
            &ItemQuery {
                untagged_only: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(untagged_after.is_empty());

        let removed =
            batch_update_item_tags(&conn, &["g2".into()], "series:狂想曲系列", "remove").unwrap();
        assert_eq!(removed, vec!["g2".to_string()]);
    }

    #[test]
    fn test_legacy_db_without_sort_order_migrates_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();

        // 模拟旧版数据库结构（tags 表无 sort_order 列，含 artist / genre 旧分类）
        {
            let raw = Connection::open(&paths.db_path).unwrap();
            raw.execute_batch(
                "CREATE TABLE libraries (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL,
                    media_type TEXT NOT NULL,
                    rel_root TEXT NOT NULL,
                    scan_mode TEXT NOT NULL DEFAULT 'auto',
                    enabled INTEGER NOT NULL DEFAULT 1,
                    last_scan INTEGER
                );
                CREATE TABLE items (
                    id TEXT PRIMARY KEY,
                    library_id INTEGER NOT NULL,
                    media_type TEXT NOT NULL,
                    title TEXT NOT NULL,
                    sort_title TEXT,
                    rel_path TEXT NOT NULL,
                    is_archive INTEGER NOT NULL DEFAULT 0,
                    archive_group TEXT,
                    external_code TEXT,
                    file_size INTEGER NOT NULL DEFAULT 0,
                    file_count INTEGER NOT NULL DEFAULT 1,
                    mtime INTEGER NOT NULL DEFAULT 0,
                    cover_rel TEXT,
                    launch_target TEXT,
                    launch_args TEXT,
                    release_date TEXT,
                    rating REAL,
                    summary TEXT,
                    meta_source TEXT,
                    meta_source_id TEXT,
                    play_count INTEGER NOT NULL DEFAULT 0,
                    last_opened_at INTEGER,
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL,
                    missing INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE tags (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    namespace TEXT NOT NULL DEFAULT 'tag',
                    name TEXT NOT NULL,
                    UNIQUE(namespace, name)
                );
                CREATE TABLE item_tags (
                    item_id TEXT NOT NULL,
                    tag_id INTEGER NOT NULL,
                    PRIMARY KEY (item_id, tag_id)
                );
                INSERT INTO libraries (id, name, media_type, rel_root) VALUES (1, 'Games', 'game', '黄油');
                INSERT INTO items (id, library_id, media_type, title, rel_path, rating, created_at, updated_at)
                    VALUES ('i1', 1, 'game', 'GameA', 'GameA', 5.0, 100, 100);
                INSERT INTO tags (id, namespace, name) VALUES (1, 'circle', 'NTRMAN');
                INSERT INTO tags (id, namespace, name) VALUES (2, 'artist', 'NTRMAN');
                INSERT INTO tags (id, namespace, name) VALUES (3, 'artist', 'Alice');
                INSERT INTO tags (id, namespace, name) VALUES (4, 'genre', 'RPG');
                INSERT INTO item_tags (item_id, tag_id) VALUES ('i1', 2), ('i1', 3), ('i1', 4);",
            )
            .unwrap();
        }

        // 用新版 open_db 打开旧库，验证无损迁移
        let conn = open_db(&paths.db_path).unwrap();
        let tags = list_tags(&conn, None).unwrap();
        assert!(tags.iter().all(|t| matches!(t.namespace.as_str(), "circle" | "series" | "tag")));
        assert!(tags.iter().all(|t| t.sort_order > 0));
        // artist:NTRMAN 应与 circle:NTRMAN 无冲突合并，且保留关联
        let ntrman = tags.iter().find(|t| t.name == "NTRMAN").unwrap();
        assert_eq!(ntrman.namespace, "circle");
        assert_eq!(ntrman.count, 1);
        assert!(tags.iter().any(|t| t.namespace == "circle" && t.name == "Alice"));
        assert!(tags.iter().any(|t| t.namespace == "tag" && t.name == "RPG"));

        // 原资源评分无损保留
        let item = get_item(&conn, &paths, "i1").unwrap();
        assert_eq!(item.rating, Some(5.0));
        assert_eq!(item.tags.len(), 3);
    }

    #[test]
    fn test_colon_in_tag_and_search_plus_case_dedup() {
        // 含冒号的普通标题/标签名不应被误切分或误判为命名空间
        assert_eq!(
            parse_tag_str("Re:Zero"),
            Some(("tag".to_string(), "Re:Zero".to_string()))
        );
        assert_eq!(
            parse_tag_str("series:Fate:Zero"),
            Some(("series".to_string(), "Fate:Zero".to_string()))
        );
        assert_eq!(
            parse_tag_str("tag:Re:Zero"),
            Some(("tag".to_string(), "Re:Zero".to_string()))
        );
        let (free, ns) = parse_search_tokens("Re:Zero 老王宇宙:苦主 circle:DSgame");
        assert_eq!(free, vec!["Re:Zero", "老王宇宙:苦主"]);
        assert_eq!(ns, vec![("circle".to_string(), "DSgame".to_string())]);

        // 大小写不敏感去重，同时允许对同一标签改大小写重命名
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = open_db(&paths.db_path).unwrap();
        let t1 = create_tag(&conn, "game", "circle:DSgame").unwrap();
        let t2 = create_tag(&conn, "game", "circle:dsgame").unwrap();
        assert_eq!(t1.id, t2.id);

        let (renamed, _) = rename_tag(&conn, t1.id, "circle:DSGame").unwrap();
        assert_eq!(renamed.name, "DSGame");
    }

    #[test]
    fn test_tags_isolated_per_media_type_and_migration_splits_shared() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("shared_tags.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE libraries (
                    id            INTEGER PRIMARY KEY AUTOINCREMENT,
                    name          TEXT NOT NULL,
                    media_type    TEXT NOT NULL CHECK (media_type IN ('game','comic','video','audio','novel')),
                    drive_letter  TEXT,
                    volume_serial TEXT,
                    rel_root      TEXT NOT NULL,
                    scan_mode     TEXT NOT NULL DEFAULT 'auto',
                    enabled       INTEGER NOT NULL DEFAULT 1,
                    last_scan     INTEGER,
                    UNIQUE(volume_serial, rel_root)
                );
                CREATE TABLE items (
                    id              TEXT PRIMARY KEY,
                    library_id      INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
                    media_type      TEXT NOT NULL CHECK (media_type IN ('game','comic','video','audio','novel')),
                    category        TEXT,
                    title           TEXT NOT NULL,
                    sort_title      TEXT,
                    rel_path        TEXT NOT NULL,
                    is_archive      INTEGER NOT NULL DEFAULT 0,
                    archive_group   TEXT,
                    external_code   TEXT,
                    file_size       INTEGER NOT NULL DEFAULT 0,
                    file_count      INTEGER NOT NULL DEFAULT 1,
                    mtime           INTEGER NOT NULL DEFAULT 0,
                    cover_rel       TEXT,
                    cover_crop_json TEXT,
                    launch_target   TEXT,
                    launch_args     TEXT,
                    release_date    TEXT,
                    rating          REAL,
                    summary         TEXT,
                    meta_source     TEXT,
                    meta_source_id  TEXT,
                    play_count      INTEGER NOT NULL DEFAULT 0,
                    last_opened_at  INTEGER,
                    progress_json   TEXT,
                    created_at      INTEGER NOT NULL,
                    updated_at      INTEGER NOT NULL,
                    missing         INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE tags (
                    id         INTEGER PRIMARY KEY AUTOINCREMENT,
                    namespace  TEXT NOT NULL DEFAULT 'tag',
                    name       TEXT NOT NULL,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    UNIQUE(namespace, name)
                );
                CREATE TABLE item_tags (
                    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
                    tag_id  INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
                    PRIMARY KEY (item_id, tag_id)
                );
                INSERT INTO libraries (id, name, media_type, rel_root) VALUES (1, '游戏', 'game', 'game');
                INSERT INTO libraries (id, name, media_type, rel_root) VALUES (2, '漫画', 'comic', 'comic');
                INSERT INTO items (id, library_id, media_type, title, rel_path, created_at, updated_at)
                    VALUES ('g1', 1, 'game', 'Game1', 'Game1', 1, 1),
                           ('c1', 2, 'comic', 'Comic1', 'Comic1.zip', 1, 1);
                INSERT INTO tags (id, namespace, name, sort_order) VALUES (1, 'tag', '姐妹', 1);
                INSERT INTO tags (id, namespace, name, sort_order) VALUES (2, 'tag', '孤立标签', 2);
                INSERT INTO item_tags (item_id, tag_id) VALUES ('g1', 1), ('c1', 1);",
            )
            .unwrap();
        }

        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = open_db(&db_path).unwrap();

        // 迁移后：game 与 comic 的「姐妹」必须拆为两个独立的 tag 行
        let game_tags = list_tags(&conn, Some("game")).unwrap();
        let comic_tags = list_tags(&conn, Some("comic")).unwrap();
        let g_sis = game_tags.iter().find(|t| t.name == "姐妹").unwrap();
        let c_sis = comic_tags.iter().find(|t| t.name == "姐妹").unwrap();
        assert_ne!(g_sis.id, c_sis.id);
        assert_eq!(g_sis.media_type, "game");
        assert_eq!(c_sis.media_type, "comic");
        assert_eq!(g_sis.count, 1);
        assert_eq!(c_sis.count, 1);

        // 孤立空标签仅出现在所属分区，不污染漫画分区
        assert!(game_tags.iter().any(|t| t.name == "孤立标签"));
        assert!(!comic_tags.iter().any(|t| t.name == "孤立标签"));

        // 删除漫画里的「姐妹」，游戏里的「姐妹」及关联必须完好无损
        delete_tag(&conn, c_sis.id).unwrap();
        let g1_after = get_item(&conn, &paths, "g1").unwrap();
        let c1_after = get_item(&conn, &paths, "c1").unwrap();
        assert_eq!(g1_after.tags.len(), 1);
        assert_eq!(g1_after.tags[0].name, "姐妹");
        assert!(c1_after.tags.is_empty());

        // 跨分区合并必须被拒绝
        let c_new = create_tag(&conn, "comic", "纯爱").unwrap();
        assert!(merge_tags(&conn, c_new.id, g_sis.id).is_err());

        // 在 comic 中新建空标签不应出现在 game 中
        let _c_empty = create_tag(&conn, "comic", "仅漫画").unwrap();
        assert!(!list_tags(&conn, Some("game")).unwrap().iter().any(|t| t.name == "仅漫画"));
        assert!(list_tags(&conn, Some("comic")).unwrap().iter().any(|t| t.name == "仅漫画"));
    }

    #[test]
    fn test_migrate_legacy_media_type_check_for_novel() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("legacy.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE libraries (
                    id            INTEGER PRIMARY KEY AUTOINCREMENT,
                    name          TEXT NOT NULL,
                    media_type    TEXT NOT NULL CHECK (media_type IN ('game','comic','video','audio')),
                    drive_letter  TEXT,
                    volume_serial TEXT,
                    rel_root      TEXT NOT NULL,
                    scan_mode     TEXT NOT NULL DEFAULT 'auto',
                    enabled       INTEGER NOT NULL DEFAULT 1,
                    last_scan     INTEGER,
                    UNIQUE(volume_serial, rel_root)
                );
                CREATE TABLE items (
                    id              TEXT PRIMARY KEY,
                    library_id      INTEGER NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
                    media_type      TEXT NOT NULL CHECK (media_type IN ('game','comic','video','audio')),
                    category        TEXT,
                    title           TEXT NOT NULL,
                    sort_title      TEXT,
                    rel_path        TEXT NOT NULL,
                    is_archive      INTEGER NOT NULL DEFAULT 0,
                    archive_group   TEXT,
                    external_code   TEXT,
                    file_size       INTEGER NOT NULL DEFAULT 0,
                    file_count      INTEGER NOT NULL DEFAULT 1,
                    mtime           INTEGER NOT NULL DEFAULT 0,
                    cover_rel       TEXT,
                    cover_crop_json TEXT,
                    launch_target   TEXT,
                    launch_args     TEXT,
                    release_date    TEXT,
                    rating          REAL,
                    summary         TEXT,
                    meta_source     TEXT,
                    meta_source_id  TEXT,
                    play_count      INTEGER NOT NULL DEFAULT 0,
                    last_opened_at  INTEGER,
                    progress_json   TEXT,
                    created_at      INTEGER NOT NULL,
                    updated_at      INTEGER NOT NULL,
                    missing         INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE tags (
                    id         INTEGER PRIMARY KEY AUTOINCREMENT,
                    namespace  TEXT NOT NULL DEFAULT 'tag',
                    name       TEXT NOT NULL,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    UNIQUE(namespace, name)
                );
                CREATE TABLE item_tags (
                    item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
                    tag_id  INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
                    PRIMARY KEY (item_id, tag_id)
                );
                INSERT INTO libraries (id, name, media_type, drive_letter, volume_serial, rel_root)
                VALUES (1, '游戏', 'game', 'F', '0AB3-7B3F', '游戏');
                INSERT INTO items (id, library_id, media_type, title, rel_path, rating, created_at, updated_at)
                VALUES ('g1', 1, 'game', '测试游戏', 'TestGame', 5.0, 100, 100);
                INSERT INTO tags (id, namespace, name, sort_order) VALUES (1, 'tag', '神作', 1);
                INSERT INTO item_tags (item_id, tag_id) VALUES ('g1', 1);",
            )
            .unwrap();
        }

        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = open_db(&db_path).unwrap();
        let novel_lib =
            add_library(&conn, "小说", "novel", Some("F"), Some("0AB3-7B3F"), "小说", "auto")
                .unwrap();
        assert_eq!(novel_lib.media_type, "novel");

        // 原游戏数据与标签完整保留
        let g1 = get_item(&conn, &paths, "g1").unwrap();
        assert_eq!(g1.title, "测试游戏");
        assert_eq!(g1.rating, Some(5.0));
        assert_eq!(g1.tags.len(), 1);
        assert_eq!(g1.tags[0].name, "神作");
        assert_eq!(g1.play_time_sec, 0);

        // 验证游玩时长累加、手动编辑与按游玩时长排序
        let total = add_play_time(&conn, "g1", 5400).unwrap();
        assert_eq!(total, 5400);
        let g1_after = get_item(&conn, &paths, "g1").unwrap();
        assert_eq!(g1_after.play_time_sec, 5400);
    }

    #[test]
    fn test_single_circle_enforcement_on_set_toggle_and_batch() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = open_db(&paths.db_path).unwrap();
        let lib = add_library(&conn, "漫画", "comic", Some("F"), Some("1111-2222"), "漫画", "auto").unwrap();
        let now = now_unix();
        conn.execute(
            "INSERT INTO items (id, library_id, media_type, title, rel_path, created_at, updated_at)
             VALUES ('c1', ?1, 'comic', '测试本', 'c1.zip', ?2, ?2)",
            params![lib.id, now],
        )
        .unwrap();

        // set_item_tags 传入多个 circle 时仅保留更完整的合写形式
        set_item_tags(
            &conn,
            "c1",
            &[
                "circle:立花オミナ".to_string(),
                "circle:しまぱん (立花オミナ)".to_string(),
                "纯爱".to_string(),
            ],
        )
        .unwrap();
        let c1 = get_item(&conn, &paths, "c1").unwrap();
        let circles: Vec<&str> = c1
            .tags
            .iter()
            .filter(|t| t.namespace == "circle")
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(circles, vec!["しまぱん (立花オミナ)"]);
        assert!(c1.tags.iter().any(|t| t.namespace == "tag" && t.name == "纯爱"));

        // toggle_item_tag 添加新 circle 时自动替换旧 circle
        let c1 = toggle_item_tag(&conn, &paths, "c1", "circle:新作者").unwrap();
        let circles: Vec<&str> = c1
            .tags
            .iter()
            .filter(|t| t.namespace == "circle")
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(circles, vec!["新作者"]);

        // batch_update_item_tags (add) 添加新 circle 时同样自动替换旧 circle
        batch_update_item_tags(&conn, &["c1".to_string()], "circle:最终作者", "add").unwrap();
        let c1 = get_item(&conn, &paths, "c1").unwrap();
        let circles: Vec<&str> = c1
            .tags
            .iter()
            .filter(|t| t.namespace == "circle")
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(circles, vec!["最终作者"]);
    }

    #[test]
    fn test_daily_backup_and_snapshot_rotation() {
        assert_eq!(yyyymmdd_from_unix(0), "19700101");
        assert_eq!(yyyymmdd_from_unix(1_798_761_600), "20270101");

        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let _conn = open_db(&paths.db_path).unwrap();

        // 同一天连续调用两次 backup_db 只会保留 1 份 daily 文件
        backup_db(&paths, 7).unwrap();
        backup_db(&paths, 7).unwrap();
        let snap_name = backup_snapshot(&paths, "manual", 10).unwrap();
        assert!(snap_name.starts_with("library_snapshot_manual_"));

        let info = get_backup_info(&paths).unwrap();
        assert_eq!(info.daily_count, 1);
        assert_eq!(info.snapshot_count, 1);
        assert_eq!(info.count, 2);
        assert!(info.total_size > 0);
    }

    #[test]
    fn test_missing_cleanup_and_library_stats() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = open_db(&paths.db_path).unwrap();
        let g_lib = add_library(&conn, "游戏", "game", Some("F"), Some("1111-2222"), "游戏", "auto").unwrap();
        let c_lib = add_library(&conn, "漫画", "comic", Some("F"), Some("1111-2222"), "漫画", "auto").unwrap();
        let now = now_unix();

        conn.execute(
            "INSERT INTO items (id, library_id, media_type, title, rel_path, file_size, rating, play_time_sec, is_cleared, missing, created_at, updated_at)
             VALUES ('g_ok', ?1, 'game', '正常游戏', 'ok', 1000, 5.0, 3600, 1, 0, ?2, ?2),
                    ('g_miss', ?1, 'game', '缺失游戏', 'miss', 500, NULL, 0, 0, 1, ?2, ?2)",
            params![g_lib.id, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO items (id, library_id, media_type, title, rel_path, file_size, rating, missing, created_at, updated_at)
             VALUES ('c_ok', ?1, 'comic', '正常漫画', 'c_ok.zip', 200, 4.0, 0, ?2, ?2)",
            params![c_lib.id, now],
        )
        .unwrap();
        set_item_tags(&conn, "g_ok", &["circle:A社".to_string(), "RPG".to_string()]).unwrap();
        set_item_tags(&conn, "c_ok", &["circle:B作者".to_string(), "纯爱".to_string()]).unwrap();

        let stats = get_library_stats(&conn, &paths).unwrap();
        assert_eq!(stats.total_cards, 2);
        assert_eq!(stats.total_size, 1200);
        assert_eq!(stats.total_play_time_sec, 3600);
        assert_eq!(stats.total_cleared, 1);
        assert_eq!(stats.total_rated, 2);
        assert_eq!(stats.total_tagged, 2);
        assert_eq!(stats.total_missing, 1);
        assert_eq!(stats.top_circles.len(), 2);
        assert_eq!(stats.top_tags.len(), 2);
        assert_eq!(stats.game_stats.cards, 1);
        assert_eq!(stats.game_stats.cleared_count, 1);
        assert_eq!(stats.game_stats.play_time_sec, 3600);
        assert_eq!(stats.game_stats.top_circles.len(), 1);
        assert_eq!(stats.game_stats.top_circles[0].name, "A社");
        assert_eq!(stats.game_stats.top_tags[0].name, "RPG");
        assert_eq!(stats.comic_stats.cards, 1);
        assert_eq!(stats.comic_stats.cleared_count, 0);
        assert_eq!(stats.comic_stats.top_circles.len(), 1);
        assert_eq!(stats.comic_stats.top_circles[0].name, "B作者");
        assert_eq!(stats.comic_stats.top_tags[0].name, "纯爱");

        let missing = list_missing_items(&conn).unwrap();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].id, "g_miss");

        // 即使误传正常条目 ID，也绝不会删除 missing = 0 的记录
        let deleted = cleanup_missing_items(&conn, Some(&["g_ok".to_string(), "g_miss".to_string()])).unwrap();
        assert_eq!(deleted, 1);
        assert!(get_item(&conn, &paths, "g_ok").is_ok());
        assert!(list_missing_items(&conn).unwrap().is_empty());
    }
}
