use crate::cover_crop;
use crate::db::{self, now_unix};
use crate::media;
use crate::models::{
    CleanupProposal, ComicVolumeGroupMember, ComicVolumeGroupProposal, Item, Library, ScanResult,
    SidecarMeta,
};
use crate::portable::{normalize_rel_path, AppPaths};
use image::imageops::FilterType;
use once_cell::sync::Lazy;
use regex::Regex;
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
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

static HASH_CIRCLE_ASCII_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^#([A-Za-z0-9'&._-]+(?: [A-Za-z0-9'&._-]+)*)(?:\s+\S*[^\x00-\x7F])").unwrap()
});
static HASH_CIRCLE_SIMPLE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^#([^\s]+)\s+").unwrap());
static COMIC_LEADING_PAREN_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[\(（]([^()（）]{1,60})[\)）]\s*").unwrap());
static COMIC_LEADING_BRACKET_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[\[［【]([^\[\]［］【】]{1,80})[\]］】]\s*").unwrap());
static COMIC_CONVENTION_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:c\d{2,3}|ff\d{1,3}|pf\d{1,3}|sc\d{1,3}|cwt\d{1,3}|comitia\s*\d*|コミティア\s*\d*|comic1.*|comic\s*city.*|comiket\s*\d*|air\s*comiket.*|例大祭\s*\d*|サンクリ.*|砲雷撃戦.*)$")
        .unwrap()
});
static COMIC_TRAILING_DUP_PAREN_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\s*\(\d{1,2}\)\s*$").unwrap());
static COMIC_TRAILING_BRACKET_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\s*[\[［【]([^\[\]［］【】]{1,80})[\]］】]\s*$").unwrap());
static COMIC_TRAILING_PAREN_TAG_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\s*[\(（]([^()（）]{1,40})[\)）]\s*$").unwrap());
static COMIC_TRAILING_RANGE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^\s*(\d+(?:\.\d+)?)\s*[-~～–—\+＋]\s*(\d+(?:\.\d+)?)\s*$").unwrap());
static COMIC_GAIDEN_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(.{2,}?)\s*(外伝|外传|番外編|番外篇|番外|スピンオフ|side\s*story)(.*)$").unwrap()
});
static COMIC_EXPLICIT_VOL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(
        r"(?i)^(.{2,}?)\s*",
        r"(?:vol(?:ume)?\.?\s*|ch(?:apter)?\.?\s*|ep(?:isode)?\.?\s*|第\s*)",
        r"(\d+(?:\.\d+)?)",
        r"(?:\s*([-~～–—\+＋])\s*(\d+(?:\.\d+)?))?",
        r"(?:\s*[卷话話册期部篇編])?",
        r"(?:\s|$|[~～].*)"
    ))
    .unwrap()
});
static COMIC_SPACED_NUM_RANGE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(.{2,}?)\s+(\d+(?:\.\d+)?)(?:\s*([-~～–—\+＋])\s*(\d+(?:\.\d+)?))?(?:\s*[~～].*|\s+.*|$)")
        .unwrap()
});
static COMIC_ATTACHED_NUM_RANGE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(.{2,}?[^\x00-\x7F\d.\s])(\d+(?:\.\d+)?)(?:\s*([-~～–—\+＋])\s*(\d+(?:\.\d+)?))?(?:\s*[~～].*|\s+.*|$)")
        .unwrap()
});
static COMIC_TRAILING_VOL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(
        r"(?i)(?:",
        r"\s+第\s*\d+(?:\.\d+)?(?:\s*[-~～–—\+＋]\s*\d+(?:\.\d+)?)?\s*[卷话話册期部篇編]",
        r"|第\s*\d+(?:\.\d+)?(?:\s*[-~～–—\+＋]\s*\d+(?:\.\d+)?)?\s*[卷话話册期部篇編]",
        r"|\s+(?:vol(?:ume)?|ch(?:apter)?|ep(?:isode)?)\.?\s*\d+(?:\.\d+)?(?:\s*[-~～–—\+＋]\s*\d+(?:\.\d+)?)?",
        r"|\s+(?:合集|全集|全彩|完结|完結|短篇|前編|後編|前编|后编|上巻|中巻|下巻|上卷|中卷|下卷|上|中|下)",
        r"|\s+\d+(?:\.\d+)?(?:\s*[-~～–—\+＋]\s*\d+(?:\.\d+)?)?",
        r"|\s+v\d+(?:\.\d+)?",
        r")\s*$"
    ))
    .unwrap()
});
static COMIC_LEADING_NUM_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(\d+(?:\.\d+)?)").unwrap());

#[derive(Debug, Clone)]
pub struct ParsedComicVolume {
    pub series_core: String,
    pub norm_key: String,
    pub author: Option<String>,
    pub is_gaiden: bool,
    pub primary_num: Option<f64>,
    pub secondary_num: Option<f64>,
    pub vol_label: Option<String>,
    pub subtitle: Option<String>,
}

fn is_comic_trailing_tag_paren(content: &str) -> bool {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return true;
    }
    if COMIC_TRAILING_RANGE_RE.is_match(trimmed) {
        return true;
    }
    if trimmed.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return true;
    }
    let lower = trimmed.to_lowercase();
    if lower.starts_with("vol") || lower.starts_with("ch") || lower.starts_with("ep") {
        return true;
    }
    is_non_author_bracket_tag(trimmed)
}

fn normalize_range_sep(sep: &str) -> &'static str {
    match sep {
        "+" | "＋" => "+",
        _ => "-",
    }
}

fn format_num_compact(raw: &str) -> String {
    raw.trim().to_string()
}

fn norm_key_of(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !matches!(
                c,
                '!' | '！' | '?' | '？' | ' ' | '　' | '\t' | '-' | '—' | '–' | '~' | '～' | '_' | '·' | '.' | ':' | '：' | '+' | '＋'
            )
        })
        .flat_map(|c| c.to_lowercase())
        .collect::<String>()
}

fn strip_bundle_and_trailing_tags(raw: &str) -> (String, Option<(f64, f64, String)>) {
    let mut working = raw.trim().to_string();
    // 截断合本拼接后缀（如 " + (コミティア123) [しまぱん (立花オミナ)] ..."）
    if let Some(pos) = working.find(" + ") {
        let head = working[..pos].trim();
        if head.chars().count() >= 2 {
            working = head.to_string();
        }
    }

    let mut paren_range: Option<(f64, f64, String)> = None;
    loop {
        let before = working.clone();
        if let Some(m) = COMIC_TRAILING_BRACKET_RE.find(&working) {
            working = working[..m.start()].trim_end().to_string();
            continue;
        }
        if let Some(cap) = COMIC_TRAILING_PAREN_TAG_RE.captures(&working) {
            let inner = cap[1].trim();
            if is_comic_trailing_tag_paren(inner) {
                if paren_range.is_none() {
                    if let Some(rc) = COMIC_TRAILING_RANGE_RE.captures(inner) {
                        if let (Ok(n1), Ok(n2)) = (rc[1].parse::<f64>(), rc[2].parse::<f64>()) {
                            let sep = if inner.contains('+') || inner.contains('＋') {
                                "+"
                            } else {
                                "-"
                            };
                            paren_range = Some((
                                n1,
                                n2,
                                format!("{}{sep}{}", format_num_compact(&rc[1]), format_num_compact(&rc[2])),
                            ));
                        }
                    }
                }
                let m = cap.get(0).unwrap();
                working = working[..m.start()].trim_end().to_string();
                continue;
            }
        }
        // 剥离末尾 "合集" / "全集" / "全彩"
        for word in ["合集", "全集", "全彩", "完结", "完結"] {
            if let Some(stripped) = working.strip_suffix(word) {
                let trimmed = stripped.trim_end();
                if trimmed.chars().count() >= 2 {
                    working = trimmed.to_string();
                }
            }
        }
        if working == before {
            break;
        }
    }
    (working, paren_range)
}

/// 结构化解析漫画标题/文件名：提取核心系列名、作者、是否外传、数字卷号区间与简短副标题。
pub fn parse_comic_volume_info(raw: &str) -> ParsedComicVolume {
    let (after_author, author) = parse_comic_title_and_author(strip_archive_ext(raw.trim()));
    let (working, paren_range) = strip_bundle_and_trailing_tags(&after_author);

    // 1. 优先识别外传 / 番外（排在正篇数字卷之后）
    if let Some(cap) = COMIC_GAIDEN_RE.captures(&working) {
        let core = cap[1]
            .trim_end_matches(|c: char| matches!(c, ' ' | '　' | '-' | '—' | '–' | '~' | '～' | ':' | '：'))
            .trim()
            .to_string();
        let tail = cap[3].trim().to_string();
        let num = COMIC_LEADING_NUM_RE
            .captures(&tail)
            .and_then(|c| c[1].parse::<f64>().ok());
        let subtitle = if tail.is_empty() { None } else { Some(tail) };
        let norm_key = norm_key_of(&core);
        return ParsedComicVolume {
            series_core: core,
            norm_key,
            author,
            is_gaiden: true,
            primary_num: num,
            secondary_num: num,
            vol_label: None,
            subtitle,
        };
    }

    // 2. 显式 vol./ch./ep./第X巻
    if let Some(cap) = COMIC_EXPLICIT_VOL_RE.captures(&working) {
        let core = cap[1]
            .trim_end_matches(|c: char| matches!(c, ' ' | '　' | '-' | '—' | '–' | ':' | '：'))
            .trim()
            .to_string();
        if let Ok(n1) = cap[2].parse::<f64>() {
            let (n2, label) = if let (Some(sep_m), Some(n2_m)) = (cap.get(3), cap.get(4)) {
                let n2 = n2_m.as_str().parse::<f64>().unwrap_or(n1);
                let sep = normalize_range_sep(sep_m.as_str());
                (
                    n2,
                    format!("{}{sep}{}", format_num_compact(&cap[2]), format_num_compact(n2_m.as_str())),
                )
            } else {
                (n1, format_num_compact(&cap[2]))
            };
            let norm_key = norm_key_of(&core);
            return ParsedComicVolume {
                series_core: core,
                norm_key,
                author,
                is_gaiden: false,
                primary_num: Some(n1),
                secondary_num: Some(n2),
                vol_label: Some(label),
                subtitle: None,
            };
        }
    }

    // 3. 紧跟在日/中文字符后的数字或区间（如 "異世界ハーレム物語6 ~ 6.5 ~ ..."、"性行為実習っ3"）
    //    需放在空格数字匹配之前，避免 "物語6 ~ 6.5" 被误切成 core="物語6 ~", num=6.5
    if let Some(cap) = COMIC_ATTACHED_NUM_RANGE_RE.captures(&working) {
        let core = cap[1].trim().to_string();
        if let Ok(n1) = cap[2].parse::<f64>() {
            if n1 <= 500.0 && core.chars().count() >= 2 {
                let (n2, label) = if let (Some(sep_m), Some(n2_m)) = (cap.get(3), cap.get(4)) {
                    let n2 = n2_m.as_str().parse::<f64>().unwrap_or(n1);
                    let sep = normalize_range_sep(sep_m.as_str());
                    (
                        n2,
                        format!("{}{sep}{}", format_num_compact(&cap[2]), format_num_compact(n2_m.as_str())),
                    )
                } else {
                    (n1, format_num_compact(&cap[2]))
                };
                let norm_key = norm_key_of(&core);
                return ParsedComicVolume {
                    series_core: core,
                    norm_key,
                    author,
                    is_gaiden: false,
                    primary_num: Some(n1),
                    secondary_num: Some(n2),
                    vol_label: Some(label),
                    subtitle: None,
                };
            }
        }
    }

    // 4. 空格分隔的数字或数字区间（如 "異世界ハーレム物語 8+8.5", "異世界ハーレム物語 10"）
    if let Some(cap) = COMIC_SPACED_NUM_RANGE_RE.captures(&working) {
        let core = cap[1]
            .trim_end_matches(|c: char| matches!(c, ' ' | '　' | '-' | '—' | '–' | ':' | '：'))
            .trim()
            .to_string();
        if let Ok(n1) = cap[2].parse::<f64>() {
            // 避免把类似 "2024" 年份误判为超大卷号
            if n1 <= 500.0 && core.chars().count() >= 2 {
                let (n2, label) = if let (Some(sep_m), Some(n2_m)) = (cap.get(3), cap.get(4)) {
                    let n2 = n2_m.as_str().parse::<f64>().unwrap_or(n1);
                    let sep = normalize_range_sep(sep_m.as_str());
                    (
                        n2,
                        format!("{}{sep}{}", format_num_compact(&cap[2]), format_num_compact(n2_m.as_str())),
                    )
                } else {
                    (n1, format_num_compact(&cap[2]))
                };
                let norm_key = norm_key_of(&core);
                return ParsedComicVolume {
                    series_core: core,
                    norm_key,
                    author,
                    is_gaiden: false,
                    primary_num: Some(n1),
                    secondary_num: Some(n2),
                    vol_label: Some(label),
                    subtitle: None,
                };
            }
        }
    }

    // 5. 若尾部括号里有区间（如 "(1 - 2.8)"）
    let cleaned = working
        .trim_end_matches(|c: char| matches!(c, '-' | '—' | '–' | '~' | '～' | '_' | ':' | '：' | ' ' | '　'))
        .trim()
        .to_string();
    let series_core = if cleaned.is_empty() {
        raw.trim().to_string()
    } else {
        cleaned
    };
    let norm_key = norm_key_of(&series_core);
    let (primary_num, secondary_num, vol_label) = match paren_range {
        Some((n1, n2, label)) => (Some(n1), Some(n2), Some(label)),
        None => (None, None, None),
    };
    ParsedComicVolume {
        series_core,
        norm_key,
        author,
        is_gaiden: false,
        primary_num,
        secondary_num,
        vol_label,
        subtitle: None,
    }
}

/// 智能比较两卷漫画的阅读顺序：正篇数字卷从小到大（1 < 2-2.5 < 6-6.5 < 8+8.5 < 10），外伝/番外排在正篇后。
pub fn comic_volume_sort_cmp(
    title_a: &str,
    rel_a: &str,
    title_b: &str,
    rel_b: &str,
) -> std::cmp::Ordering {
    let parse_best = |title: &str, rel: &str| {
        let p_rel = parse_comic_volume_info(rel);
        if p_rel.primary_num.is_some() || p_rel.is_gaiden {
            return p_rel;
        }
        parse_comic_volume_info(title)
    };
    let a = parse_best(title_a, rel_a);
    let b = parse_best(title_b, rel_b);

    match a.is_gaiden.cmp(&b.is_gaiden) {
        std::cmp::Ordering::Equal => {}
        ord => return ord,
    }
    let pa = a.primary_num.unwrap_or(f64::INFINITY);
    let pb = b.primary_num.unwrap_or(f64::INFINITY);
    if (pa - pb).abs() > 1e-9 {
        return pa.partial_cmp(&pb).unwrap_or(std::cmp::Ordering::Equal);
    }
    let sa = a.secondary_num.unwrap_or(pa);
    let sb = b.secondary_num.unwrap_or(pb);
    if (sa - sb).abs() > 1e-9 {
        return sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal);
    }
    nat_cmp(rel_a, rel_b)
}

/// 统一规范分卷显示名称（仅用于数据库显示名，绝不改硬盘原文件名）。
pub fn format_unified_comic_volume_title(
    series_title: &str,
    current_title: &str,
    rel_path: &str,
) -> String {
    let p_rel = parse_comic_volume_info(rel_path);
    let p_cur = parse_comic_volume_info(current_title);
    let p = if p_rel.primary_num.is_some() || p_rel.is_gaiden {
        p_rel
    } else {
        p_cur
    };

    let base = {
        let trimmed = series_title.trim();
        if trimmed.chars().count() >= 2 {
            trimmed.to_string()
        } else {
            p.series_core.clone()
        }
    };

    if p.is_gaiden {
        return match p.subtitle.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(sub) => format!("{base} 外伝 {sub}"),
            None => format!("{base} 外伝"),
        };
    }
    if let Some(vl) = p.vol_label.as_deref().filter(|s| !s.is_empty()) {
        return format!("{base} {vl}");
    }
    let (cleaned, _) = parse_comic_title_and_author(current_title.trim());
    let (stripped, _) = strip_bundle_and_trailing_tags(&cleaned);
    if !stripped.trim().is_empty() {
        stripped.trim().to_string()
    } else {
        current_title.trim().to_string()
    }
}

/// 归一化漫画系列名，提取 `(norm_key, suggested_title, author)` 用于自动分卷归组。
pub fn normalize_comic_series_key(raw: &str) -> (String, String, Option<String>) {
    let p = parse_comic_volume_info(raw);
    // 兼容末尾残留普通词的情况
    let mut suggested = p.series_core.clone();
    if let Some(m) = COMIC_TRAILING_VOL_RE.find(&suggested) {
        let head = suggested[..m.start()].trim_end();
        if head.chars().count() >= 2 {
            suggested = head.to_string();
        }
    }
    let key = norm_key_of(&suggested);
    let fallback_title = if suggested.is_empty() {
        raw.trim().to_string()
    } else {
        suggested
    };
    (key, fallback_title, p.author)
}

fn item_author_hint(item: &Item) -> Option<String> {
    item.tags
        .iter()
        .find(|t| t.namespace == "circle")
        .map(|t| t.name.clone())
        .or_else(|| parse_comic_title_and_author(&item.title).1)
        .or_else(|| {
            if item.rel_path.starts_with("__collection__/") {
                None
            } else {
                parse_comic_title_and_author(strip_archive_ext(&item.rel_path)).1
            }
        })
}

fn authors_compatible(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => x.eq_ignore_ascii_case(y),
        _ => true,
    }
}

/// 基于系列名归一化智能识别可合并的漫画分卷分组（支持新建合集与追加到已有合集）。
pub fn suggest_comic_volume_groups(
    items: &[Item],
    collection_children: &HashMap<String, Vec<Item>>,
) -> Vec<ComicVolumeGroupProposal> {
    let mut existing_cols: Vec<(&Item, String, Option<String>)> = Vec::new();
    let mut singles: Vec<(&Item, String, String, Option<String>)> = Vec::new();

    for it in items {
        if it.media_type != "comic" || it.missing || it.parent_id.is_some() {
            continue;
        }
        if it.is_collection {
            let (mut key, _, mut author) = normalize_comic_series_key(&it.title);
            if author.is_none() {
                author = item_author_hint(it);
            }
            if let Some(children) = collection_children.get(&it.id) {
                if author.is_none() {
                    author = children.iter().find_map(item_author_hint);
                }
                if key.chars().count() < 2 {
                    if let Some(first) = children.first() {
                        key = normalize_comic_series_key(&first.title).0;
                    }
                }
            }
            if key.chars().count() >= 2 {
                existing_cols.push((it, key, author));
            }
        } else {
            // 对已经是文件夹式多卷漫画的条目，不参与合并到虚拟合集
            if !it.is_archive && it.volume_count >= 2 {
                continue;
            }
            let (key_t, suggested_t, author_t) = normalize_comic_series_key(&it.title);
            let (key_p, suggested_p, author_p) =
                normalize_comic_series_key(strip_archive_ext(&it.rel_path));
            let key = if key_t.chars().count() >= 2 {
                key_t
            } else {
                key_p
            };
            if key.chars().count() < 2 {
                continue;
            }
            let suggested = if !suggested_t.is_empty() && suggested_t.chars().count() >= 2 {
                suggested_t
            } else {
                suggested_p
            };
            let author = item_author_hint(it).or(author_t).or(author_p);
            singles.push((it, key, suggested, author));
        }
    }

    let mut proposals: Vec<ComicVolumeGroupProposal> = Vec::new();
    let mut consumed_single_ids: HashSet<String> = HashSet::new();

    // 1. 优先匹配可追加到已有合集的新单卷
    for (col, col_key, col_author) in &existing_cols {
        let mut matched: Vec<&(&Item, String, String, Option<String>)> = singles
            .iter()
            .filter(|(it, skey, _, sauthor)| {
                !consumed_single_ids.contains(&it.id)
                    && skey == col_key
                    && authors_compatible(col_author.as_deref(), sauthor.as_deref())
            })
            .collect();
        if matched.is_empty() {
            continue;
        }
        matched.sort_by(|a, b| nat_cmp(&a.0.rel_path, &b.0.rel_path));

        let mut members: Vec<ComicVolumeGroupMember> = Vec::new();
        if let Some(children) = collection_children.get(&col.id) {
            for ch in children {
                members.push(ComicVolumeGroupMember {
                    item_id: ch.id.clone(),
                    title: ch.title.clone(),
                    rel_path: ch.rel_path.clone(),
                    already_in_collection: true,
                });
            }
        }
        let mut resolved_author = col_author.clone();
        for (it, _, _, sauthor) in matched {
            consumed_single_ids.insert(it.id.clone());
            if resolved_author.is_none() {
                resolved_author = sauthor.clone();
            }
            members.push(ComicVolumeGroupMember {
                item_id: it.id.clone(),
                title: it.title.clone(),
                rel_path: it.rel_path.clone(),
                already_in_collection: false,
            });
        }
        proposals.push(ComicVolumeGroupProposal {
            group_key: col_key.clone(),
            existing_collection_id: Some(col.id.clone()),
            existing_collection_title: Some(col.title.clone()),
            suggested_title: col.title.clone(),
            author_tag: resolved_author,
            members,
        });
    }

    // 2. 剩余单卷按 (key, author兼容) 聚合成新合集候选
    let mut clusters: Vec<(String, String, Option<String>, Vec<&Item>)> = Vec::new();
    for (it, key, suggested, author) in &singles {
        if consumed_single_ids.contains(&it.id) {
            continue;
        }
        if let Some(cl) = clusters.iter_mut().find(|(ckey, _, cauthor, _)| {
            ckey == key && authors_compatible(cauthor.as_deref(), author.as_deref())
        }) {
            if cl.2.is_none() && author.is_some() {
                cl.2 = author.clone();
            }
            // 优先保留带标点或更完整但简洁的系列标题（例如 "性行為実習っ!" 优于 "性行為実習っ"）
            if suggested.chars().count() > cl.1.chars().count()
                && suggested.chars().count() <= cl.1.chars().count() + 4
            {
                cl.1 = suggested.clone();
            }
            cl.3.push(*it);
        } else {
            clusters.push((key.clone(), suggested.clone(), author.clone(), vec![*it]));
        }
    }

    for (key, suggested, author, mut members_items) in clusters {
        if members_items.len() < 2 {
            continue;
        }
        members_items.sort_by(|a, b| {
            comic_volume_sort_cmp(&a.title, &a.rel_path, &b.title, &b.rel_path)
        });
        let members = members_items
            .into_iter()
            .map(|it| ComicVolumeGroupMember {
                item_id: it.id.clone(),
                title: it.title.clone(),
                rel_path: it.rel_path.clone(),
                already_in_collection: false,
            })
            .collect();
        proposals.push(ComicVolumeGroupProposal {
            group_key: key,
            existing_collection_id: None,
            existing_collection_title: None,
            suggested_title: suggested,
            author_tag: author,
            members,
        });
    }

    proposals.sort_by(|a, b| {
        b.existing_collection_id
            .is_some()
            .cmp(&a.existing_collection_id.is_some())
            .then_with(|| nat_cmp(&a.suggested_title, &b.suggested_title))
    });
    proposals
}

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
    if COMIC_CONVENTION_RE.is_match(trimmed) {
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
        "个人汉化",
        "個人漢化",
        "dl版",
    ];
    CONTAINS_BLACKLIST.iter().any(|b| lower.contains(b))
}

/// 去掉漫画显示标题末尾的版本/翻译/汉化组/重复下载后缀 `[中国翻訳] [DL版] [XX汉化组] (1)`，
/// 仅影响卡片显示名，绝不改动硬盘上的压缩包文件名。
pub fn strip_trailing_comic_brackets(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    loop {
        if let Some(m) = COMIC_TRAILING_DUP_PAREN_RE.find(&s) {
            let trimmed = s[..m.start()].trim_end();
            if !trimmed.is_empty() {
                s = trimmed.to_string();
                continue;
            }
        }
        if let Some(m) = COMIC_TRAILING_BRACKET_RE.find(&s) {
            let trimmed = s[..m.start()].trim_end();
            if !trimmed.is_empty() {
                s = trimmed.to_string();
                continue;
            }
        }
        break;
    }
    s.trim().to_string()
}

fn normalize_author_name(raw: &str) -> String {
    let cleaned = raw
        .trim()
        .replace("_(", " (")
        .replace(")_", ") ")
        .replace("_（", " (")
        .replace("）_", ") ");
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 从漫画文件名/标题跳过开头**所有**非作者前缀（如 `(C103)`、`(FF47)`、`[OMO&鬼畜王汉化組]`、`[Digital]`），
/// 提取唯一的作者/社团标签（智能合并 `[作者][社团]` 双括号并规整 `COMEX_(珍緑)` 等下划线），
/// 并剥离末尾 `[中国翻訳]`/`[DL版]`/`[汉化组]` 等标签得到干净显示标题。
pub fn parse_comic_title_and_author(raw: &str) -> (String, Option<String>) {
    let mut rest = raw.trim();
    let mut author: Option<String> = None;

    loop {
        if let Some(cap) = COMIC_LEADING_PAREN_RE.captures(rest) {
            let inner = cap[1].trim();
            if COMIC_CONVENTION_RE.is_match(inner) || is_non_author_bracket_tag(inner) {
                let after = rest[cap.get(0).unwrap().end()..].trim_start();
                if !after.is_empty() {
                    rest = after;
                    continue;
                }
            }
            break;
        }
        if let Some(cap) = COMIC_LEADING_BRACKET_RE.captures(rest) {
            let inner = normalize_author_name(&cap[1]);
            let after = rest[cap.get(0).unwrap().end()..].trim_start();
            if after.is_empty() {
                break;
            }
            if is_non_author_bracket_tag(&inner) {
                rest = after;
                continue;
            }
            match author {
                None => {
                    author = Some(inner);
                    rest = after;
                    continue;
                }
                Some(ref prev) => {
                    // 连续两个非汉化组方括号（如 `[立花オミナ][しまぱん]`）合并为唯一作者标签 `しまぱん (立花オミナ)`
                    if !prev.contains('(') && !prev.contains('（') && !inner.is_empty() {
                        author = Some(format!("{inner} ({prev})"));
                        rest = after;
                        continue;
                    }
                    break;
                }
            }
        }
        break;
    }

    let cleaned = if author.is_none() && rest == raw.trim() && COMIC_TRAILING_BRACKET_RE.find(rest).is_some_and(|m| rest[..m.start()].trim().is_empty()) {
        rest.to_string()
    } else {
        strip_trailing_comic_brackets(rest)
    };
    (cleaned, author)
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

    let has_circle_tag = item.tags.iter().any(|t| t.namespace == "circle");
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
        comic_volume_sort_cmp(&ra, &ra, &rb, &rb)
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

    let has_circle_tag = item.tags.iter().any(|t| t.namespace == "circle");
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
    extract_cover_for_item_with_order(abs_path, media_type, is_file, item_id, paths, ffmpeg_path, &[])
}

/// 同 `extract_cover_for_item`，并对多卷漫画文件夹严格按 `custom_order` 的第 1 卷提取首图。
pub fn extract_cover_for_item_with_order(
    abs_path: &Path,
    media_type: &str,
    is_file: bool,
    item_id: &str,
    paths: &AppPaths,
    ffmpeg_path: Option<&Path>,
    custom_order: &[String],
) -> Option<(String, Option<String>)> {
    let rel = format!("{item_id}.webp");
    let out = paths.covers_dir.join(&rel);

    // 1. 先尝试直接取图片封面（多卷漫画优先第 1 卷压缩包首图 / 文件夹封面图 / zip 首图 / EPUB 内嵌封面）
    let img_bytes = if is_file {
        if ext_in(abs_path, &["zip", "cbz"]) {
            extract_zip_first_image(abs_path)
        } else if ext_in(abs_path, &["epub"]) {
            crate::novel::extract_epub_cover(abs_path)
        } else {
            None
        }
    } else if media_type == "comic" {
        let mut archives = find_folder_comic_archives(abs_path);
        if archives.len() >= 2 {
            media::apply_custom_volume_order(&mut archives, custom_order, |p| {
                p.file_stem().and_then(|s| s.to_str()).unwrap_or("")
            });
            archives
                .first()
                .and_then(|p| extract_zip_first_image(p))
                .or_else(|| find_folder_cover(abs_path).and_then(|p| fs::read(p).ok()))
        } else {
            find_folder_cover(abs_path)
                .and_then(|p| fs::read(p).ok())
                .or_else(|| archives.first().and_then(|p| extract_zip_first_image(p)))
        }
    } else {
        find_folder_cover(abs_path).and_then(|p| fs::read(p).ok())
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
    let custom_order = if media_type == "comic" && !is_file {
        db::get_item_volume_order(conn, item_id).unwrap_or_default()
    } else {
        Vec::new()
    };
    if let Some((rel, crop_json)) = extract_cover_for_item_with_order(
        abs,
        media_type,
        is_file,
        item_id,
        paths,
        ffmpeg_path,
        &custom_order,
    ) {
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
    let mut noop = |_cur: usize, _total: usize, _label: &str| {};
    let (res, _reordered) =
        scan_library_with_progress(conn, paths, lib, write_sidecar_enabled, ffmpeg_path, &mut noop)?;
    Ok(res)
}

pub fn scan_library_with_progress(
    conn: &Connection,
    paths: &AppPaths,
    lib: &Library,
    write_sidecar_enabled: bool,
    ffmpeg_path: Option<&Path>,
    on_progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<(ScanResult, Vec<String>), String> {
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
        cleaned_titles: 0,
        added_tags: 0,
        volume_groups_found: 0,
        reordered_collections: 0,
        errors: Vec::new(),
    };

    if !lib_root.exists() {
        result
            .errors
            .push(format!("资源库目录不存在: {}", lib_root.display()));
        return Ok((result, Vec::new()));
    }

    let entries: Vec<_> = fs::read_dir(&lib_root)
        .map_err(|e| format!("读取目录失败 {}: {e}", lib_root.display()))?
        .filter_map(|e| e.ok())
        .filter(|e| {
            let fname = e.file_name().to_string_lossy().into_owned();
            !(fname.starts_with('.') || fname.starts_with('$') || fname == "System Volume Information")
        })
        .collect();
    let total_entries = entries.len();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut folder_archives_cache: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let now = now_unix();

    for (entry_idx, entry) in entries.into_iter().enumerate() {
        let abs = entry.path();
        let fname = entry.file_name().to_string_lossy().into_owned();
        if entry_idx == 0 || (entry_idx + 1) % 5 == 0 || entry_idx + 1 == total_entries {
            on_progress(entry_idx + 1, total_entries, &fname);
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
            let archives = find_folder_comic_archives(&abs);
            let cnt = archives.len() as i64;
            if !archives.is_empty() {
                folder_archives_cache.insert(rel_path.clone(), archives);
            }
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
        let is_cleared = sidecar.as_ref().map(|s| s.is_cleared).unwrap_or(false);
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
                updated_at, missing, volume_count, is_cleared
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,'local',?21,?21,0,?22,?23)",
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
                folder_vol_count,
                if is_cleared { 1 } else { 0 }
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
                    is_cleared,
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

    // 将游戏标题/评价拆分、漫画作者 Tag、统一标题规范与未锁定合集排序直接融入刷新（绝不改硬盘文件，且不刷 updated_at）
    let (cleaned, tags_added, groups_found, reordered_cnt, reordered_ids) =
        auto_cleanup_library_items(
            conn,
            paths,
            lib,
            &lib_root,
            write_sidecar_enabled,
            &folder_archives_cache,
        )?;
    result.cleaned_titles = cleaned;
    result.added_tags = tags_added;
    result.volume_groups_found = groups_found;
    result.reordered_collections = reordered_cnt;

    conn.execute(
        "UPDATE libraries SET last_scan = ?1 WHERE id = ?2",
        params![now, lib.id],
    )
    .map_err(|e| e.to_string())?;

    Ok((result, reordered_ids))
}

fn auto_cleanup_library_items(
    conn: &Connection,
    paths: &AppPaths,
    lib: &Library,
    lib_root: &Path,
    write_sidecar_enabled: bool,
    folder_archives_cache: &HashMap<String, Vec<PathBuf>>,
) -> Result<(i64, i64, i64, i64, Vec<String>), String> {
    if lib.media_type != "game" && lib.media_type != "comic" {
        return Ok((0, 0, 0, 0, Vec::new()));
    }

    let mut items = db::query_items(
        conn,
        paths,
        &crate::models::ItemQuery {
            library_id: Some(lib.id),
            limit: Some(5000),
            ..Default::default()
        },
    )?;

    let mut cleaned_titles = 0i64;
    let mut added_tags = 0i64;
    let mut reordered_collections = 0i64;
    let mut reordered_ids: Vec<String> = Vec::new();
    let mut collection_children: HashMap<String, Vec<Item>> = HashMap::new();

    for it in &mut items {
        if lib.media_type == "comic" && it.is_collection {
            let mut vols = db::get_collection_volumes(conn, paths, &it.id).unwrap_or_default();
            let series_title = {
                let (clean_t, _) = parse_comic_title_and_author(&it.title);
                let parsed_col = parse_comic_volume_info(&clean_t);
                if parsed_col.series_core.chars().count() >= 2 {
                    parsed_col.series_core
                } else {
                    it.title.trim().to_string()
                }
            };

            // 1. 先检查并纠正合集标题（去掉可能残留的前缀作者/汉化组）
            if series_title != it.title.trim() && !series_title.is_empty() {
                conn.execute(
                    "UPDATE items SET title = ?1 WHERE id = ?2",
                    params![series_title, it.id],
                )
                .map_err(|e| e.to_string())?;
                it.title = series_title.clone();
                cleaned_titles += 1;
            }

            // 2. 自动纠正未锁定合集的分卷顺序（按正篇数字从小到大，外伝排在后面）
            let locked = db::is_volume_order_locked(conn, &it.id).unwrap_or(false);
            if !locked && vols.len() > 1 {
                let before_ids: Vec<String> = vols.iter().map(|v| v.id.clone()).collect();
                let mut sorted = vols.clone();
                sorted.sort_by(|a, b| {
                    comic_volume_sort_cmp(&a.title, &a.rel_path, &b.title, &b.rel_path)
                });
                let after_ids: Vec<String> = sorted.iter().map(|v| v.id.clone()).collect();
                if before_ids != after_ids {
                    let prev_first = before_ids.first().cloned();
                    let next_first = after_ids.first().cloned();
                    db::reorder_collection_volumes_auto(conn, &it.id, &after_ids)?;
                    vols = sorted;
                    reordered_collections += 1;
                    if prev_first != next_first {
                        reordered_ids.push(it.id.clone());
                    }
                }
            }

            // 3. 统一规范子卷显示名 & 自动从所有子卷补齐作者 Tag 到父合集
            let mut has_circle = it.tags.iter().any(|t| t.namespace == "circle");
            for ch in &mut vols {
                let ch_author = item_author_hint(ch)
                    .or_else(|| parse_comic_title_and_author(strip_archive_ext(&ch.rel_path)).1);
                if let Some(ref author) = ch_author {
                    let ch_has = ch.tags.iter().any(|t| t.namespace == "circle");
                    if !ch_has {
                        let tag = db::create_tag(conn, &ch.media_type, &format!("circle:{author}"))?;
                        let inserted = conn
                            .execute(
                                "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?1, ?2)",
                                params![ch.id, tag.id],
                            )
                            .map_err(|e| e.to_string())?;
                        if inserted > 0 {
                            ch.tags.push(tag);
                            added_tags += 1;
                        }
                    }
                    if !has_circle {
                        let tag = db::create_tag(conn, &it.media_type, &format!("circle:{author}"))?;
                        let inserted = conn
                            .execute(
                                "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?1, ?2)",
                                params![it.id, tag.id],
                            )
                            .map_err(|e| e.to_string())?;
                        if inserted > 0 {
                            it.tags.push(tag);
                            added_tags += 1;
                            has_circle = true;
                        }
                    }
                }

                let unified = format_unified_comic_volume_title(
                    &series_title,
                    &ch.title,
                    &ch.rel_path,
                );
                if !unified.trim().is_empty() && unified != ch.title {
                    conn.execute(
                        "UPDATE items SET title = ?1 WHERE id = ?2",
                        params![unified, ch.id],
                    )
                    .map_err(|e| e.to_string())?;
                    ch.title = unified;
                    cleaned_titles += 1;
                }
            }

            collection_children.insert(it.id.clone(), vols);
            continue;
        }

        // 文件夹式多卷漫画：未锁定时自动纠正卷顺序（复用本次扫描缓存，零多余 WalkDir）
        if lib.media_type == "comic" && !it.is_archive && it.volume_count >= 2 {
            let locked = db::is_volume_order_locked(conn, &it.id).unwrap_or(false);
            if !locked {
                if let Some(archives) = folder_archives_cache.get(&it.rel_path) {
                    let mut names: Vec<String> = archives
                        .iter()
                        .map(|p| {
                            p.file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("Volume")
                                .to_string()
                        })
                        .collect();
                    let prev_order = db::get_item_volume_order(conn, &it.id).unwrap_or_default();
                    let mut sorted_names = names.clone();
                    sorted_names.sort_by(|a, b| comic_volume_sort_cmp(a, a, b, b));
                    if sorted_names != prev_order && !sorted_names.is_empty() {
                        names.sort_by(|a, b| comic_volume_sort_cmp(a, a, b, b));
                        let prev_first = prev_order.first().cloned();
                        let next_first = names.first().cloned();
                        db::set_item_volume_order_auto(conn, &it.id, &names)?;
                        reordered_collections += 1;
                        if prev_first != next_first {
                            reordered_ids.push(it.id.clone());
                        }
                    }
                }
            }
        }

        let proposal = if lib.media_type == "game" {
            analyze_title_cleanup(it)
        } else if let Some(p) = analyze_comic_title_cleanup(it) {
            Some(p)
        } else {
            let has_circle = it.tags.iter().any(|t| t.namespace == "circle");
            if !has_circle {
                let detected_author = if !it.is_archive {
                    folder_archives_cache
                        .get(&it.rel_path)
                        .and_then(|archives| {
                            archives.iter().find_map(|p| {
                                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                                parse_comic_title_and_author(stem).1
                            })
                        })
                } else {
                    None
                };
                detected_author.map(|author| CleanupProposal {
                    item_id: it.id.clone(),
                    current_title: it.title.clone(),
                    rel_path: it.rel_path.clone(),
                    proposed_title: it.title.clone(),
                    proposed_review: None,
                    existing_summary: it.summary.clone(),
                    proposed_circle_tag: Some(author),
                    reason: "从分卷补全作者 Tag".to_string(),
                })
            } else {
                None
            }
        };

        let Some(p) = proposal else {
            continue;
        };

        let mut item_changed = false;
        let new_title = p.proposed_title.trim();
        if !new_title.is_empty() && new_title != it.title {
            conn.execute(
                "UPDATE items SET title = ?1 WHERE id = ?2",
                params![new_title, it.id],
            )
            .map_err(|e| e.to_string())?;
            it.title = new_title.to_string();
            cleaned_titles += 1;
            item_changed = true;
        }

        if let Some(review) = p.proposed_review.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let existing = it.summary.as_deref().unwrap_or("").trim();
            let merged = if existing.is_empty() {
                review.to_string()
            } else if existing.contains(review) {
                existing.to_string()
            } else {
                format!("{existing}\n{review}")
            };
            if merged != existing {
                conn.execute(
                    "UPDATE items SET summary = ?1 WHERE id = ?2",
                    params![merged, it.id],
                )
                .map_err(|e| e.to_string())?;
                item_changed = true;
            }
        }

        if let Some(circle) = p
            .proposed_circle_tag
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let raw_tag = format!("circle:{circle}");
            let tag = db::create_tag(conn, &it.media_type, &raw_tag)?;
            let inserted = conn
                .execute(
                    "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?1, ?2)",
                    params![it.id, tag.id],
                )
                .map_err(|e| e.to_string())?;
            if inserted > 0 {
                it.tags.push(tag);
                added_tags += 1;
                item_changed = true;
            }
        }

        if item_changed && write_sidecar_enabled && !it.is_collection {
            if let Ok(updated) = db::get_item(conn, paths, &it.id) {
                if let Ok(abs) = crate::portable::safe_join_rel(lib_root, &updated.rel_path) {
                    let meta = SidecarMeta {
                        id: updated.id.clone(),
                        media_type: updated.media_type.clone(),
                        category: updated.category.clone(),
                        title: updated.title.clone(),
                        external_code: updated.external_code.clone(),
                        release_date: updated.release_date.clone(),
                        rating: updated.rating,
                        summary: updated.summary.clone(),
                        launch_target: updated.launch_target.clone(),
                        launch_args: updated.launch_args.clone(),
                        play_time_sec: updated.play_time_sec,
                        is_cleared: updated.is_cleared,
                        tags: updated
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
                    let _ = write_sidecar(&abs, abs.is_file(), &meta);
                }
            }
        }
    }

    let volume_groups_found = if lib.media_type == "comic" {
        suggest_comic_volume_groups(&items, &collection_children).len() as i64
    } else {
        0
    };

    Ok((
        cleaned_titles,
        added_tags,
        volume_groups_found,
        reordered_collections,
        reordered_ids,
    ))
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
                "性行為実習っ! (1 - 2.8) 合集".to_string(),
                Some("坂井".to_string())
            )
        );
        assert_eq!(
            parse_comic_title_and_author("(C103) [社团 (作者)] 书名 [汉化]"),
            (
                "书名".to_string(),
                Some("社团 (作者)".to_string())
            )
        );
        assert_eq!(
            parse_comic_title_and_author("(FF47) [サービスヘブン (ハヤシ)] 今日から雌猫を飼うことになりました件 [中国語] [無修正]"),
            (
                "今日から雌猫を飼うことになりました件".to_string(),
                Some("サービスヘブン (ハヤシ)".to_string())
            )
        );
        assert_eq!(
            parse_comic_title_and_author("某漫画 [廉价汉化组] (1)"),
            ("某漫画".to_string(), None)
        );
        assert_eq!(
            parse_comic_title_and_author("【坂井】 标题"),
            ("标题".to_string(), Some("坂井".to_string()))
        );
        // 跳过常见非作者方括号词，只保留干净标题
        assert_eq!(
            parse_comic_title_and_author("[中国翻訳] 某漫画"),
            ("某漫画".to_string(), None)
        );
        assert_eq!(
            parse_comic_title_and_author("[DL版] 某漫画"),
            ("某漫画".to_string(), None)
        );
        assert_eq!(
            parse_comic_title_and_author("[天希个人汉化] 某漫画"),
            ("某漫画".to_string(), None)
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
        assert_eq!(p.proposed_title, "性行為実習っ! (1 - 2.8) 合集");
        assert_eq!(p.proposed_circle_tag.as_deref(), Some("坂井"));

        // 已清洗标题且已有作者 Tag 时不再重复提议补全
        item.title = "性行為実習っ! (1 - 2.8) 合集".into();
        item.tags = vec![crate::models::Tag {
            id: 1,
            media_type: "comic".into(),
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
            is_cleared: false,
            tags: circle_tag
                .map(|c| {
                    vec![crate::models::Tag {
                        id: 1,
                        media_type: "comic".into(),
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

    #[test]
    fn test_normalize_comic_series_key_and_grouping() {
        let (k1, s1, a1) =
            normalize_comic_series_key("[坂井] 性行為実習っ! (1 - 2.8) 合集[天希个人汉化]");
        let (k2, _s2, a2) =
            normalize_comic_series_key("[坂井] 性行為実習っ3 [天希个人汉化]");
        assert_eq!(a1.as_deref(), Some("坂井"));
        assert_eq!(a2.as_deref(), Some("坂井"));
        assert_eq!(k1, k2);
        assert_eq!(s1, "性行為実習っ!");

        let mut v1 = dummy_game_item(
            "性行為実習っ! (1 - 2.8) 合集[天希个人汉化]",
            "[坂井] 性行為実習っ! (1 - 2.8) 合集[天希个人汉化].cbz",
            Some("坂井"),
        );
        v1.id = "v1".into();
        v1.media_type = "comic".into();
        v1.is_archive = true;

        let mut v2 = dummy_game_item(
            "性行為実習っ3 [天希个人汉化]",
            "[坂井] 性行為実習っ3 [天希个人汉化].cbz",
            Some("坂井"),
        );
        v2.id = "v2".into();
        v2.media_type = "comic".into();
        v2.is_archive = true;

        // 不同作者的同名作品不应误合并
        let mut other = dummy_game_item("性行為実習っ2", "[别人] 性行為実習っ2.cbz", Some("别人"));
        other.id = "other".into();
        other.media_type = "comic".into();
        other.is_archive = true;

        let groups = suggest_comic_volume_groups(&[v2.clone(), v1.clone(), other], &HashMap::new());
        assert_eq!(groups.len(), 1);
        assert!(groups[0].existing_collection_id.is_none());
        assert_eq!(groups[0].author_tag.as_deref(), Some("坂井"));
        let member_ids: Vec<&str> = groups[0].members.iter().map(|m| m.item_id.as_str()).collect();
        assert_eq!(member_ids, vec!["v1", "v2"]);

        // 匹配到已有合集时应提议「追加到已有合集」
        let mut col = dummy_game_item("性行為実習っ!", "__collection__/c1", Some("坂井"));
        col.id = "c1".into();
        col.media_type = "comic".into();
        col.is_collection = true;
        let mut v3 = dummy_game_item("性行為実習っ4", "[坂井] 性行為実習っ4.cbz", Some("坂井"));
        v3.id = "v3".into();
        v3.media_type = "comic".into();
        v3.is_archive = true;
        let mut col_children = HashMap::new();
        col_children.insert("c1".to_string(), vec![v1, v2]);
        let append_groups = suggest_comic_volume_groups(&[col, v3], &col_children);
        assert_eq!(append_groups.len(), 1);
        assert_eq!(append_groups[0].existing_collection_id.as_deref(), Some("c1"));
        assert_eq!(append_groups[0].members.len(), 3);
        assert!(!append_groups[0].members[2].already_in_collection);
    }

    #[test]
    fn test_extract_cover_follows_custom_volume_order() {
        use std::io::Write;
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let folder = tmp.path().join("MultiComic");
        fs::create_dir_all(&folder).unwrap();

        let make_cbz = |path: &Path, rgb: [u8; 3]| {
            let img = image::RgbImage::from_pixel(16, 24, image::Rgb(rgb));
            let mut png_bytes = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgb8(img)
                .write_to(&mut png_bytes, image::ImageFormat::Png)
                .unwrap();
            let file = fs::File::create(path).unwrap();
            let mut zip_w = zip::ZipWriter::new(file);
            zip_w
                .start_file("01.png", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip_w.write_all(png_bytes.get_ref()).unwrap();
            zip_w.finish().unwrap();
        };

        // Vol1 红色，Vol2 蓝色
        make_cbz(&folder.join("Vol1.cbz"), [220, 30, 30]);
        make_cbz(&folder.join("Vol2.cbz"), [30, 60, 220]);

        let (rel, _) = extract_cover_for_item_with_order(
            &folder,
            "comic",
            false,
            "c-order",
            &paths,
            None,
            &["Vol2".to_string(), "Vol1".to_string()],
        )
        .unwrap();
        let decoded = image::open(paths.covers_dir.join(rel)).unwrap().to_rgb8();
        let px = decoded.get_pixel(8, 12);
        // 排在第一的是蓝色 Vol2，因此蓝色通道应明显大于红色通道
        assert!(px[2] > px[0] + 80, "expected blue cover, got {:?}", px);
    }

    #[test]
    fn test_scan_auto_cleanup_game_and_comic_preserves_updated_at() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = db::open_db(&paths.db_path).unwrap();

        let games_dir = tmp.path().join("Games");
        let gdir = games_dir.join("#DSgame 月之镜 校园恐怖解密 很好玩");
        fs::create_dir_all(&gdir).unwrap();
        fs::write(gdir.join("game.exe"), b"exe").unwrap();
        let g_lib = db::add_library(
            &conn,
            "Games",
            "game",
            None,
            None,
            &paths.to_drive_rel(&games_dir).unwrap(),
            "auto",
        )
        .unwrap();

        // 模拟旧条目带有未整理的标题与评语，并把 updated_at 设为固定旧时间
        let g_res = scan_library(&conn, &paths, &g_lib, true, None).unwrap();
        assert_eq!(g_res.added, 1);
        assert!(g_res.cleaned_titles >= 1);
        let g_items = db::query_items(&conn, &paths, &Default::default()).unwrap();
        assert_eq!(g_items[0].title, "月之镜");
        assert_eq!(g_items[0].summary.as_deref(), Some("校园恐怖解密 很好玩"));
        assert!(g_items[0].tags.iter().any(|t| t.namespace == "circle" && t.name == "DSgame"));

        conn.execute(
            "UPDATE items SET updated_at = 1234 WHERE id = ?1",
            params![g_items[0].id],
        )
        .unwrap();
        let g_res2 = scan_library(&conn, &paths, &g_lib, true, None).unwrap();
        assert_eq!(g_res2.cleaned_titles, 0);
        let g_items2 = db::query_items(&conn, &paths, &Default::default()).unwrap();
        assert_eq!(g_items2[0].updated_at, 1234);
    }

    #[test]
    fn test_parse_comic_multi_prefix_author() {
        let (title, author) = parse_comic_title_and_author(
            "[OMO&鬼畜王汉化組] [Digital] [しまぱん (立花オミナ)] 異世界ハーレム物語外伝 ~ナタリヤ編~ [中国翻訳] [DL版]",
        );
        assert_eq!(author.as_deref(), Some("しまぱん (立花オミナ)"));
        assert_eq!(title, "異世界ハーレム物語外伝 ~ナタリヤ編~");
    }

    #[test]
    fn test_comic_volume_sort_key_isekai_harem_real_cases() {
        let raw_samples = vec![
            "異世界ハーレム物語 vol.1 ~童貞喪失は4Pで~ [鬼畜王汉化組] [無修正] + (コミティア123) [しまぱん (立花オミナ)] 異世界ハーレム物語.cbz",
            "異世界ハーレム物語 vol.2-2.5.cbz",
            "[OMO&鬼畜王汉化組] [Digital] [しまぱん (立花オミナ)] 異世界ハーレム物語外伝 ~ナタリヤ編~ [中国翻訳] [DL版].cbz",
            "異世界ハーレム物語 8+8.5 [中国翻訳] [無修正].cbz",
            "異世界ハーレム物語 10 [中国翻訳] [DL版].cbz",
            "異世界ハーレム物語6 ~ 6.5 ~ 濃密!!淫行クルージング!~ [中国翻訳] [DL版].cbz",
        ];
        let mut sorted = raw_samples.clone();
        sorted.sort_by(|a, b| comic_volume_sort_cmp(a, a, b, b));
        let unified: Vec<String> = sorted
            .iter()
            .map(|r| format_unified_comic_volume_title("異世界ハーレム物語", r, r))
            .collect();
        assert_eq!(
            unified,
            vec![
                "異世界ハーレム物語 1",
                "異世界ハーレム物語 2-2.5",
                "異世界ハーレム物語 6-6.5",
                "異世界ハーレム物語 8+8.5",
                "異世界ハーレム物語 10",
                "異世界ハーレム物語 外伝 ~ナタリヤ編~",
            ]
        );

        // 全部归一化到同一系列名 "異世界ハーレム物語"
        for r in &raw_samples {
            let (key, _, _) = normalize_comic_series_key(r);
            assert_eq!(key, "異世界ハーレム物語", "failed for {r}");
        }
    }

    #[test]
    fn test_refresh_auto_reorders_unlocked_collection_and_respects_manual_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = db::open_db(&paths.db_path).unwrap();
        let comics_dir = tmp.path().join("Comics");
        fs::create_dir_all(&comics_dir).unwrap();
        let lib = db::add_library(
            &conn,
            "Comics",
            "comic",
            None,
            None,
            &paths.to_drive_rel(&comics_dir).unwrap(),
            "auto",
        )
        .unwrap();
        let now = now_unix();
        for (id, rel, ord) in [
            ("v10", "異世界ハーレム物語 10 [DL版].cbz", 1),
            ("vg", "[OMO&鬼畜王汉化組] [Digital] [しまぱん (立花オミナ)] 異世界ハーレム物語外伝 ~ナタリヤ編~ [中国翻訳].cbz", 2),
            ("v6", "異世界ハーレム物語6 ~ 6.5 ~ 濃密!~.cbz", 3),
            ("v1", "異世界ハーレム物語 vol.1 ~童貞喪失~.cbz", 4),
        ] {
            fs::write(comics_dir.join(rel), b"zip").unwrap();
            conn.execute(
                "INSERT INTO items (id, library_id, media_type, title, rel_path, is_archive, created_at, updated_at, volume_order)
                 VALUES (?1, ?2, 'comic', ?3, ?3, 1, ?4, ?4, ?5)",
                params![id, lib.id, rel, now, ord],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO items (id, library_id, media_type, title, rel_path, is_collection, volume_count, created_at, updated_at)
             VALUES ('col1', ?1, 'comic', '異世界ハーレム物語', '__collection__/col1', 1, 4, ?2, ?2)",
            params![lib.id, now],
        )
        .unwrap();
        conn.execute(
            "UPDATE items SET parent_id = 'col1' WHERE id IN ('v10', 'vg', 'v6', 'v1')",
            [],
        )
        .unwrap();

        // 首次刷新：未锁定，自动按 1 -> 6-6.5 -> 10 -> 外伝 排好，统一标题并补齐作者
        let res = scan_library(&conn, &paths, &lib, false, None).unwrap();
        assert_eq!(res.reordered_collections, 1);
        let vols = db::get_collection_volumes(&conn, &paths, "col1").unwrap();
        let ids: Vec<&str> = vols.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, vec!["v1", "v6", "v10", "vg"]);
        assert_eq!(vols[0].title, "異世界ハーレム物語 1");
        assert_eq!(vols[1].title, "異世界ハーレム物語 6-6.5");
        assert_eq!(vols[2].title, "異世界ハーレム物語 10");
        assert_eq!(vols[3].title, "異世界ハーレム物語 外伝 ~ナタリヤ編~");
        let col = db::get_item(&conn, &paths, "col1").unwrap();
        assert!(col.tags.iter().any(|t| t.namespace == "circle" && t.name == "しまぱん (立花オミナ)"));

        // 用户手动拖动锁定顺序为 vg -> v10 -> v6 -> v1，再刷新必须尊重用户顺序
        db::reorder_collection_volumes(
            &conn,
            "col1",
            &["vg".into(), "v10".into(), "v6".into(), "v1".into()],
        )
        .unwrap();
        let res2 = scan_library(&conn, &paths, &lib, false, None).unwrap();
        assert_eq!(res2.reordered_collections, 0);
        let vols2 = db::get_collection_volumes(&conn, &paths, "col1").unwrap();
        let ids2: Vec<&str> = vols2.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids2, vec!["vg", "v10", "v6", "v1"]);
    }

    #[test]
    fn test_multi_word_ascii_circle_and_dual_bracket_author() {
        // #Big S Studio NTR狂热 -> circle 必须是 "Big S Studio"，不能被截成 "Big"
        assert_eq!(
            extract_hash_circle("#Big S Studio NTR狂热").as_deref(),
            Some("Big S Studio")
        );

        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_exe_dir(tmp.path()).unwrap();
        let conn = db::open_db(&paths.db_path).unwrap();
        let lib = db::add_library(&conn, "Games", "game", None, None, "Games", "auto").unwrap();
        let now = db::now_unix();
        conn.execute(
            "INSERT INTO items (id, library_id, media_type, title, rel_path, created_at, updated_at)
             VALUES ('g_ntr', ?1, 'game', '#Big S Studio NTR狂热', '#Big S Studio NTR狂热', ?2, ?2)",
            params![lib.id, now],
        )
        .unwrap();

        let item = db::get_item(&conn, &paths, "g_ntr").unwrap();
        let prop = analyze_title_cleanup(&item).unwrap();
        assert_eq!(prop.proposed_circle_tag.as_deref(), Some("Big S Studio"));
        assert_eq!(prop.proposed_title, "NTR狂热");

        // 若条目已有任一 circle 标签，则不重复自动补第二个 circle
        db::set_item_tags(&conn, "g_ntr", &["circle:Big S Studio".to_string()]).unwrap();
        let item_tagged = db::get_item(&conn, &paths, "g_ntr").unwrap();
        let prop_tagged = analyze_title_cleanup(&item_tagged).unwrap();
        assert!(prop_tagged.proposed_circle_tag.is_none());

        // 下划线括号标准化
        assert_eq!(normalize_author_name("COMEX_(珍緑)"), "COMEX (珍緑)");

        // 双括号作者合并为单一作者标签
        let (title, author) = parse_comic_title_and_author("[立花オミナ][しまぱん] 異世界ハーレム物語 [中国翻訳]");
        assert_eq!(author.as_deref(), Some("しまぱん (立花オミナ)"));
        assert_eq!(title, "異世界ハーレム物語");
    }
}
