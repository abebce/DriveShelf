use crate::models::{
    AudioManifest, AudioTrack, ComicManifest, ComicPageInfo, ComicVolumeInfo, SubtitleCue,
    VideoEpisode, VideoManifest,
};
use crate::portable::normalize_rel_path;
use crate::scanner::nat_cmp;
use image::imageops::FilterType;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "bmp"];
pub const VIDEO_EXTS: &[&str] = &["mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "ts"];
pub const AUDIO_EXTS: &[&str] = &[
    "mp3", "flac", "wav", "m4a", "ogg", "opus", "aac", "wma", "mp4", "m4v", "webm",
];

static LRC_TS_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\[(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?\]").unwrap());
static VTT_RANGE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:(\d{1,2}):)?(\d{2}):(\d{2})[.,](\d{3})\s*-->\s*(?:(\d{1,2}):)?(\d{2}):(\d{2})[.,](\d{3})")
        .unwrap()
});
static SE_EP_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)S(\d{1,2})E(\d{1,3})").unwrap());
static CN_EP_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"第\s*(\d{1,3})\s*[集话話期]").unwrap());
static EP_NUM_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\bEP?\.?\s*(\d{1,3})\b").unwrap());

#[derive(Debug, Clone)]
pub enum CachedVolumeSource {
    Folder(Vec<PathBuf>),
    Zip {
        archive_path: PathBuf,
        entries: Vec<String>,
    },
}

#[derive(Debug, Clone)]
pub struct CachedVolume {
    pub name: String,
    pub start_page: usize,
    pub page_count: usize,
    pub source: CachedVolumeSource,
}

#[derive(Debug, Clone)]
pub enum CachedComicSource {
    Folder(Vec<PathBuf>),
    Zip {
        archive_path: PathBuf,
        entries: Vec<String>,
    },
    MultiVolume(Vec<CachedVolume>),
}

const MAX_CACHED_COMICS: usize = 30;

#[derive(Debug, Default)]
pub struct ComicCache {
    pub entries: HashMap<String, CachedComicSource>,
    pub order: VecDeque<String>,
}

impl ComicCache {
    pub fn insert(&mut self, item_id: String, source: CachedComicSource) {
        self.order.retain(|x| x != &item_id);
        self.order.push_back(item_id.clone());
        self.entries.insert(item_id, source);
        while self.order.len() > MAX_CACHED_COMICS {
            if let Some(evicted) = self.order.pop_front() {
                self.entries.remove(&evicted);
            }
        }
    }

    pub fn get(&mut self, item_id: &str) -> Option<&CachedComicSource> {
        if self.entries.contains_key(item_id) {
            self.order.retain(|x| x != item_id);
            self.order.push_back(item_id.to_string());
            self.entries.get(item_id)
        } else {
            None
        }
    }

    pub fn remove(&mut self, item_id: &str) {
        self.order.retain(|x| x != item_id);
        self.entries.remove(item_id);
    }
}

pub fn ext_in(path: &Path, exts: &[&str]) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|s| exts.contains(&s.to_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn mime_for_path(name: &str) -> &'static str {
    let ext = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => "application/octet-stream",
    }
}

fn list_zip_images(archive_path: &Path) -> Result<Vec<String>, String> {
    let file = File::open(archive_path).map_err(|e| format!("打开压缩包失败: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("解析 ZIP 失败: {e}"))?;
    let mut names: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_string();
            if name.starts_with("__MACOSX/") {
                continue;
            }
            if ext_in(Path::new(&name), IMAGE_EXTS) {
                names.push(name);
            }
        }
    }
    names.sort_by(|a, b| nat_cmp(a, b));
    Ok(names)
}

fn list_folder_images(abs_path: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in WalkDir::new(abs_path).max_depth(3).into_iter().filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy();
        if fname.starts_with('.') {
            continue;
        }
        if ext_in(entry.path(), IMAGE_EXTS) {
            files.push(entry.path().to_path_buf());
        }
    }
    files.sort_by(|a, b| {
        let ra = a
            .strip_prefix(abs_path)
            .map(normalize_rel_path)
            .unwrap_or_default();
        let rb = b
            .strip_prefix(abs_path)
            .map(normalize_rel_path)
            .unwrap_or_default();
        nat_cmp(&ra, &rb)
    });
    files
}

fn read_zip_entry_bytes(archive_path: &Path, entry_name: &str) -> Result<(Vec<u8>, &'static str), String> {
    let file = File::open(archive_path).map_err(|e| format!("打开压缩包失败: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("解析 ZIP 失败: {e}"))?;
    let mut entry = archive
        .by_name(entry_name)
        .map_err(|e| format!("读取压缩包内页面失败: {e}"))?;
    let mut buf = Vec::with_capacity(entry.size() as usize);
    entry
        .read_to_end(&mut buf)
        .map_err(|e| format!("解压页面字节失败: {e}"))?;
    Ok((buf, mime_for_path(entry_name)))
}

/// 按用户自定义卷名顺序重排列表；未出现在自定义列表中的新分卷保留在末尾自然顺序。
pub fn apply_custom_volume_order<T>(items: &mut [T], order: &[String], name_of: impl Fn(&T) -> &str) {
    if order.is_empty() {
        return;
    }
    let pos_map: HashMap<&str, usize> = order
        .iter()
        .enumerate()
        .map(|(i, s)| (s.as_str(), i))
        .collect();
    items.sort_by(|a, b| {
        let na = name_of(a);
        let nb = name_of(b);
        match (pos_map.get(na), pos_map.get(nb)) {
            (Some(ia), Some(ib)) => ia.cmp(ib),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => nat_cmp(na, nb),
        }
    });
}

/// 生成单页或多卷漫画清单元数据并写入内存缓存（支持文件夹散图、单包 .zip/.cbz、以及文件夹内多卷 .zip/.cbz）。
pub fn load_comic_manifest(
    item_id: &str,
    title: &str,
    abs_path: &Path,
    cache: &mut ComicCache,
) -> Result<ComicManifest, String> {
    load_comic_manifest_with_order(item_id, title, abs_path, &[], cache)
}

/// 同 `load_comic_manifest`，并支持对文件夹型多卷漫画应用用户自定义分卷顺序。
pub fn load_comic_manifest_with_order(
    item_id: &str,
    title: &str,
    abs_path: &Path,
    custom_order: &[String],
    cache: &mut ComicCache,
) -> Result<ComicManifest, String> {
    if !abs_path.exists() {
        return Err(format!("漫画路径不存在: {}", abs_path.display()));
    }

    if abs_path.is_file() {
        if !ext_in(abs_path, &["zip", "cbz"]) {
            return Err("当前内置直读支持文件夹与 .zip/.cbz".to_string());
        }
        let names = list_zip_images(abs_path)?;
        let pages: Vec<ComicPageInfo> = names
            .iter()
            .enumerate()
            .map(|(index, name)| ComicPageInfo {
                index,
                name: name.clone(),
            })
            .collect();
        let volumes = if pages.is_empty() {
            Vec::new()
        } else {
            vec![ComicVolumeInfo {
                index: 0,
                name: title.to_string(),
                start_page: 0,
                page_count: pages.len(),
            }]
        };
        cache.insert(
            item_id.to_string(),
            CachedComicSource::Zip {
                archive_path: abs_path.to_path_buf(),
                entries: names,
            },
        );
        return Ok(ComicManifest {
            item_id: item_id.to_string(),
            title: title.to_string(),
            is_archive: true,
            pages,
            volumes,
        });
    }

    // 文件夹漫画：如果包含 .zip/.cbz 分卷压缩包，按自然顺序（或自定义顺序）拼成多卷连续阅读
    let archives = crate::scanner::find_folder_comic_archives(abs_path);
    if !archives.is_empty() {
        let mut pairs: Vec<(String, PathBuf)> = archives
            .into_iter()
            .map(|p| {
                let vol_name = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Volume")
                    .to_string();
                (vol_name, p)
            })
            .collect();
        apply_custom_volume_order(&mut pairs, custom_order, |(name, _)| name.as_str());
        return load_comic_collection_manifest(item_id, title, &pairs, cache);
    }

    // 纯散图文件夹（最多向下扫描 3 层，支持按话分子目录）
    let files = list_folder_images(abs_path);
    let pages: Vec<ComicPageInfo> = files
        .iter()
        .enumerate()
        .map(|(index, p)| ComicPageInfo {
            index,
            name: p
                .strip_prefix(abs_path)
                .map(normalize_rel_path)
                .unwrap_or_else(|_| p.file_name().unwrap_or_default().to_string_lossy().into_owned()),
        })
        .collect();
    let volumes = if pages.is_empty() {
        Vec::new()
    } else {
        vec![ComicVolumeInfo {
            index: 0,
            name: title.to_string(),
            start_page: 0,
            page_count: pages.len(),
        }]
    };

    cache.insert(item_id.to_string(), CachedComicSource::Folder(files));

    Ok(ComicManifest {
        item_id: item_id.to_string(),
        title: title.to_string(),
        is_archive: false,
        pages,
        volumes,
    })
}

/// 将多个独立漫画文件/文件夹（例如用户手动合并的合集）拼接为一个连续阅读的清单元数据。
pub fn load_comic_collection_manifest(
    collection_id: &str,
    title: &str,
    volume_items: &[(String, PathBuf)],
    cache: &mut ComicCache,
) -> Result<ComicManifest, String> {
    let mut pages: Vec<ComicPageInfo> = Vec::new();
    let mut volumes: Vec<ComicVolumeInfo> = Vec::new();
    let mut cached_vols: Vec<CachedVolume> = Vec::new();
    let mut has_archive = false;

    for (vol_name, abs_path) in volume_items {
        if !abs_path.exists() {
            continue;
        }
        let start_page = pages.len();
        if abs_path.is_file() {
            if !ext_in(abs_path, &["zip", "cbz"]) {
                continue;
            }
            let Ok(names) = list_zip_images(abs_path) else {
                continue;
            };
            if names.is_empty() {
                continue;
            }
            has_archive = true;
            let count = names.len();
            for name in &names {
                pages.push(ComicPageInfo {
                    index: pages.len(),
                    name: name.clone(),
                });
            }
            let vol_idx = volumes.len();
            volumes.push(ComicVolumeInfo {
                index: vol_idx,
                name: vol_name.clone(),
                start_page,
                page_count: count,
            });
            cached_vols.push(CachedVolume {
                name: vol_name.clone(),
                start_page,
                page_count: count,
                source: CachedVolumeSource::Zip {
                    archive_path: abs_path.clone(),
                    entries: names,
                },
            });
        } else {
            let files = list_folder_images(abs_path);
            if files.is_empty() {
                continue;
            }
            let count = files.len();
            for p in &files {
                pages.push(ComicPageInfo {
                    index: pages.len(),
                    name: p
                        .strip_prefix(abs_path)
                        .map(normalize_rel_path)
                        .unwrap_or_else(|_| p.file_name().unwrap_or_default().to_string_lossy().into_owned()),
                });
            }
            let vol_idx = volumes.len();
            volumes.push(ComicVolumeInfo {
                index: vol_idx,
                name: vol_name.clone(),
                start_page,
                page_count: count,
            });
            cached_vols.push(CachedVolume {
                name: vol_name.clone(),
                start_page,
                page_count: count,
                source: CachedVolumeSource::Folder(files),
            });
        }
    }

    cache.insert(
        collection_id.to_string(),
        CachedComicSource::MultiVolume(cached_vols),
    );

    Ok(ComicManifest {
        item_id: collection_id.to_string(),
        title: title.to_string(),
        is_archive: has_archive,
        pages,
        volumes,
    })
}

/// 读取缓存中的单页漫画字节和 MIME 类型（供 `comic://` 自定义协议调用）。
pub fn read_comic_page(
    source: &CachedComicSource,
    page_index: usize,
) -> Result<(Vec<u8>, &'static str), String> {
    match source {
        CachedComicSource::Folder(files) => {
            let path = files
                .get(page_index)
                .ok_or_else(|| format!("页码越界: {page_index}"))?;
            let bytes = fs::read(path).map_err(|e| format!("读取图片失败: {e}"))?;
            let mime = mime_for_path(&path.to_string_lossy());
            Ok((bytes, mime))
        }
        CachedComicSource::Zip {
            archive_path,
            entries,
        } => {
            let name = entries
                .get(page_index)
                .ok_or_else(|| format!("页码越界: {page_index}"))?;
            read_zip_entry_bytes(archive_path, name)
        }
        CachedComicSource::MultiVolume(volumes) => {
            let vol = volumes
                .iter()
                .find(|v| page_index >= v.start_page && page_index < v.start_page + v.page_count)
                .ok_or_else(|| format!("页码越界: {page_index}"))?;
            let local_idx = page_index - vol.start_page;
            match &vol.source {
                CachedVolumeSource::Folder(files) => {
                    let path = files
                        .get(local_idx)
                        .ok_or_else(|| format!("卷内页码越界: {local_idx}"))?;
                    let bytes = fs::read(path).map_err(|e| format!("读取图片失败: {e}"))?;
                    let mime = mime_for_path(&path.to_string_lossy());
                    Ok((bytes, mime))
                }
                CachedVolumeSource::Zip {
                    archive_path,
                    entries,
                } => {
                    let name = entries
                        .get(local_idx)
                        .ok_or_else(|| format!("卷内页码越界: {local_idx}"))?;
                    read_zip_entry_bytes(archive_path, name)
                }
            }
        }
    }
}

/// 扫描 ASMR 音轨列表并匹配同级/相邻台本字幕（.lrc / .vtt / .srt）。
pub fn load_audio_manifest(
    item_id: &str,
    title: &str,
    cover_abs: Option<String>,
    abs_path: &Path,
) -> Result<AudioManifest, String> {
    if !abs_path.exists() {
        return Err(format!("音频路径不存在: {}", abs_path.display()));
    }

    let mut audio_files: Vec<PathBuf> = Vec::new();
    let mut sub_index: HashMap<String, PathBuf> = HashMap::new();

    if abs_path.is_file() {
        if ext_in(abs_path, AUDIO_EXTS) {
            audio_files.push(abs_path.to_path_buf());
            if let Some(parent) = abs_path.parent() {
                collect_subtitles_shallow(parent, &mut sub_index);
            }
        }
    } else {
        for entry in WalkDir::new(abs_path).max_depth(3).into_iter().filter_map(|e| e.ok()) {
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if ext_in(p, AUDIO_EXTS) {
                audio_files.push(p.to_path_buf());
            } else if ext_in(p, &["lrc", "vtt", "srt"]) {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    sub_index
                        .entry(stem.to_lowercase())
                        .or_insert_with(|| p.to_path_buf());
                }
            }
        }
    }

    audio_files.sort_by(|a, b| {
        let ra = a
            .strip_prefix(abs_path)
            .map(normalize_rel_path)
            .unwrap_or_else(|_| a.to_string_lossy().into_owned());
        let rb = b
            .strip_prefix(abs_path)
            .map(normalize_rel_path)
            .unwrap_or_else(|_| b.to_string_lossy().into_owned());
        nat_cmp(&ra, &rb)
    });

    let tracks: Vec<AudioTrack> = audio_files
        .into_iter()
        .enumerate()
        .map(|(index, p)| {
            let name = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Track")
                .to_string();
            let rel_path = p
                .strip_prefix(abs_path)
                .map(normalize_rel_path)
                .unwrap_or_else(|_| p.file_name().unwrap_or_default().to_string_lossy().into_owned());
            let sub_path = find_matching_subtitle(&p, &sub_index);
            let subtitles = sub_path
                .as_deref()
                .and_then(|sp| read_text_file_auto_encoding(sp).ok().map(|txt| parse_subtitles(sp, &txt)))
                .unwrap_or_default();

            AudioTrack {
                index,
                name,
                rel_path,
                abs_path: p.to_string_lossy().into_owned(),
                subtitle_path: sub_path.map(|s| s.to_string_lossy().into_owned()),
                subtitles,
            }
        })
        .collect();

    Ok(AudioManifest {
        item_id: item_id.to_string(),
        title: title.to_string(),
        cover_abs,
        tracks,
    })
}

fn collect_subtitles_shallow(dir: &Path, sub_index: &mut HashMap<String, PathBuf>) {
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.is_file() && ext_in(&p, &["lrc", "vtt", "srt"]) {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    sub_index
                        .entry(stem.to_lowercase())
                        .or_insert_with(|| p.to_path_buf());
                }
            }
        }
    }
}

fn find_matching_subtitle(audio_path: &Path, sub_index: &HashMap<String, PathBuf>) -> Option<PathBuf> {
    for ext in ["lrc", "vtt", "srt"] {
        let candidate = audio_path.with_extension(ext);
        if candidate.exists() {
            return Some(candidate);
        }
    }
    let stem = audio_path.file_stem()?.to_str()?.to_lowercase();
    sub_index.get(&stem).cloned()
}

/// 读取字幕文本，支持 UTF-8（含 BOM）与 Windows 常见的 UTF-16 LE/BE BOM。
pub fn read_text_file_auto_encoding(path: &Path) -> Result<String, String> {
    let raw = fs::read(path).map_err(|e| format!("读取字幕文件失败: {e}"))?;
    if raw.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Ok(String::from_utf16_lossy(&u16s));
    }
    if raw.starts_with(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return Ok(String::from_utf16_lossy(&u16s));
    }
    let slice = if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &raw[3..]
    } else {
        &raw[..]
    };
    Ok(String::from_utf8_lossy(slice).into_owned())
}

pub fn parse_subtitles(path: &Path, content: &str) -> Vec<SubtitleCue> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "lrc" => parse_lrc(content),
        "vtt" | "srt" => parse_vtt_or_srt(content),
        _ => Vec::new(),
    }
}

pub fn parse_lrc(content: &str) -> Vec<SubtitleCue> {
    let mut cues: Vec<SubtitleCue> = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut timestamps: Vec<u64> = Vec::new();
        let mut last_end = 0usize;
        for cap in LRC_TS_RE.captures_iter(trimmed) {
            let m = cap.get(0).unwrap();
            let min: u64 = cap[1].parse().unwrap_or(0);
            let sec: u64 = cap[2].parse().unwrap_or(0);
            let frac_ms: u64 = match cap.get(3).map(|x| x.as_str()) {
                Some(f) if f.len() == 1 => f.parse::<u64>().unwrap_or(0) * 100,
                Some(f) if f.len() == 2 => f.parse::<u64>().unwrap_or(0) * 10,
                Some(f) => f.parse::<u64>().unwrap_or(0),
                None => 0,
            };
            timestamps.push((min * 60 + sec) * 1000 + frac_ms);
            last_end = m.end();
        }
        if timestamps.is_empty() {
            continue;
        }
        let text = trimmed[last_end..].trim().to_string();
        if text.is_empty() {
            continue;
        }
        for ts in timestamps {
            cues.push(SubtitleCue {
                start_ms: ts,
                end_ms: ts + 5000,
                text: text.clone(),
            });
        }
    }
    cues.sort_by_key(|c| c.start_ms);
    for i in 0..cues.len() {
        if i + 1 < cues.len() {
            let next_start = cues[i + 1].start_ms;
            cues[i].end_ms = next_start.max(cues[i].start_ms + 100);
        }
    }
    cues
}

pub fn parse_vtt_or_srt(content: &str) -> Vec<SubtitleCue> {
    let mut cues: Vec<SubtitleCue> = Vec::new();
    let lines: Vec<&str> = content.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim();
        if let Some(cap) = VTT_RANGE_RE.captures(line) {
            let start_ms = hms_ms(
                cap.get(1).map(|m| m.as_str()),
                &cap[2],
                &cap[3],
                &cap[4],
            );
            let end_ms = hms_ms(
                cap.get(5).map(|m| m.as_str()),
                &cap[6],
                &cap[7],
                &cap[8],
            );
            i += 1;
            let mut text_lines = Vec::new();
            while i < lines.len() && !lines[i].trim().is_empty() {
                text_lines.push(lines[i].trim());
                i += 1;
            }
            let text = text_lines.join("\n");
            if !text.is_empty() {
                cues.push(SubtitleCue {
                    start_ms,
                    end_ms: end_ms.max(start_ms + 100),
                    text,
                });
            }
        } else {
            i += 1;
        }
    }
    cues
}

fn hms_ms(h: Option<&str>, m: &str, s: &str, ms: &str) -> u64 {
    let hh: u64 = h.and_then(|v| v.parse().ok()).unwrap_or(0);
    let mm: u64 = m.parse().unwrap_or(0);
    let ss: u64 = s.parse().unwrap_or(0);
    let mss: u64 = ms.parse().unwrap_or(0);
    ((hh * 3600 + mm * 60 + ss) * 1000) + mss
}

/// 从视频文件名提取友好的集数标签（如 `S01E05` -> `第 05 集` 或 `S02 · 第 05 集`）。
pub fn extract_episode_label(file_name: &str, fallback_index: usize) -> String {
    if let Some(cap) = SE_EP_RE.captures(file_name) {
        let season: u32 = cap[1].parse().unwrap_or(1);
        let ep: u32 = cap[2].parse().unwrap_or((fallback_index + 1) as u32);
        if season > 1 {
            return format!("S{season:02} · 第 {ep:02} 集");
        }
        return format!("第 {ep:02} 集");
    }
    if let Some(cap) = CN_EP_RE.captures(file_name) {
        let ep: u32 = cap[1].parse().unwrap_or((fallback_index + 1) as u32);
        return format!("第 {ep:02} 集");
    }
    if let Some(cap) = EP_NUM_RE.captures(file_name) {
        let ep: u32 = cap[1].parse().unwrap_or((fallback_index + 1) as u32);
        return format!("第 {ep:02} 集");
    }
    format!("第 {:02} 集", fallback_index + 1)
}

/// 统计资源路径内包含的视频文件数量（用于自动区分电影 vs 电视剧）。
pub fn count_video_files(abs_path: &Path) -> usize {
    if abs_path.is_file() {
        return usize::from(ext_in(abs_path, VIDEO_EXTS));
    }
    WalkDir::new(abs_path)
        .max_depth(3)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file() && ext_in(e.path(), VIDEO_EXTS))
        .count()
}

/// 加载视频或剧集的全部集数清单（自然排序）。
pub fn load_video_manifest(
    item_id: &str,
    title: &str,
    category: Option<String>,
    cover_abs: Option<String>,
    abs_path: &Path,
) -> Result<VideoManifest, String> {
    if !abs_path.exists() {
        return Err(format!("视频路径不存在: {}", abs_path.display()));
    }
    let mut files: Vec<PathBuf> = Vec::new();
    if abs_path.is_file() {
        if ext_in(abs_path, VIDEO_EXTS) {
            files.push(abs_path.to_path_buf());
        }
    } else {
        for entry in WalkDir::new(abs_path).max_depth(3).into_iter().filter_map(|e| e.ok()) {
            if entry.file_type().is_file() && ext_in(entry.path(), VIDEO_EXTS) {
                files.push(entry.path().to_path_buf());
            }
        }
    }
    files.sort_by(|a, b| {
        let ra = a
            .strip_prefix(abs_path)
            .map(normalize_rel_path)
            .unwrap_or_else(|_| a.to_string_lossy().into_owned());
        let rb = b
            .strip_prefix(abs_path)
            .map(normalize_rel_path)
            .unwrap_or_else(|_| b.to_string_lossy().into_owned());
        nat_cmp(&ra, &rb)
    });

    let episodes: Vec<VideoEpisode> = files
        .into_iter()
        .enumerate()
        .map(|(index, p)| {
            let file_name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("video")
                .to_string();
            let rel_path = p
                .strip_prefix(abs_path)
                .map(normalize_rel_path)
                .unwrap_or_else(|_| file_name.clone());
            let file_size = p.metadata().map(|m| m.len() as i64).unwrap_or(0);
            let label = extract_episode_label(&file_name, index);
            VideoEpisode {
                index,
                label,
                file_name,
                rel_path,
                abs_path: p.to_string_lossy().into_owned(),
                file_size,
            }
        })
        .collect();

    Ok(VideoManifest {
        item_id: item_id.to_string(),
        title: title.to_string(),
        category,
        cover_abs,
        episodes,
    })
}

/// 在视频目录中找到最大的视频文件（用于文件夹型视频的截帧与播放）。
pub fn find_primary_video(abs_path: &Path) -> Option<PathBuf> {
    if abs_path.is_file() {
        return if ext_in(abs_path, VIDEO_EXTS) {
            Some(abs_path.to_path_buf())
        } else {
            None
        };
    }
    let mut best: Option<(u64, PathBuf)> = None;
    for entry in WalkDir::new(abs_path).max_depth(2).into_iter().filter_map(|e| e.ok()) {
        if entry.file_type().is_file() && ext_in(entry.path(), VIDEO_EXTS) {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if best.as_ref().map(|(s, _)| size > *s).unwrap_or(true) {
                best = Some((size, entry.path().to_path_buf()));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// 查找可用的 ffmpeg 可执行路径（配置 -> tools/ffmpeg.exe -> PATH）。
pub fn resolve_ffmpeg(configured: &str, tools_dir: &Path) -> Option<PathBuf> {
    if !configured.trim().is_empty() {
        let p = PathBuf::from(configured.trim());
        if p.exists() {
            return Some(p);
        }
    }
    let bundled = tools_dir.join("ffmpeg.exe");
    if bundled.exists() {
        return Some(bundled);
    }
    which_in_path("ffmpeg.exe").or_else(|| which_in_path("ffmpeg"))
}

fn which_in_path(bin: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn probe_video_duration_secs(ffmpeg_path: &Path, video_path: &Path) -> Option<f64> {
    let ffprobe = ffmpeg_path
        .parent()
        .map(|d| d.join("ffprobe.exe"))
        .filter(|p| p.exists())
        .or_else(|| which_in_path("ffprobe.exe"))?;

    let mut cmd = Command::new(ffprobe);
    cmd.args([
        "-v",
        "error",
        "-show_entries",
        "format=duration",
        "-of",
        "default=noprint_wrappers=1:nokey=1",
    ])
    .arg(video_path);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).trim().parse::<f64>().ok()
}

/// 调用 ffmpeg 在约 15% 处截帧并存为 WebP 缩略图（无 ffmpeg 时返回 Err 静默降级）。
pub fn extract_video_thumbnail(
    ffmpeg_path: &Path,
    video_path: &Path,
    out_webp: &Path,
) -> Result<(), String> {
    let seek = probe_video_duration_secs(ffmpeg_path, video_path)
        .map(|d| (d * 0.15).clamp(2.0, 120.0))
        .unwrap_or(5.0);

    let bytes = run_ffmpeg_frame(ffmpeg_path, video_path, seek)
        .or_else(|_| run_ffmpeg_frame(ffmpeg_path, video_path, 0.0))?;

    let img = image::load_from_memory(&bytes).map_err(|e| format!("解码视频帧失败: {e}"))?;
    let thumb = img.resize(960, 540, FilterType::CatmullRom);
    thumb
        .save_with_format(out_webp, image::ImageFormat::WebP)
        .map_err(|e| format!("保存视频缩略图失败: {e}"))?;
    Ok(())
}

fn run_ffmpeg_frame(ffmpeg_path: &Path, video_path: &Path, seek_sec: f64) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new(ffmpeg_path);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-ss",
        &format!("{seek_sec:.2}"),
        "-i",
    ])
    .arg(video_path)
    .args([
        "-vframes",
        "1",
        "-vf",
        "scale=960:-2",
        "-f",
        "image2pipe",
        "-vcodec",
        "png",
        "pipe:1",
    ]);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd.output().map_err(|e| format!("运行 ffmpeg 失败: {e}"))?;
    if !output.status.success() || output.stdout.is_empty() {
        return Err(format!(
            "ffmpeg 截帧未返回图像: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn test_parse_lrc_multi_timestamp_and_ordering() {
        let raw = "[ti:Test]\n[00:10.50]第二句\n[00:02.00][00:25.25]重复台词\n";
        let cues = parse_lrc(raw);
        assert_eq!(cues.len(), 3);
        assert_eq!(cues[0].start_ms, 2000);
        assert_eq!(cues[0].end_ms, 10500);
        assert_eq!(cues[0].text, "重复台词");
        assert_eq!(cues[1].start_ms, 10500);
        assert_eq!(cues[1].text, "第二句");
        assert_eq!(cues[2].start_ms, 25250);
    }

    #[test]
    fn test_parse_vtt_and_srt() {
        let vtt = "WEBVTT\n\n00:01.500 --> 00:04.200\n你好世界\n第二行\n\n01:02:03.000 --> 01:02:05.500\n结尾\n";
        let cues = parse_vtt_or_srt(vtt);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].start_ms, 1500);
        assert_eq!(cues[0].end_ms, 4200);
        assert_eq!(cues[0].text, "你好世界\n第二行");
        assert_eq!(cues[1].start_ms, 3723000);

        let srt = "1\n00:00:01,250 --> 00:00:03,000\n字幕A\n";
        let scues = parse_vtt_or_srt(srt);
        assert_eq!(scues.len(), 1);
        assert_eq!(scues[0].start_ms, 1250);
        assert_eq!(scues[0].text, "字幕A");
    }

    #[test]
    fn test_zip_comic_manifest_natural_sort_and_read() {
        let tmp = tempfile::tempdir().unwrap();
        let cbz = tmp.path().join("sample.cbz");
        {
            let file = File::create(&cbz).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let opt = zip::write::SimpleFileOptions::default();
            for (name, payload) in [
                ("10.jpg", b"page10".as_slice()),
                ("2.jpg", b"page2".as_slice()),
                ("1.jpg", b"page1".as_slice()),
                ("readme.txt", b"ignore".as_slice()),
            ] {
                zip.start_file(name, opt).unwrap();
                zip.write_all(payload).unwrap();
            }
            zip.finish().unwrap();
        }

        let mut cache = ComicCache::default();
        let manifest = load_comic_manifest("item-1", "Sample", &cbz, &mut cache).unwrap();
        assert!(manifest.is_archive);
        let names: Vec<_> = manifest.pages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["1.jpg", "2.jpg", "10.jpg"]);

        let src = cache.entries.get("item-1").unwrap();
        let (bytes, mime) = read_comic_page(src, 1).unwrap();
        assert_eq!(bytes, b"page2");
        assert_eq!(mime, "image/jpeg");
    }

    #[test]
    fn test_multi_volume_folder_manifest_and_cross_volume_read() {
        let tmp = tempfile::tempdir().unwrap();
        let make_cbz = |name: &str, entries: &[(&str, &[u8])]| {
            let path = tmp.path().join(name);
            let file = File::create(&path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let opt = zip::write::SimpleFileOptions::default();
            for (ename, payload) in entries {
                zip.start_file(*ename, opt).unwrap();
                zip.write_all(payload).unwrap();
            }
            zip.finish().unwrap();
        };
        make_cbz("Work 10.cbz", &[("01.jpg", b"v10-p1")]);
        make_cbz("Work 2.cbz", &[("01.jpg", b"v2-p1"), ("02.jpg", b"v2-p2")]);
        make_cbz("Work 1.zip", &[("01.jpg", b"v1-p1")]);

        let mut cache = ComicCache::default();
        let manifest = load_comic_manifest("col-1", "Work", tmp.path(), &mut cache).unwrap();
        assert!(manifest.is_archive);
        assert_eq!(manifest.volumes.len(), 3);
        assert_eq!(manifest.pages.len(), 4);
        assert_eq!(manifest.volumes[0].name, "Work 1");
        assert_eq!(manifest.volumes[0].start_page, 0);
        assert_eq!(manifest.volumes[1].name, "Work 2");
        assert_eq!(manifest.volumes[1].start_page, 1);
        assert_eq!(manifest.volumes[2].name, "Work 10");
        assert_eq!(manifest.volumes[2].start_page, 3);

        let src = cache.entries.get("col-1").unwrap();
        assert_eq!(read_comic_page(src, 0).unwrap().0, b"v1-p1");
        assert_eq!(read_comic_page(src, 1).unwrap().0, b"v2-p1");
        assert_eq!(read_comic_page(src, 2).unwrap().0, b"v2-p2");
        assert_eq!(read_comic_page(src, 3).unwrap().0, b"v10-p1");
    }

    #[test]
    fn test_audio_manifest_matches_lrc_subtitles() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("02_sleep.mp3"), b"mp3").unwrap();
        fs::write(tmp.path().join("01_intro.mp3"), b"mp3").unwrap();
        fs::write(tmp.path().join("01_intro.lrc"), "[00:01.00]欢迎收听\n").unwrap();

        let manifest = load_audio_manifest("a-1", "ASMR Test", None, tmp.path()).unwrap();
        assert_eq!(manifest.tracks.len(), 2);
        assert_eq!(manifest.tracks[0].name, "01_intro");
        assert_eq!(manifest.tracks[0].subtitles.len(), 1);
        assert_eq!(manifest.tracks[0].subtitles[0].text, "欢迎收听");
        assert_eq!(manifest.tracks[1].name, "02_sleep");
        assert!(manifest.tracks[1].subtitles.is_empty());
    }

    #[test]
    fn test_extract_episode_label() {
        assert_eq!(
            extract_episode_label("Ming Dynasty in 1566.2007.S01E01.2160p.mkv", 0),
            "第 01 集"
        );
        assert_eq!(
            extract_episode_label("Show.S02E12.mkv", 11),
            "S02 · 第 12 集"
        );
        assert_eq!(extract_episode_label("大明王朝 第8集.mp4", 7), "第 08 集");
    }

    #[test]
    fn test_comic_cache_lru_eviction() {
        let mut cache = ComicCache::default();
        for i in 0..35 {
            cache.insert(format!("c{i}"), CachedComicSource::Folder(Vec::new()));
        }
        assert_eq!(cache.entries.len(), MAX_CACHED_COMICS);
        assert_eq!(cache.order.len(), MAX_CACHED_COMICS);
        assert!(!cache.entries.contains_key("c0"));
        assert!(cache.entries.contains_key("c34"));

        // 访问 c5 会刷新其新近度，再插入 1 本时淘汰的是 c6 而不是 c5
        assert!(cache.get("c5").is_some());
        cache.insert("c35".to_string(), CachedComicSource::Folder(Vec::new()));
        assert!(cache.entries.contains_key("c5"));
        assert!(!cache.entries.contains_key("c6"));

        cache.remove("c5");
        assert!(!cache.entries.contains_key("c5"));
        assert!(!cache.order.contains(&"c5".to_string()));
    }
}
