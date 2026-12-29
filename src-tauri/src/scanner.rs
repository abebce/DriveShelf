use crate::cover_crop;
use crate::db::{self, now_unix};
use crate::media;
use crate::models::{CleanupProposal, Item, Library, ScanResult, SidecarMeta};
use crate::portable::{normalize_rel_path, AppPaths};
use image::imageops::FilterType;
use once_cell::sync::Lazy;
use regex::Regex;
use rusqlite::{params, Connection};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use uuid::Uuid;
use walkdir::WalkDir;

pub const SIDECAR_FILENAME: &str = ".driveshelf.json";

static CODE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(?:^|[^A-Za-z0-9])((?:RJ|VJ|BJ)\d{6,8})(?:$|[^0-9])").unwrap());
static PART_RAR_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^(.+?)\.part0*(\d+)\.rar$").unwrap());
static SPLIT_NUM_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^(.+?\.(?:7z|zip))\.(\d{3})$").unwrap());

const ARCHIVE_EXTS: &[&str] = &["zip", "cbz", "rar", "cbr", "7z", "cb7"];
const VIDEO_EXTS: &[&str] = &["mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "ts"];
const AUDIO_EXTS: &[&str] = &["mp3", "flac", "wav", "m4a", "ogg", "opus", "aac", "wma"];
const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "bmp"];

static HASH_CIRCLE_ASCII_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^#([A-Za-z0-9'&._-]+(?: [A-Za-z0-9'&._-]+)*)(?:\s+[^\x00-\x7F])").unwrap());
static HASH_CIRCLE_SIMPLE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^#([^\s]+)\s+").unwrap());
static COMIC_PREFIX_AUTHOR_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:[\(（][^()（）]{1,40}[\)）]\s*)*[\[［【]([^\[\]［］【】]{1,80})[\]］】]\s*(.+)$")
        .unwrap()
});

fn is_non_author_bracket_tag(content: &str) -> bool {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_lowercase();
    const EXACT_BLACKLIST: &[&str] = &[
        "dl版",
        "digital",
        "chinese",
        "english",
        "eng",
        "jp",
        "jpn",
        "japanese",
        "korean",
        "decensored",
        "uncensored",
        "censored",
        "anthology",
        "various",
        "comic",
        "manga",
        "doujin",
        "scan",
        "scans",
        "合集",
        "全彩",
        "短篇",
        "生肉",
        "熟肉",
        "无修正",
        "無修正",
        "有修正",
        "修正",
        "扫描",
        "扫图",
        "个人汉化",
        "個人漢化",
        "中国翻訳",
        "中国翻译",
        "中文翻译",
        "汉化",
        "漢化",
        "翻译",
        "翻訳",
    ];
    if EXACT_BLACKLIST.iter().any(|b| lower == *b) {
        return true;
    }
    const CONTAINS_BLACKLIST: &[&str] = &[
        "汉化",
        "漢化",
        "翻译",
        "翻訳",
        "无修正",
        "無修正",
        "中国语",
        "中国語",
    ];
    CONTAINS_BLACKLIST.iter().any(|b| lower.contains(b))
}

/// 从漫画文件名/标题提取开头的作者/社团标签并清洗显示标题。
/// 示例：
/// - `[坂井] 性行為実習っ! (1 - 2.8) 合集[天希个人汉化]` -> `("性行為実習っ! (1 - 2.8) 合集[天希个人汉化]", Some("坂井"))`
/// - `(C103) [社团 (作者)] 书名 [汉化]` -> `("书名 [汉化]", Some("社团 (作者)"))`
pub fn parse_comic_title_and_author(raw: &str) -> (String, Option<String>) {
    let trimmed = raw.trim();
    let Some(cap) = COMIC_PREFIX_AUTHOR_RE.captures(trimmed) else {
        return (trimmed.to_string(), None);
    };
    let author = cap[1].trim();
    let rest = cap[2].trim();
    if rest.is_empty() || is_non_author_bracket_tag(author) {
        return (trimmed.to_string(), None);
    }
    (rest.to_string(), Some(author.to_string()))
}

fn strip_archive_ext(name: &str) -> &str {
    for ext in [".cbz", ".zip", ".cbr", ".rar", ".cb7", ".7z"] {
        if let Some(stem) = name.strip_suffix(ext) {
            return stem;
        }
        let lower = name.to_lowercase();
        if lower.ends_with(ext) && name.len() >= ext.len() {
            return &name[..name.len() - ext.len()];
        }
    }
    name
}

/// 非破坏性分析漫画标题中开头的 `[作者/社团]` 前缀（不改动硬盘文件）。
pub fn analyze_comic_title_cleanup(item: &Item) -> Option<CleanupProposal> {
    if item.media_type != "comic" || item.is_collection {
        return None;
    }

    let (parsed_title, author_from_title) = parse_comic_title_and_author(&item.title);
    let author_from_path = if item.rel_path.starts_with("__collection__/") {
        None
    } else {
        let base = if item.is_archive {
            strip_archive_ext(&item.rel_path)
        } else {
            item.rel_path.as_str()
        };
        parse_comic_title_and_author(base).1
    };
    let detected_author = author_from_title.clone().or(author_from_path);

    let has_circle_tag = detected_author.as_deref().map_or(true, |a| {
        item.tags
            .iter()
            .any(|t| t.namespace == "circle" && t.name.eq_ignore_ascii_case(a))
    });
    let proposed_circle_tag = if !has_circle_tag {
        detected_author
    } else {
        None
    };

    let title_changed = parsed_title != item.title.trim();
    if !title_changed && proposed_circle_tag.is_none() {
        return None;
    }

    let mut reasons = Vec::new();
    if proposed_circle_tag.is_some() {
        reasons.push("补全作者 Tag");
    }
    if title_changed {
        reasons.push("去掉开头作者前缀");
    }

    Some(CleanupProposal {
        item_id: item.id.clone(),
        current_title: item.title.clone(),
        rel_path: item.rel_path.clone(),
        proposed_title: parsed_title,
        proposed_review: None,
        existing_summary: item.summary.clone().filter(|s| !s.trim().is_empty()),
        proposed_circle_tag,
        reason: reasons.join(" · "),
    })
}

/// 查找漫画文件夹内包含的 `.zip`/`.cbz` 分卷压缩包（按自然排序）。
pub fn find_folder_comic_archives(dir: &Path) -> Vec<PathBuf> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut archives: Vec<PathBuf> = Vec::new();
    for entry in WalkDir::new(dir).max_depth(2).into_iter().filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy();
        if fname.starts_with('.') {
            continue;
        }
        if ext_in(entry.path(), &["zip", "cbz"]) {
            archives.push(entry.path().to_path_buf());
        }
    }
    archives.sort_by(|a, b| {
        let ra = a
            .strip_prefix(dir)
            .map(normalize_rel_path)
            .unwrap_or_else(|_| a.to_string_lossy().into_owned());
        let rb = b
            .strip_prefix(dir)
            .map(normalize_rel_path)
            .unwrap_or_else(|_| b.to_string_lossy().into_owned());
        nat_cmp(&ra, &rb)
    });
    archives
}

pub fn extract_external_code(name: &str) -> Option<String> {
    CODE_RE
        .captures(name)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_uppercase())
}

/// 从 `#社团名 作品名`（如 `#Hangover Cat 一诺千劫`、`#にゅう工房 一次性...`）自动提取社团名。
pub fn extract_hash_circle(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if !trimmed.starts_with('#') {
        return None;
    }
    if let Some(cap) = HASH_CIRCLE_ASCII_RE.captures(trimmed) {
        let c = cap[1].trim();
        if !c.is_empty() {
            return Some(c.to_string());
        }
    }
    if let Some(cap) = HASH_CIRCLE_SIMPLE_RE.captures(trimmed) {
        let c = cap[1].trim();
        if !c.is_empty() {
            return Some(c.to_string());
        }
    }
    None
}

/// 返回 (archive_group_key, is_primary_volume)。非首卷将在扫描中跳过重复建条。
pub fn classify_archive_volume(filename: &str) -> (Option<String>, bool) {
    if let Some(cap) = PART_RAR_RE.captures(filename) {
        let base = cap[1].to_lowercase();
        let part: usize = cap[2].parse().unwrap_or(1);
        return (Some(base), part == 1);
    }
    if let Some(cap) = SPLIT_NUM_RE.captures(filename) {
        let base = cap[1].to_lowercase();
        let part: usize = cap[2].parse().unwrap_or(1);
        return (Some(base), part == 1);
    }
    (None, true)
}

pub fn is_archive_file(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    if PART_RAR_RE.is_match(&name) || SPLIT_NUM_RE.is_match(&name) {
        return true;
    }
    ext_in(path, ARCHIVE_EXTS)
}

fn ext_in(path: &Path, exts: &[&str]) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|s| exts.contains(&s.to_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn score_game_exe(exe_path: &Path, root_dir: &Path) -> i32 {
    let name = exe_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let bad_keywords = [
        "unins",
        "setup",
        "install",
        "crash",
        "unitycrash",
        "redist",
        "vcredist",
        "dxsetup",
        "updater",
        "config",
        "launcher",
        "dotnet",
        "physx",
        "helper",
    ];
    let mut score = 100;
    for bad in bad_keywords {
        if name.contains(bad) {
            score -= 80;
        }
    }
    let depth = exe_path
        .strip_prefix(root_dir)
        .map(|p| p.components().count())
        .unwrap_or(3);
    if depth == 1 {
        score += 30;
    } else if depth == 2 {
        score += 10;
    } else {
        score -= (depth as i32) * 5;
    }
    if let Ok(meta) = exe_path.metadata() {
        let mb = meta.len() / (1024 * 1024);
        if mb >= 1 && mb <= 200 {
            score += 15;
        }
    }
    // Unity 引擎惯例：<GameName>.exe 与 <GameName>_Data 同目录
    if let (Some(parent), Some(stem)) = (exe_path.parent(), exe_path.file_stem().and_then(|s| s.to_str())) {
        if parent.join(format!("{stem}_Data")).is_dir() {
            score += 45;
        }
    }
    score
}

pub fn list_game_executables(dir: &Path) -> Vec<String> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut found: Vec<(i32, String)> = Vec::new();
    for entry in WalkDir::new(dir).max_depth(3).into_iter().filter_map(|e| e.ok()) {
        if entry.file_type().is_file()
            && entry
                .path()
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("exe"))
                .unwrap_or(false)
        {
            let s = score_game_exe(entry.path(), dir);
            if let Ok(rel) = entry.path().strip_prefix(dir) {
                found.push((s, normalize_rel_path(rel)));
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| nat_cmp(&a.1, &b.1)));
    found.into_iter().map(|(_, p)| p).collect()
}

pub fn find_best_game_exe(dir: &Path) -> Option<String> {
    list_game_executables(dir).into_iter().next()
}

fn looks_like_embedded_review(head: &str, tail: &str) -> bool {
    if head.is_empty() || tail.is_empty() {
        return false;
    }
    // 纯英文/ASCII 标题（如 "NTR office"）不拆分
    let has_non_ascii = head.chars().any(|c| !c.is_ascii()) || tail.chars().any(|c| !c.is_ascii());
    if !has_non_ascii {
        return false;
    }
    let tail_first = tail.chars().next().unwrap_or(' ');
    if matches!(
        tail_first,
        '&' | '+' | '×' | '～' | '~' | '(' | '（' | '[' | '【' | '-' | '—' | '–' | ':' | '：' | '/' | '|' | '·' | '☆' | '★' | '第'
    ) {
        return false;
    }
    let tail_lower = tail.to_lowercase();
    for prefix in ["vol", "part", "ver", "dlc", "sp", "ex", "ep", "v0", "v1", "v2", "v3"] {
        if tail_lower.starts_with(prefix) {
            return false;
        }
    }
    if let Some(head_last) = head.chars().last() {
        if matches!(head_last, '&' | '+' | '×' | '-' | '—' | '：' | ':' | '☆' | '★' | '·') {
            return false;
        }
    }
    // 短角色名/副标题感叹（如 "沙利叶！"）不误拆为评价
    let tail_chars = tail.chars().count();
    let has_clause_sep = tail.contains(' ') || tail.contains('，') || tail.contains(',');
    if !has_clause_sep
        && tail_chars <= 5
        && tail.ends_with(['！', '!', '♪', '？', '?'])
    {
        return false;
    }
    true
}

/// 非破坏性分析游戏标题中内嵌的 `#社团` 前缀与手写评语，生成可预览确认的整理建议（不改动硬盘文件）。
pub fn analyze_title_cleanup(item: &Item) -> Option<CleanupProposal> {
    if item.media_type != "game" {
        return None;
    }

    let circle_from_title = extract_hash_circle(&item.title);
    let circle_from_path = extract_hash_circle(&item.rel_path);
    let detected_circle = circle_from_title.clone().or(circle_from_path);

    let has_circle_tag = detected_circle.as_deref().map_or(true, |c| {
        item.tags
            .iter()
            .any(|t| t.namespace == "circle" && t.name.eq_ignore_ascii_case(c))
    });
    let proposed_circle_tag = if !has_circle_tag {
        detected_circle.clone()
    } else {
        None
    };

    let mut working_title = item.title.trim().to_string();
    let mut stripped_prefix = false;
    if let Some(c) = &circle_from_title {
        let prefix = format!("#{c}");
        if let Some(rest) = working_title.strip_prefix(&prefix) {
            let trimmed_rest = rest.trim();
            if !trimmed_rest.is_empty() {
                working_title = trimmed_rest.to_string();
                stripped_prefix = true;
            }
        }
    }

    let mut proposed_title = working_title.clone();
    let mut proposed_review: Option<String> = None;

    if let Some(ws_idx) = working_title.find(char::is_whitespace) {
        let head = working_title[..ws_idx].trim();
        let tail = working_title[ws_idx..].trim();
        if looks_like_embedded_review(head, tail) {
            proposed_title = head.to_string();
            let already_in_summary = item
                .summary
                .as_deref()
                .map(|s| s.contains(tail))
                .unwrap_or(false);
            if !already_in_summary {
                proposed_review = Some(tail.to_string());
            }
        }
    }

    let title_changed = proposed_title != item.title.trim();
    if !title_changed && proposed_review.is_none() && proposed_circle_tag.is_none() {
        return None;
    }

    let mut reasons = Vec::new();
    if proposed_review.is_some() {
        reasons.push("拆出评语到「我的评价」");
    }
    if proposed_circle_tag.is_some() {
        reasons.push("补全社团 Tag");
    }
    if stripped_prefix {
        reasons.push("清理 #社团 前缀");
    }

    Some(CleanupProposal {
        item_id: item.id.clone(),
        current_title: item.title.clone(),
        rel_path: item.rel_path.clone(),
        proposed_title,
        proposed_review,
        existing_summary: item.summary.clone().filter(|s| !s.trim().is_empty()),
        proposed_circle_tag,
        reason: reasons.join(" · "),
    })
}

pub fn sidecar_path_for(abs_path: &Path, is_file: bool) -> PathBuf {
    if is_file {
        let fname = abs_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("item");
        abs_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(format!(".driveshelf-{fname}.json"))
    } else {
        abs_path.join(SIDECAR_FILENAME)
    }
}

pub fn read_sidecar(abs_path: &Path, is_file: bool) -> Option<SidecarMeta> {
    let sp = sidecar_path_for(abs_path, is_file);
    let data = fs::read_to_string(sp).ok()?;
    serde_json::from_str(&data).ok()
}

pub fn write_sidecar(abs_path: &Path, is_file: bool, meta: &SidecarMeta) -> Result<(), String> {
    let sp = sidecar_path_for(abs_path, is_file);
    let json = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    fs::write(&sp, json).map_err(|e| format!("写入侧边文件失败 {}: {e}", sp.display()))?;
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        // 尽量设为隐藏属性（失败不阻断流程）
        let _wide: Vec<u16> = sp.as_os_str().encode_wide().chain(Some(0)).collect();
        let _ = std::process::Command::new("attrib")
            .args(["+H", &sp.to_string_lossy()])
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .output();
    }
    Ok(())
}

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

fn calc_stats(path: &Path) -> (i64, i64, i64) {
    let mut size: i64 = 0;
    let mut count: i64 = 0;
    let mut latest_mtime: i64 = 0;

    if path.is_file() {
        if let Ok(m) = path.metadata() {
            size = m.len() as i64;
            count = 1;
            latest_mtime = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
        }
    } else {
        let folder_mtime = path
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        // 避免遍历超大游戏目录耗时过久，只统计前 2 层作为快速增量指纹；
        // 忽略 .driveshelf* 侧边文件，防止写标签/评分/时长后误导扫描认为文件夹内容已变更
        let mut content_latest_mtime: i64 = 0;
        for entry in WalkDir::new(path).max_depth(2).into_iter().filter_map(|e| e.ok()) {
            if entry.file_type().is_file() {
                if entry.file_name().to_string_lossy().starts_with(".driveshelf") {
                    continue;
                }
                count += 1;
                if let Ok(m) = entry.metadata() {
                    size += m.len() as i64;
                    if let Ok(mod_time) = m.modified() {
                        if let Ok(secs) = mod_time.duration_since(std::time::UNIX_EPOCH) {
                            let s = secs.as_secs() as i64;
                            if s > content_latest_mtime {
                                content_latest_mtime = s;
                            }
                        }
                    }
                }
            }
        }
        latest_mtime = if count > 0 {
            content_latest_mtime
        } else {
            folder_mtime
        };
    }
    (size, count.max(1), latest_mtime)
}

pub fn save_cover_bytes(img_bytes: &[u8], out_path: &Path) -> Result<(), String> {
    let img = image::load_from_memory(img_bytes).map_err(|e| format!("解码封面图片失败: {e}"))?;
    let thumb = if img.width() > 960 || img.height() > 960 {
        img.resize(960, 960, FilterType::CatmullRom)
    } else {
        img
    };
    thumb
        .save_with_format(out_path, image::ImageFormat::WebP)
        .map_err(|e| format!("保存 WebP 封面失败: {e}"))?;
    Ok(())
}

pub fn find_folder_cover(dir: &Path) -> Option<PathBuf> {
    let preferred = [
        "cover",
        "folder",
        "poster",
        "front",
        "thumbnail",
        "title",
        "main",
        "illust",
        "主要形象圖",
        "主要形象图",
    ];
    let mut images: Vec<PathBuf> = Vec::new();
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.filter_map(|e| e.ok()) {
        let p = entry.path();
        if p.is_file() && ext_in(&p, IMAGE_EXTS) {
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            if preferred.iter().any(|k| stem == *k || stem.starts_with(k)) {
                return Some(p);
            }
            images.push(p);
        }
    }
    images.sort();
    images.into_iter().next()
}

pub fn extract_zip_first_image(zip_path: &Path) -> Option<Vec<u8>> {
    let file = File::open(zip_path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let mut names: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_string();
            let p = Path::new(&name);
            if ext_in(p, IMAGE_EXTS) {
                names.push(name);
            }
        }
    }
    names.sort_by(|a, b| nat_cmp(a, b));
    let first = names.first()?;
    let mut entry = archive.by_name(first).ok()?;
    let mut buf = Vec::new();
    entry.read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn consume_optional_frac(iter: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<u128> {
    let mut lookahead = iter.clone();
    if lookahead.next() != Some('.') {
        return None;
    }
    let Some(&first) = lookahead.peek() else {
        return None;
    };
    if !first.is_ascii_digit() {
        return None;
    }
    iter.next(); // '.'
    let mut sf = String::new();
    while let Some(&c) = iter.peek() {
        if c.is_ascii_digit() {
            sf.push(c);
            iter.next();
        } else {
            break;
        }
    }
    Some(sf.parse().unwrap_or(0))
}

pub fn nat_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ia = a.chars().peekable();
    let mut ib = b.chars().peekable();
    loop {
        match (ia.peek(), ib.peek()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(ca), Some(cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let mut sa = String::new();
                while let Some(&c) = ia.peek() {
                    if c.is_ascii_digit() {
                        sa.push(c);
                        ia.next();
                    } else {
                        break;
                    }
                }
                let mut sb = String::new();
                while let Some(&c) = ib.peek() {
                    if c.is_ascii_digit() {
                        sb.push(c);
                        ib.next();
                    } else {
                        break;
                    }
                }
                let na: u128 = sa.parse().unwrap_or(0);
                let nb: u128 = sb.parse().unwrap_or(0);
                if na != nb {
                    return na.cmp(&nb);
                }
                let fa = consume_optional_frac(&mut ia);
                let fb = consume_optional_frac(&mut ib);
                if fa != fb {
                    return fa.cmp(&fb);
                }
            }
            (Some(ca), Some(cb)) => {
                let la = ca.to_lowercase().next().unwrap_or(*ca);
                let lb = cb.to_lowercase().next().unwrap_or(*cb);
                if la != lb {
                    return la.cmp(&lb);
                }
                ia.next();
                ib.next();
            }
        }
    }
}

/// 提取并应用三层封面策略（第 1 层正常保真 / 第 2 层保守自动裁剪），返回 `(cover_rel, cover_crop_json)`。
pub fn extract_cover_for_item(
    abs_path: &Path,
    media_type: &str,
    is_file: bool,
    item_id: &str,
    paths: &AppPaths,
    ffmpeg_path: Option<&Path>,
) -> Option<(String, Option<String>)> {
    let rel = format!("{item_id}.webp");
    let out = paths.covers_dir.join(&rel);

    // 1. 先尝试直接取图片封面（文件夹封面图 / zip 首图 / EPUB 内嵌封面）
    let img_bytes = if is_file {
        if ext_in(abs_path, &["zip", "cbz"]) {
            extract_zip_first_image(abs_path)
        } else if ext_in(abs_path, &["epub"]) {
            crate::novel::extract_epub_cover(abs_path)
        } else {
            None
        }
    } else {
        find_folder_cover(abs_path)
            .and_then(|p| fs::read(p).ok())
            .or_else(|| {
                if media_type == "comic" {
                    let archives = find_folder_comic_archives(abs_path);
                    archives.first().and_then(|p| extract_zip_first_image(p))
                } else {
                    None
                }
            })
    };
    if let Some(bytes) = img_bytes {
        if let Ok(img) = image::load_from_memory(&bytes) {
            let target_ratio = cover_crop::target_ratio_for_media(media_type);
            let (processed, crop_meta) = cover_crop::analyze_and_auto_crop(&img, target_ratio);
            if cover_crop::save_dynamic_webp(&processed, cover_crop::DISPLAY_MAX_DIM, &out).is_ok() {
                let crop_json = crop_meta.and_then(|m| serde_json::to_string(&m).ok());
                return Some((rel, crop_json));
            }
        }
    }

    // 2. 视频条目无现成封面图时，若存在 ffmpeg 则自动截帧生成 WebP 缩略图
    if media_type == "video" {
        if let Some(ff) = ffmpeg_path {
            if let Some(video_file) = media::find_primary_video(abs_path) {
                if media::extract_video_thumbnail(ff, &video_file, &out).is_ok() {
                    return Some((rel, None));
                }
            }
        }
    }

    None
}

/// 扫描补封面：严格跳过已有且缓存文件真实存在的封面；仅在缺失时自动提取。
fn ensure_cover_if_missing(
    conn: &Connection,
    paths: &AppPaths,
    item_id: &str,
    abs: &Path,
    media_type: &str,
    is_file: bool,
    ffmpeg_path: Option<&Path>,
) -> Result<bool, String> {
    if let Some(existing_rel) = db::get_item_cover_rel(conn, item_id)? {
        if !existing_rel.trim().is_empty() && paths.covers_dir.join(&existing_rel).is_file() {
            return Ok(false);
        }
    }
    if let Some((rel, crop_json)) =
        extract_cover_for_item(abs, media_type, is_file, item_id, paths, ffmpeg_path)
    {
        db::update_item_cover_with_crop(conn, item_id, Some(&rel), crop_json.as_deref())?;
        return Ok(true);
    }
    Ok(false)
}

/// 根据资源库名/相对路径与文件数自动判断视频分类（`movie` | `series`）。
pub fn detect_video_category(lib: &Library, abs_path: &Path) -> Option<String> {
    if lib.media_type != "video" {
        return None;
    }
    let hint = format!("{} {}", lib.name, lib.rel_root).to_lowercase();
    if hint.contains("电影") || hint.contains("movie") {
        return Some("movie".to_string());
    }
    if hint.contains("电视剧") || hint.contains("剧集") || hint.contains("番剧") || hint.contains("series") {
        return Some("series".to_string());
    }
    if media::count_video_files(abs_path) >= 2 {
        Some("series".to_string())
    } else {
        Some("movie".to_string())
    }
}

pub fn scan_library(
    conn: &Connection,
    paths: &AppPaths,
    lib: &Library,
    write_sidecar_enabled: bool,
    ffmpeg_path: Option<&Path>,
) -> Result<ScanResult, String> {
    let lib_root = paths.resolve_library_root(
        lib.drive_letter.as_deref(),
        lib.volume_serial.as_deref(),
        &lib.rel_root,
    )?;
    let mut result = ScanResult {
        library_id: lib.id,
        library_name: lib.name.clone(),
        added: 0,
        updated: 0,
        recovered: 0,
        unchanged: 0,
        marked_missing: 0,
        errors: Vec::new(),
    };

    if !lib_root.exists() {
        result
            .errors
            .push(format!("资源库目录不存在: {}", lib_root.display()));
        return Ok(result);
    }

    let entries = fs::read_dir(&lib_root)
        .map_err(|e| format!("读取目录失败 {}: {e}", lib_root.display()))?;
    let mut seen_ids: HashSet<String> = HashSet::new();
    let now = now_unix();

    for entry in entries.filter_map(|e| e.ok()) {
        let abs = entry.path();
        let fname = entry.file_name().to_string_lossy().into_owned();
        if fname.starts_with('.') || fname.starts_with('$') || fname == "System Volume Information" {
            continue;
        }
        let is_file = abs.is_file();
        if is_file {
            let valid = match lib.media_type.as_str() {
                "video" => ext_in(&abs, VIDEO_EXTS) || is_archive_file(&abs),
                "comic" => is_archive_file(&abs),
                "audio" => ext_in(&abs, AUDIO_EXTS) || is_archive_file(&abs),
                "game" => is_archive_file(&abs),
                "novel" => crate::novel::is_novel_file(&abs),
                _ => false,
            };
            if !valid {
                continue;
            }
        }

        let (archive_group, is_primary) = if is_file && is_archive_file(&abs) {
            classify_archive_volume(&fname)
        } else {
            (None, true)
        };
        if !is_primary {
            continue;
        }

        let rel_path = fname.clone();
        let (file_size, file_count, mtime) = calc_stats(&abs);
        let folder_vol_count: i64 = if !is_file && lib.media_type == "comic" {
            let cnt = find_folder_comic_archives(&abs).len() as i64;
            if cnt >= 2 { cnt } else { 0 }
        } else {
            0
        };
        let sidecar = read_sidecar(&abs, is_file);
        let external_code = sidecar
            .as_ref()
            .and_then(|s| s.external_code.clone())
            .or_else(|| extract_external_code(&fname));
        let title_default = if is_file {
            abs.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&fname)
                .to_string()
        } else {
            fname.clone()
        };

        // 1. 先按侧边文件 UUID 找回（支持手动改名、移动、换盘符）
        // 仅当位置/内容确实变化时才更新对应字段，未变化时绝不刷 updated_at，保证卡片排序稳定
        if let Some(sc) = &sidecar {
            if let Some((old_lib_id, old_rel_path, old_size, old_count, _old_mtime, _old_cover)) =
                db::get_item_scan_state(conn, &sc.id)?
            {
                let category = sc
                    .category
                    .clone()
                    .or_else(|| detect_video_category(lib, &abs));
                let same_location = old_lib_id == lib.id && old_rel_path == rel_path;
                let same_content = old_size == file_size && old_count == file_count;
                seen_ids.insert(sc.id.clone());

                if same_location && same_content {
                    conn.execute(
                        "UPDATE items SET category=COALESCE(category, ?1), mtime=?2,
                         archive_group=?3, volume_count=?4, missing=0 WHERE id=?5",
                        params![category, mtime, archive_group, folder_vol_count, sc.id],
                    )
                    .map_err(|e| e.to_string())?;
                    if ensure_cover_if_missing(
                        conn,
                        paths,
                        &sc.id,
                        &abs,
                        &lib.media_type,
                        is_file,
                        ffmpeg_path,
                    )? {
                        result.updated += 1;
                    } else {
                        result.unchanged += 1;
                    }
                } else if !same_location {
                    // 改名或移动：找回记录，保留原 updated_at（除非文件内容本身也变了）
                    if same_content {
                        conn.execute(
                            "UPDATE items SET library_id=?1, rel_path=?2, category=COALESCE(category, ?3),
                             mtime=?4, archive_group=?5, missing=0 WHERE id=?6",
                            params![lib.id, rel_path, category, mtime, archive_group, sc.id],
                        )
                        .map_err(|e| e.to_string())?;
                    } else {
                        conn.execute(
                            "UPDATE items SET library_id=?1, rel_path=?2, category=COALESCE(category, ?3),
                             file_size=?4, file_count=?5, mtime=?6, archive_group=?7, missing=0, updated_at=?8
                             WHERE id=?9",
                            params![
                                lib.id,
                                rel_path,
                                category,
                                file_size,
                                file_count,
                                mtime,
                                archive_group,
                                now,
                                sc.id
                            ],
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    let _ = ensure_cover_if_missing(
                        conn,
                        paths,
                        &sc.id,
                        &abs,
                        &lib.media_type,
                        is_file,
                        ffmpeg_path,
                    )?;
                    result.recovered += 1;
                } else {
                    conn.execute(
                        "UPDATE items SET category=COALESCE(category, ?1), file_size=?2, file_count=?3,
                         mtime=?4, archive_group=?5, missing=0, updated_at=?6 WHERE id=?7",
                        params![category, file_size, file_count, mtime, archive_group, now, sc.id],
                    )
                    .map_err(|e| e.to_string())?;
                    let _ = ensure_cover_if_missing(
                        conn,
                        paths,
                        &sc.id,
                        &abs,
                        &lib.media_type,
                        is_file,
                        ffmpeg_path,
                    )?;
                    result.updated += 1;
                }
                continue;
            }
        }

        // 2. 按当前路径增量比对
        if let Some((existing_id, old_mtime, old_size, old_cover)) =
            db::find_item_id_by_path(conn, lib.id, &rel_path)?
        {
            seen_ids.insert(existing_id.clone());
            let old_count = db::get_item_scan_state(conn, &existing_id)?
                .map(|(_, _, _, c, _, _)| c)
                .unwrap_or(file_count);
            if old_size == file_size && old_count == file_count {
                // 资源实际大小与文件数未变：只安静同步 mtime、volume_count 与 missing=0，绝不改 updated_at
                if old_mtime != mtime {
                    conn.execute(
                        "UPDATE items SET mtime=?1, volume_count=?2, missing=0 WHERE id=?3",
                        params![mtime, folder_vol_count, existing_id],
                    )
                    .map_err(|e| e.to_string())?;
                } else {
                    conn.execute(
                        "UPDATE items SET volume_count=?1, missing=0 WHERE id=?2",
                        params![folder_vol_count, existing_id],
                    )
                    .map_err(|e| e.to_string())?;
                }
                if ensure_cover_if_missing(
                    conn,
                    paths,
                    &existing_id,
                    &abs,
                    &lib.media_type,
                    is_file,
                    ffmpeg_path,
                )? {
                    result.updated += 1;
                } else {
                    result.unchanged += 1;
                }
            } else {
                let has_valid_cover = old_cover
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(|r| paths.covers_dir.join(r).is_file())
                    .unwrap_or(false);
                if has_valid_cover {
                    conn.execute(
                        "UPDATE items SET file_size=?1, file_count=?2, mtime=?3,
                         archive_group=?4, missing=0, updated_at=?5 WHERE id=?6",
                        params![
                            file_size,
                            file_count,
                            mtime,
                            archive_group,
                            now,
                            existing_id
                        ],
                    )
                    .map_err(|e| e.to_string())?;
                } else {
                    let extracted = extract_cover_for_item(
                        &abs,
                        &lib.media_type,
                        is_file,
                        &existing_id,
                        paths,
                        ffmpeg_path,
                    );
                    let cover_rel = extracted.as_ref().map(|(r, _)| r.clone());
                    let crop_json = extracted.and_then(|(_, c)| c);
                    conn.execute(
                        "UPDATE items SET file_size=?1, file_count=?2, mtime=?3, cover_rel=?4,
                         cover_crop_json=?5, archive_group=?6, missing=0, updated_at=?7 WHERE id=?8",
                        params![
                            file_size,
                            file_count,
                            mtime,
                            cover_rel,
                            crop_json,
                            archive_group,
                            now,
                            existing_id
                        ],
                    )
                    .map_err(|e| e.to_string())?;
                }
                result.updated += 1;
            }
            continue;
        }

        // 3. 新建条目（若有侧边文件则复用其 UUID 与元数据）
        let id = sidecar
            .as_ref()
            .map(|s| s.id.clone())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let category = sidecar
            .as_ref()
            .and_then(|s| s.category.clone())
            .or_else(|| detect_video_category(lib, &abs));
        let (clean_default_title, comic_auto_author) = if lib.media_type == "comic" {
            parse_comic_title_and_author(&title_default)
        } else {
            (title_default, None)
        };
        let title = sidecar
            .as_ref()
            .map(|s| s.title.clone())
            .unwrap_or(clean_default_title);
        let is_archive = is_file && is_archive_file(&abs);
        let launch_target = sidecar
            .as_ref()
            .and_then(|s| s.launch_target.clone())
            .or_else(|| {
                if !is_file && lib.media_type == "game" {
                    find_best_game_exe(&abs)
                } else {
                    None
                }
            });
        let launch_args = sidecar.as_ref().and_then(|s| s.launch_args.clone());
        let release_date = sidecar.as_ref().and_then(|s| s.release_date.clone());
        let rating = sidecar.as_ref().and_then(|s| s.rating);
        let summary = sidecar.as_ref().and_then(|s| s.summary.clone());
        let play_time_sec = sidecar.as_ref().map(|s| s.play_time_sec.max(0)).unwrap_or(0);
        let extracted_cover = extract_cover_for_item(
            &abs,
            &lib.media_type,
            is_file,
            &id,
            paths,
            ffmpeg_path,
        );
        let cover_rel = extracted_cover.as_ref().map(|(r, _)| r.clone());
        let cover_crop_json = extracted_cover.and_then(|(_, c)| c);

        conn.execute(
            "INSERT INTO items (
                id, library_id, media_type, category, title, rel_path, is_archive, archive_group,
                external_code, file_size, file_count, mtime, cover_rel, cover_crop_json,
                launch_target, launch_args, release_date, rating, summary, play_time_sec, meta_source, created_at,
                updated_at, missing, volume_count
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,'local',?21,?21,0,?22)",
            params![
                id,
                lib.id,
                lib.media_type,
                category,
                title,
                rel_path,
                if is_archive { 1 } else { 0 },
                archive_group,
                external_code,
                file_size,
                file_count,
                mtime,
                cover_rel,
                cover_crop_json,
                launch_target,
                launch_args,
                release_date,
                rating,
                summary,
                play_time_sec,
                now,
                folder_vol_count
            ],
        )
        .map_err(|e| e.to_string())?;

        let mut auto_tags: Vec<String> = extract_hash_circle(&fname)
            .map(|c| vec![format!("circle:{c}")])
            .unwrap_or_default();
        if lib.media_type == "comic" && auto_tags.is_empty() {
            let folder_author = comic_auto_author.or_else(|| {
                if !is_file {
                    find_folder_comic_archives(&abs).into_iter().find_map(|p| {
                        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                        parse_comic_title_and_author(stem).1
                    })
                } else {
                    None
                }
            });
            if let Some(author) = folder_author {
                auto_tags.push(format!("circle:{author}"));
            }
        }
        if lib.media_type == "novel" && auto_tags.is_empty() {
            let novel_author = if is_file && ext_in(&abs, &["epub"]) {
                crate::novel::extract_epub_author(&abs)
            } else {
                crate::novel::extract_filename_author(&fname)
            };
            if let Some(author) = novel_author {
                auto_tags.push(format!("circle:{author}"));
            }
        }

        if let Some(sc) = &sidecar {
            db::set_item_tags(conn, &id, &sc.tags)?;
        } else {
            if !auto_tags.is_empty() {
                db::set_item_tags(conn, &id, &auto_tags)?;
            }
            if write_sidecar_enabled {
                let meta = SidecarMeta {
                    id: id.clone(),
                    media_type: lib.media_type.clone(),
                    category,
                    title: title.clone(),
                    external_code: external_code.clone(),
                    release_date,
                    rating,
                    summary,
                    launch_target: launch_target.clone(),
                    launch_args,
                    play_time_sec,
                    tags: auto_tags,
                };
                if let Err(e) = write_sidecar(&abs, is_file, &meta) {
                    result.errors.push(e);
                }
            }
        }

        seen_ids.insert(id);
        result.added += 1;
    }

    // 标记本库中未再命中的资源为 missing（绝不静默删掉用户记录，且忽略虚拟合集外壳）
    let mut stmt = conn
        .prepare("SELECT id FROM items WHERE library_id = ?1 AND missing = 0 AND is_collection = 0")
        .map_err(|e| e.to_string())?;
    let existing_ids: Vec<String> = stmt
        .query_map(params![lib.id], |r| r.get(0))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    for eid in existing_ids {
        if !seen_ids.contains(&eid) {
            conn.execute("UPDATE items SET missing = 1 WHERE id = ?1", params![eid])
                .map_err(|e| e.to_string())?;
            result.marked_missing += 1;
        }
    }

    db::sync_collection_statuses(conn, lib.id)?;

    conn.execute(
        "UPDATE libraries SET last_scan = ?1 WHERE id = ?2",
        params![now, lib.id],
    )
    .map_err(|e| e.to_string())?;

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_external_code() {
        assert_eq!(
            extract_external_code("[Circle] タイトル (RJ01234567)"),
            Some("RJ01234567".to_string())
        );
        assert_eq!(
            extract_external_code("vj123456_game"),
            Some("VJ123456".to_string())
        );
        assert_eq!(
            extract_external_code("RJ01227193RJ01227193_mp4"),
            Some("RJ01227193".to_string())
        );
        assert_eq!(extract_external_code("regular_movie_2025"), None);
    }

    #[test]
    fn test_extract_hash_circle() {
        assert_eq!(
            extract_hash_circle("#Hangover Cat 一诺千劫"),
            Some("Hangover Cat".to_string())
        );
        assert_eq!(
            extract_hash_circle("#I'm moralist 禁亲圣交"),
            Some("I'm moralist".to_string())
        );
        assert_eq!(
            extract_hash_circle("#にゅう工房 一次性交易大师"),
            Some("にゅう工房".to_string())
        );
        assert_eq!(
            extract_hash_circle("#NTRMAN 乔娜"),
            Some("NTRMAN".to_string())
        );
        assert_eq!(extract_hash_circle("乡村狂想曲"), None);
    }

    #[test]
    fn test_parse_comic_title_and_author() {
        assert_eq!(
            parse_comic_title_and_author("[坂井] 性行為実習っ! (1 - 2.8) 合集[天希个人汉化]"),
            (
                "性行為実習っ! (1 - 2.8) 合集[天希个人汉化]".to_string(),
                Some("坂井".to_string())
            )
        );
        assert_eq!(
            parse_comic_title_and_author("(C103) [社团 (作者)] 书名 [汉化]"),
            (
                "书名 [汉化]".to_string(),
                Some("社团 (作者)".to_string())
            )
        );
        assert_eq!(
            parse_comic_title_and_author("【坂井】 标题"),
            ("标题".to_string(), Some("坂井".to_string()))
        );
        // 跳过常见非作者方括号词
        assert_eq!(
            parse_comic_title_and_author("[中国翻訳] 某漫画"),
            ("[中国翻訳] 某漫画".to_string(), None)
        );
        assert_eq!(
            parse_comic_title_and_author("[DL版] 某漫画"),
            ("[DL版] 某漫画".to_string(), None)
        );
        assert_eq!(
            parse_comic_title_and_author("[天希个人汉化] 某漫画"),
            ("[天希个人汉化] 某漫画".to_string(), None)
        );
        // 空标题保护
        assert_eq!(
            parse_comic_title_and_author("[坂井]   "),
            ("[坂井]".to_string(), None)
        );
    }

    #[test]
    fn test_analyze_comic_title_cleanup() {
        let mut item = dummy_game_item(
            "[坂井] 性行為実習っ! (1 - 2.8) 合集[天希个人汉化]",
            "[坂井] 性行為実習っ! (1 - 2.8) 合集[天希个人汉化].zip",
            None,
        );
        item.media_type = "comic".into();
        item.is_archive = true;
        let p = analyze_comic_title_cleanup(&item).unwrap();
        assert_eq!(p.proposed_title, "性行為実習っ! (1 - 2.8) 合集[天希个人汉化]");
        assert_eq!(p.proposed_circle_tag.as_deref(), Some("坂井"));

        // 已有作者 Tag 时不再重复提议补全
        item.title = "性行為実習っ! (1 - 2.8) 合集[天希个人汉化]".into();
        item.tags = vec![crate::models::Tag {
            id: 1,
            namespace: "circle".into(),
            name: "坂井".into(),
            count: 1,
            sort_order: 1,
        }];
        assert!(analyze_comic_title_cleanup(&item).is_none());
    }

    #[test]
    fn test_classify_archive_volume() {
        assert_eq!(
            classify_archive_volume("game.part1.rar"),
            (Some("game".to_string()), true)
        );
        assert_eq!(
            classify_archive_volume("game.part2.rar"),
            (Some("game".to_string()), false)
        );
        assert_eq!(
            classify_archive_volume("comic.7z.001"),
            (Some("comic.7z".to_string()), true)
        );
        assert_eq!(
            classify_archive_volume("comic.7z.002"),
            (Some("comic.7z".to_string()), false)
        );
        assert_eq!(classify_archive_volume("book.cbz"), (None, true));
    }

    #[test]
    fn test_score_game_exe() {
        let root = Path::new(r"E:\Games\MyGame");
        let main_exe = Path::new(r"E:\Games\MyGame\MyGame.exe");
        let unins = Path::new(r"E:\Games\MyGame\unins000.exe");
        let crash = Path::new(r"E:\Games\MyGame\UnityCrashHandler64.exe");
        assert!(score_game_exe(main_exe, root) > score_game_exe(unins, root));
        assert!(score_game_exe(main_exe, root) > score_game_exe(crash, root));
    }

    #[test]
    fn test_nat_cmp() {
        let mut arr = vec!["10.jpg", "2.jpg", "1.jpg"];
        arr.sort_by(|a, b| nat_cmp(a, b));
        assert_eq!(arr, vec!["1.jpg", "2.jpg", "10.jpg"]);

        let mut vols = vec![
            "性行為実習っ! 2.8.cbz",
            "性行為実習っ! 3.cbz",
            "性行為実習っ! 2.cbz",
            "性行為実習っ! 2.10.cbz",
            "性行為実習っ! 1.cbz",
        ];
        vols.sort_by(|a, b| nat_cmp(a, b));
        assert_eq!(
            vols,
            vec![
                "性行為実習っ! 1.cbz",
                "性行為実習っ! 2.cbz",
                "性行為実習っ! 2.8.cbz",
                "性行為実習っ! 2.10.cbz",
                "性行為実習っ! 3.cbz",
            ]
        );

        let mut bracketed = vec!["Work 2.8 [汉化].zip", "Work 2 [汉化].zip", "Work 3 [汉化].zip"];
        bracketed.sort_by(|a, b| nat_cmp(a, b));
        assert_eq!(
            bracketed,
            vec!["Work 2 [汉化].zip", "Work 2.8 [汉化].zip", "Work 3 [汉化].zip"]
        );
    }

    #[test]
    fn test_scan_and_recover_after_rename() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = db::open_db(&paths.db_path).unwrap();

        let comics_dir = tmp.path().join("Comics");
        let book_dir = comics_dir.join("BookA [RJ123456]");
        fs::create_dir_all(&book_dir).unwrap();
        fs::write(book_dir.join("01.jpg"), b"fake").unwrap();

        let rel_root = paths.to_drive_rel(&comics_dir).unwrap();
        let lib = db::add_library(&conn, "Comics", "comic", None, None, &rel_root, "auto").unwrap();

        let r1 = scan_library(&conn, &paths, &lib, true, None).unwrap();
        assert_eq!(r1.added, 1);

        let items = db::query_items(&conn, &paths, &Default::default()).unwrap();
        let original_id = items[0].id.clone();

        // 给条目打标签并模拟用户手动改名文件夹
        db::set_item_tags(&conn, &original_id, &["artist:Alice".into()]).unwrap();
        let renamed_dir = comics_dir.join("BookA_Renamed");
        fs::rename(&book_dir, &renamed_dir).unwrap();

        let r2 = scan_library(&conn, &paths, &lib, true, None).unwrap();
        assert_eq!(r2.recovered, 1);
        assert_eq!(r2.added, 0);
        let items2 = db::query_items(&conn, &paths, &Default::default()).unwrap();
        assert_eq!(items2[0].id, original_id);
        assert_eq!(items2[0].rel_path, "BookA_Renamed");
        assert_eq!(items2[0].tags.len(), 1);
    }

    #[test]
    fn test_rescan_preserves_updated_at_and_ignores_sidecar_mtime() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = db::open_db(&paths.db_path).unwrap();

        let games_dir = tmp.path().join("Games");
        let g1_dir = games_dir.join("GameA");
        fs::create_dir_all(&g1_dir).unwrap();
        fs::write(g1_dir.join("Game.exe"), b"binary").unwrap();

        let rel_root = paths.to_drive_rel(&games_dir).unwrap();
        let lib = db::add_library(&conn, "Games", "game", None, None, &rel_root, "auto").unwrap();
        let r1 = scan_library(&conn, &paths, &lib, true, None).unwrap();
        assert_eq!(r1.added, 1);

        let items = db::query_items(&conn, &paths, &Default::default()).unwrap();
        let id = items[0].id.clone();

        // 人为将 updated_at 设为较早时间，并修改 .driveshelf.json 触发目录时间戳变化
        conn.execute("UPDATE items SET updated_at = 1000 WHERE id = ?1", params![id])
            .unwrap();
        let sidecar_path = g1_dir.join(SIDECAR_FILENAME);
        let mut content = fs::read_to_string(&sidecar_path).unwrap();
        content.push(' ');
        fs::write(&sidecar_path, content).unwrap();

        let r2 = scan_library(&conn, &paths, &lib, true, None).unwrap();
        assert_eq!(r2.unchanged, 1);
        assert_eq!(r2.recovered, 0);
        assert_eq!(r2.updated, 0);

        let items2 = db::query_items(&conn, &paths, &Default::default()).unwrap();
        assert_eq!(items2[0].updated_at, 1000);
    }

    fn dummy_game_item(title: &str, rel_path: &str, circle_tag: Option<&str>) -> Item {
        Item {
            id: "test-id".into(),
            library_id: 1,
            library_drive_letter: Some("F".into()),
            library_volume_serial: None,
            library_rel_root: "黄油".into(),
            media_type: "game".into(),
            category: None,
            title: title.into(),
            sort_title: None,
            rel_path: rel_path.into(),
            is_archive: false,
            archive_group: None,
            external_code: None,
            file_size: 0,
            file_count: 1,
            mtime: 0,
            cover_rel: None,
            cover_abs: None,
            cover_crop_json: None,
            launch_target: None,
            launch_args: None,
            release_date: None,
            rating: None,
            summary: None,
            meta_source: None,
            meta_source_id: None,
            play_count: 0,
            play_time_sec: 0,
            last_opened_at: None,
            progress_json: None,
            created_at: 0,
            updated_at: 0,
            missing: false,
            is_collection: false,
            parent_id: None,
            volume_count: 0,
            tags: circle_tag
                .map(|c| {
                    vec![crate::models::Tag {
                        id: 1,
                        namespace: "circle".into(),
                        name: c.into(),
                        count: 1,
                        sort_order: 1,
                    }]
                })
                .unwrap_or_default(),
        }
    }

    #[test]
    fn test_analyze_title_cleanup_splits_reviews_and_recovers_circles() {
        // 含 #社团 + 评语 + 缺社团 Tag
        let item1 = dummy_game_item(
            "#DSgame 月之镜 校园恐怖解密 神奇组织",
            "#DSgame 月之镜 校园恐怖解密 神奇组织",
            None,
        );
        let p1 = analyze_title_cleanup(&item1).unwrap();
        assert_eq!(p1.proposed_title, "月之镜");
        assert_eq!(p1.proposed_review.as_deref(), Some("校园恐怖解密 神奇组织"));
        assert_eq!(p1.proposed_circle_tag.as_deref(), Some("DSgame"));

        // 已有社团 Tag + 多词英文社团 + 评语
        let item2 = dummy_game_item(
            "#Hangover Cat 一诺千劫 令人不适的牛头人作品，过于详细刻画苦主视角",
            "#Hangover Cat 一诺千劫 令人不适的牛头人作品，过于详细刻画苦主视角",
            Some("Hangover Cat"),
        );
        let p2 = analyze_title_cleanup(&item2).unwrap();
        assert_eq!(p2.proposed_title, "一诺千劫");
        assert_eq!(
            p2.proposed_review.as_deref(),
            Some("令人不适的牛头人作品，过于详细刻画苦主视角")
        );
        assert_eq!(p2.proposed_circle_tag, None);

        // 无 #前缀但标题带评语
        let item3 = dummy_game_item("NTR传说 老祖级别，制作简单", "NTR传说 老祖级别，制作简单", None);
        let p3 = analyze_title_cleanup(&item3).unwrap();
        assert_eq!(p3.proposed_title, "NTR传说");
        assert_eq!(p3.proposed_review.as_deref(), Some("老祖级别，制作简单"));

        // 标题已手动去前缀，但 rel_path 仍有 #DSgame 且缺少社团 Tag
        let item4 = dummy_game_item("不双修就去世", "#DSgame 不双修就去世", None);
        let p4 = analyze_title_cleanup(&item4).unwrap();
        assert_eq!(p4.proposed_title, "不双修就去世");
        assert_eq!(p4.proposed_review, None);
        assert_eq!(p4.proposed_circle_tag.as_deref(), Some("DSgame"));

        // 防误拆：含 & 的作品名、日文波浪副标题、纯英文名、角色感叹名
        let item_amp = dummy_game_item(
            "#NTRMAN 克莉斯塔 & 托尼奥",
            "#NTRMAN 克莉斯塔 & 托尼奥",
            Some("NTRMAN"),
        );
        let p_amp = analyze_title_cleanup(&item_amp).unwrap();
        assert_eq!(p_amp.proposed_title, "克莉斯塔 & 托尼奥");
        assert_eq!(p_amp.proposed_review, None);

        let item_sub = dummy_game_item(
            "兽耳☆训练 ～狂暴兽耳大小姐的养成～",
            "兽耳☆训练 ～狂暴兽耳大小姐的养成～",
            None,
        );
        assert!(analyze_title_cleanup(&item_sub).is_none());

        let item_en = dummy_game_item("NTR office", "NTR office", None);
        assert!(analyze_title_cleanup(&item_en).is_none());

        let item_char = dummy_game_item(
            "#くじらぼ 最强☆天使 沙利叶！",
            "#くじらぼ 最强☆天使 沙利叶！",
            Some("くじらぼ"),
        );
        let p_char = analyze_title_cleanup(&item_char).unwrap();
        assert_eq!(p_char.proposed_title, "最强☆天使 沙利叶！");
        assert_eq!(p_char.proposed_review, None);
    }

    #[test]
    fn test_scan_backfills_missing_cover_and_skips_existing_cover() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = db::open_db(&paths.db_path).unwrap();

        let games_dir = tmp.path().join("Games");
        let game_dir = games_dir.join("SampleGame");
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(game_dir.join("game.exe"), b"exe").unwrap();

        let rel_root = paths.to_drive_rel(&games_dir).unwrap();
        let lib = db::add_library(&conn, "Games", "game", None, None, &rel_root, "auto").unwrap();

        // 1. 首次扫描：目录内无封面图
        let r1 = scan_library(&conn, &paths, &lib, true, None).unwrap();
        assert_eq!(r1.added, 1);
        let items1 = db::query_items(&conn, &paths, &Default::default()).unwrap();
        assert!(items1[0].cover_rel.is_none());

        // 2. 用户往目录里放入新封面 cover.png -> 重新扫描应自动补提封面
        let img = image::RgbImage::from_pixel(160, 120, image::Rgb([30, 120, 210]));
        img.save_with_format(game_dir.join("cover.png"), image::ImageFormat::Png)
            .unwrap();
        let r2 = scan_library(&conn, &paths, &lib, true, None).unwrap();
        assert_eq!(r2.updated, 1);
        let items2 = db::query_items(&conn, &paths, &Default::default()).unwrap();
        let cover_rel = items2[0].cover_rel.clone().expect("cover should be backfilled");
        let cover_file = paths.covers_dir.join(&cover_rel);
        assert!(cover_file.is_file());

        // 3. 修改缓存封面字节为自定义哨兵，模拟已有自定义封面 -> 再次扫描必须严格跳过不覆盖
        let sentinel = b"CUSTOM_COVER_SENTINEL";
        fs::write(&cover_file, sentinel).unwrap();
        let r3 = scan_library(&conn, &paths, &lib, true, None).unwrap();
        assert_eq!(r3.updated, 0);
        assert_eq!(fs::read(&cover_file).unwrap(), sentinel);
    }
}
