use crate::models::{NovelChapterContent, NovelChapterInfo, NovelManifest, NovelSearchHit};
use crate::scanner::nat_cmp;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const NOVEL_EXTS: &[&str] = &["txt", "epub", "md", "markdown", "pdf"];
const TEXT_NOVEL_EXTS: &[&str] = &["txt", "md", "markdown"];

const MAX_CACHED_NOVELS: usize = 3;
const FALLBACK_PARAS_PER_CHAPTER: usize = 100;

static CJK_CHAPTER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"^(?:正文\s*)?(?:第\s*[零〇一二两兩三四五六七八九十百千万萬0-9]+\s*[章节回卷集部篇话話节節])(?:[\s：:·—\-\.、].*)?$",
    )
    .unwrap()
});

static CJK_SPECIAL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"^(?:序章|序言|序幕|楔子|引子|前言|内容简介|简介|尾声|后记|番外|外传|终章|最终章|大结局|完本感言)(?:[\s：:·—\-\.、].*)?$",
    )
    .unwrap()
});

static EN_CHAPTER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)^(?:chapter|part|volume|book)\s+(?:\d+|[ivxlcdm]+)(?:[\s:.\-—].*)?$",
    )
    .unwrap()
});

static EN_SPECIAL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:prologue|epilogue|preface|afterword)(?:[\s:.\-—].*)?$").unwrap()
});

static BRACKET_HEADING_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^【[^】]{1,40}】$").unwrap());

static DIVIDER_LINE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[\s\-_=*~·•—–─━═\*\#]{2,}$").unwrap());

static FILENAME_AUTHOR_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?:作者[:：\s]*|by\s+)([^\s【】\[\]()（）《》/\\]{1,24})").unwrap());

static SCRIPT_STYLE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?is)<(?:script|style|svg|iframe|object|noscript)\b[^>]*>.*?</(?:script|style|svg|iframe|object|noscript)>").unwrap()
});

static BODY_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?is)<body\b[^>]*>(.*?)</body>").unwrap());

static HTML_TAG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<([^>]+)>").unwrap());

static XML_ATTR_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"([A-Za-z0-9_:\-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());

#[derive(Debug, Clone)]
pub struct ParsedChapter {
    pub title: String,
    pub html: String,
    pub plain_text: String,
    pub char_count: usize,
}

#[derive(Debug, Clone)]
pub struct CachedNovel {
    pub item_id: String,
    pub title: String,
    pub author: Option<String>,
    pub format: String,
    pub abs_path: String,
    pub cover_abs: Option<String>,
    pub total_chars: usize,
    pub chapters: Vec<ParsedChapter>,
}

#[derive(Default)]
pub struct NovelCache {
    pub entries: HashMap<String, CachedNovel>,
    pub order: VecDeque<String>,
}

impl NovelCache {
    pub fn insert(&mut self, novel: CachedNovel) {
        let id = novel.item_id.clone();
        self.order.retain(|x| x != &id);
        self.order.push_back(id.clone());
        self.entries.insert(id, novel);
        while self.order.len() > MAX_CACHED_NOVELS {
            if let Some(evicted) = self.order.pop_front() {
                self.entries.remove(&evicted);
            }
        }
    }

    pub fn get(&self, item_id: &str) -> Option<&CachedNovel> {
        self.entries.get(item_id)
    }
}

pub fn is_novel_file(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|s| NOVEL_EXTS.contains(&s.to_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn extract_filename_author(name: &str) -> Option<String> {
    FILENAME_AUTHOR_RE
        .captures(name)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 智能编码识别并解码字节为 UTF-8 字符串：
/// 支持 UTF-8 BOM / UTF-16LE / UTF-16BE / UTF-8 / GB18030(兼容GBK/GB2312) / Big5 / Shift_JIS。
pub fn decode_text_bytes(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (cow, _, _) = encoding_rs::UTF_16LE.decode(&bytes[2..]);
        return cow.into_owned();
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let (cow, _, _) = encoding_rs::UTF_16BE.decode(&bytes[2..]);
        return cow.into_owned();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }

    // 采样前 64KB 评估 GB18030 / Big5 / Shift_JIS 解码质量
    let sample_len = bytes.len().min(65536);
    let sample = &bytes[..sample_len];
    let candidates = [
        encoding_rs::GB18030,
        encoding_rs::BIG5,
        encoding_rs::SHIFT_JIS,
    ];
    let mut best_enc = encoding_rs::GB18030;
    let mut best_score = i64::MIN;

    for enc in candidates {
        let (decoded, _, had_errors) = enc.decode(sample);
        let mut score: i64 = if had_errors { -200 } else { 100 };
        let mut repl_count = 0i64;
        let mut cjk_count = 0i64;
        let mut common_cn_punct = 0i64;
        for ch in decoded.chars() {
            if ch == '\u{FFFD}' {
                repl_count += 1;
            } else if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
                cjk_count += 1;
            } else if matches!(ch, '，' | '。' | '！' | '？' | '“' | '”' | '「' | '」' | '、' | '：') {
                common_cn_punct += 1;
            }
        }
        score += cjk_count * 2 + common_cn_punct * 5 - repl_count * 50;
        // 简体中文 TXT 环境默认轻微偏向 GB18030
        if std::ptr::eq(enc, encoding_rs::GB18030) {
            score += 40;
        }
        if score > best_score {
            best_score = score;
            best_enc = enc;
        }
    }

    let (cow, _, _) = best_enc.decode(bytes);
    cow.into_owned()
}

pub fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn is_primary_chapter_heading(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 64 {
        return false;
    }
    if DIVIDER_LINE_RE.is_match(trimmed) {
        return false;
    }
    CJK_CHAPTER_RE.is_match(trimmed)
        || CJK_SPECIAL_RE.is_match(trimmed)
        || EN_CHAPTER_RE.is_match(trimmed)
        || EN_SPECIAL_RE.is_match(trimmed)
}

fn render_plain_lines_to_html(lines: &[&str]) -> (String, String, usize) {
    let mut html = String::new();
    let mut plain = String::new();
    let mut chars = 0usize;

    for raw in lines {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            html.push_str("<p class=\"ds-blank\"></p>\n");
            continue;
        }
        if DIVIDER_LINE_RE.is_match(trimmed) {
            html.push_str("<hr class=\"ds-divider\" />\n");
            continue;
        }
        chars += trimmed.chars().count();
        if !plain.is_empty() {
            plain.push('\n');
        }
        plain.push_str(trimmed);
        html.push_str("<p>");
        html.push_str(&html_escape(trimmed));
        html.push_str("</p>\n");
    }

    (html, plain, chars)
}

/// 智能切分 TXT 章节（参考 Readest）：
/// - 支持中文章节（第X章/节/回/卷/篇/话）、序章/楔子/番外/尾声、英文 Chapter/Prologue
/// - 若无常规章节头但存在多个 `【标题】` 行，则启用方括号标题切分
/// - 合并孤立分隔符，避免污染目录
/// - 完全无章节头时按每 100 非空段自动分节，保证大文件秒开不卡顿
pub fn parse_txt_chapters(raw_text: &str) -> Vec<ParsedChapter> {
    let normalized = raw_text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.lines().collect();

    let mut heading_indices: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| if is_primary_chapter_heading(l) { Some(i) } else { None })
        .collect();

    if heading_indices.is_empty() {
        let bracket_hits: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                let t = l.trim();
                if BRACKET_HEADING_RE.is_match(t) {
                    Some(i)
                } else {
                    None
                }
            })
            .collect();
        if bracket_hits.len() >= 3 {
            heading_indices = bracket_hits;
        }
    }

    let mut chapters: Vec<ParsedChapter> = Vec::new();

    if !heading_indices.is_empty() {
        // 首章之前的序言/前言文本
        let first_idx = heading_indices[0];
        if first_idx > 0 {
            let (html, plain, count) = render_plain_lines_to_html(&lines[..first_idx]);
            if count >= 20 {
                chapters.push(ParsedChapter {
                    title: "序言 / 开头".to_string(),
                    html,
                    plain_text: plain,
                    char_count: count,
                });
            }
        }

        for (pos, &start_idx) in heading_indices.iter().enumerate() {
            let end_idx = heading_indices.get(pos + 1).copied().unwrap_or(lines.len());
            let title = lines[start_idx].trim().to_string();
            let body = if start_idx + 1 < end_idx {
                &lines[start_idx + 1..end_idx]
            } else {
                &[]
            };
            let (html, plain, count) = render_plain_lines_to_html(body);
            // 若章节完全无正文且下一章紧邻（例如“第一卷”紧跟“第一章”），保留为简洁章节或合并
            if count == 0 && pos + 1 < heading_indices.len() && chapters.last().is_some() {
                // 仅当不是明显卷标题时跳过空分隔；卷标题保留在目录中便于定位
                if !title.contains('卷') && !title.contains('部') && !title.to_lowercase().contains("volume") {
                    continue;
                }
            }
            chapters.push(ParsedChapter {
                title,
                html,
                plain_text: plain,
                char_count: count,
            });
        }
    }

    // 兜底：完全无章节标题时，按约 100 非空段落自动分节
    if chapters.is_empty() {
        let mut cur_lines: Vec<&str> = Vec::new();
        let mut non_empty_count = 0usize;
        let mut section_no = 1usize;

        for &line in &lines {
            cur_lines.push(line);
            if !line.trim().is_empty() {
                non_empty_count += 1;
            }
            if non_empty_count >= FALLBACK_PARAS_PER_CHAPTER {
                let (html, plain, count) = render_plain_lines_to_html(&cur_lines);
                chapters.push(ParsedChapter {
                    title: format!("第 {section_no} 节"),
                    html,
                    plain_text: plain,
                    char_count: count,
                });
                cur_lines.clear();
                non_empty_count = 0;
                section_no += 1;
            }
        }
        if !cur_lines.is_empty() {
            let (html, plain, count) = render_plain_lines_to_html(&cur_lines);
            if count > 0 || chapters.is_empty() {
                let title = if chapters.is_empty() {
                    "正文".to_string()
                } else {
                    format!("第 {section_no} 节")
                };
                chapters.push(ParsedChapter {
                    title,
                    html,
                    plain_text: plain,
                    char_count: count,
                });
            }
        }
    }

    chapters
}

fn format_md_inline(text: &str) -> String {
    let escaped = html_escape(text);
    static CODE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"`([^`]+)`").unwrap());
    static BOLD_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\*\*([^*]+)\*\*").unwrap());
    static ITALIC_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\*([^*]+)\*").unwrap());

    let s = CODE_RE.replace_all(&escaped, "<code>$1</code>");
    let s = BOLD_RE.replace_all(&s, "<strong>$1</strong>");
    let s = ITALIC_RE.replace_all(&s, "<em>$1</em>");
    s.into_owned()
}

fn render_markdown_lines(lines: &[&str]) -> (String, String, usize) {
    let mut html = String::new();
    let mut plain = String::new();
    let mut chars = 0usize;
    let mut in_code_block = false;
    let mut code_buf = String::new();

    for raw in lines {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") {
            if in_code_block {
                html.push_str("<pre><code>");
                html.push_str(&html_escape(&code_buf));
                html.push_str("</code></pre>\n");
                code_buf.clear();
                in_code_block = false;
            } else {
                in_code_block = true;
            }
            continue;
        }
        if in_code_block {
            code_buf.push_str(raw);
            code_buf.push('\n');
            continue;
        }
        if trimmed.is_empty() {
            html.push_str("<p class=\"ds-blank\"></p>\n");
            continue;
        }
        if DIVIDER_LINE_RE.is_match(trimmed) {
            html.push_str("<hr class=\"ds-divider\" />\n");
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("### ") {
            chars += rest.chars().count();
            plain.push_str(rest);
            plain.push('\n');
            html.push_str(&format!("<h3>{}</h3>\n", format_md_inline(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            chars += rest.chars().count();
            plain.push_str(rest);
            plain.push('\n');
            html.push_str(&format!("<h2>{}</h2>\n", format_md_inline(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            chars += rest.chars().count();
            plain.push_str(rest);
            plain.push('\n');
            html.push_str(&format!("<h1>{}</h1>\n", format_md_inline(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            chars += rest.chars().count();
            plain.push_str(rest);
            plain.push('\n');
            html.push_str(&format!("<blockquote>{}</blockquote>\n", format_md_inline(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            chars += rest.chars().count();
            plain.push_str(rest);
            plain.push('\n');
            html.push_str(&format!("<p class=\"ds-list-item\">• {}</p>\n", format_md_inline(rest)));
        } else {
            chars += trimmed.chars().count();
            plain.push_str(trimmed);
            plain.push('\n');
            html.push_str(&format!("<p>{}</p>\n", format_md_inline(trimmed)));
        }
    }

    if in_code_block && !code_buf.is_empty() {
        html.push_str("<pre><code>");
        html.push_str(&html_escape(&code_buf));
        html.push_str("</code></pre>\n");
    }

    (html, plain.trim_end().to_string(), chars)
}

pub fn parse_markdown_chapters(raw_text: &str, fallback_title: &str) -> Vec<ParsedChapter> {
    let normalized = raw_text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.lines().collect();

    let mut heading_indices: Vec<usize> = Vec::new();
    let mut in_code = false;
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if !in_code && (t.starts_with("# ") || t.starts_with("## ")) {
            heading_indices.push(i);
        }
    }

    if heading_indices.len() < 2 {
        let (html, plain, count) = render_markdown_lines(&lines);
        return vec![ParsedChapter {
            title: fallback_title.to_string(),
            html,
            plain_text: plain,
            char_count: count,
        }];
    }

    let mut chapters = Vec::new();
    if heading_indices[0] > 0 {
        let (html, plain, count) = render_markdown_lines(&lines[..heading_indices[0]]);
        if count >= 10 {
            chapters.push(ParsedChapter {
                title: "前言".to_string(),
                html,
                plain_text: plain,
                char_count: count,
            });
        }
    }

    for (pos, &start_idx) in heading_indices.iter().enumerate() {
        let end_idx = heading_indices.get(pos + 1).copied().unwrap_or(lines.len());
        let title = lines[start_idx]
            .trim()
            .trim_start_matches('#')
            .trim()
            .to_string();
        let body = if start_idx + 1 < end_idx {
            &lines[start_idx + 1..end_idx]
        } else {
            &[]
        };
        let (html, plain, count) = render_markdown_lines(body);
        chapters.push(ParsedChapter {
            title: if title.is_empty() {
                format!("第 {} 节", pos + 1)
            } else {
                title
            },
            html,
            plain_text: plain,
            char_count: count,
        });
    }

    chapters
}

fn decode_html_entities(input: &str) -> String {
    static NUM_ENTITY_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"&#(?:x([0-9a-fA-F]+)|(\d+));").unwrap());
    let replaced = NUM_ENTITY_RE.replace_all(input, |caps: &regex::Captures| {
        let code = if let Some(hex) = caps.get(1) {
            u32::from_str_radix(hex.as_str(), 16).ok()
        } else if let Some(dec) = caps.get(2) {
            dec.as_str().parse::<u32>().ok()
        } else {
            None
        };
        code.and_then(char::from_u32)
            .map(|c| c.to_string())
            .unwrap_or_default()
    });
    replaced
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn strip_tags_to_text(html: &str) -> String {
    let cleaned = SCRIPT_STYLE_RE.replace_all(html, "");
    let plain = HTML_TAG_RE.replace_all(&cleaned, " ");
    let decoded = decode_html_entities(&plain);
    decoded
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// 将 EPUB XHTML 清洗为安全、结构化的阅读 HTML（彻底剔除 script/style/事件属性）
pub fn sanitize_epub_xhtml(xhtml: &str) -> (String, String, usize, Option<String>) {
    let body = BODY_RE
        .captures(xhtml)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
        .unwrap_or(xhtml);

    let without_scripts = SCRIPT_STYLE_RE.replace_all(body, "");

    // 提取第一个 h1/h2/h3 作为备用章节标题
    static HEADING_TEXT_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?is)<h[1-3]\b[^>]*>(.*?)</h[1-3]>").unwrap());
    let heading_title = HEADING_TEXT_RE
        .captures(&without_scripts)
        .and_then(|c| c.get(1))
        .map(|m| strip_tags_to_text(m.as_str()))
        .filter(|s| !s.is_empty() && s.chars().count() <= 80);

    // 将块级闭合/自闭合标签转为换行标记，保留安全行内标签
    static BLOCK_BREAK_RE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"(?is)</?(?:p|div|h1|h2|h3|h4|h5|h6|blockquote|li|tr|section|article|header|footer|pre)\b[^>]*>")
            .unwrap()
    });
    static BR_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<br\s*/?>").unwrap());
    static HR_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<hr\s*/?>").unwrap());

    let mut work = HR_RE.replace_all(&without_scripts, "\n@@HR@@\n").into_owned();
    work = BR_RE.replace_all(&work, "\n").into_owned();
    work = BLOCK_BREAK_RE.replace_all(&work, "\n").into_owned();
    work = HTML_TAG_RE.replace_all(&work, "").into_owned();
    let decoded = decode_html_entities(&work);

    let mut html = String::new();
    let mut plain = String::new();
    let mut chars = 0usize;

    for raw in decoded.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "@@HR@@" || DIVIDER_LINE_RE.is_match(trimmed) {
            html.push_str("<hr class=\"ds-divider\" />\n");
            continue;
        }
        chars += trimmed.chars().count();
        if !plain.is_empty() {
            plain.push('\n');
        }
        plain.push_str(trimmed);
        html.push_str("<p>");
        html.push_str(&html_escape(trimmed));
        html.push_str("</p>\n");
    }

    (html, plain, chars, heading_title)
}

fn parse_xml_attrs(tag_body: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for cap in XML_ATTR_RE.captures_iter(tag_body) {
        let key = cap[1].to_lowercase();
        let val = cap
            .get(2)
            .or_else(|| cap.get(3))
            .map(|m| decode_html_entities(m.as_str()))
            .unwrap_or_default();
        map.insert(key, val);
    }
    map
}

fn join_zip_rel(base_dir: &str, href: &str) -> String {
    let clean_href = href.split('#').next().unwrap_or(href);
    let decoded = percent_decode_basic(clean_href);
    let combined = if base_dir.is_empty() {
        decoded
    } else {
        format!("{base_dir}/{decoded}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in combined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn percent_decode_basic(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn read_zip_text(archive: &mut zip::ZipArchive<File>, entry_path: &str) -> Option<String> {
    let mut entry = archive.by_name(entry_path).ok()?;
    let mut buf = Vec::new();
    entry.read_to_end(&mut buf).ok()?;
    Some(decode_text_bytes(&buf))
}

fn read_zip_bytes(archive: &mut zip::ZipArchive<File>, entry_path: &str) -> Option<Vec<u8>> {
    let mut entry = archive.by_name(entry_path).ok()?;
    let mut buf = Vec::new();
    entry.read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn find_opf_path(archive: &mut zip::ZipArchive<File>) -> Option<String> {
    if let Some(container) = read_zip_text(archive, "META-INF/container.xml") {
        static ROOTFILE_RE: Lazy<Regex> =
            Lazy::new(|| Regex::new(r#"(?is)<rootfile\b([^>]+)>"#).unwrap());
        if let Some(cap) = ROOTFILE_RE.captures(&container) {
            let attrs = parse_xml_attrs(&cap[1]);
            if let Some(fp) = attrs.get("full-path") {
                return Some(fp.trim_start_matches('/').to_string());
            }
        }
    }
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            let name = entry.name().to_string();
            if name.to_lowercase().ends_with(".opf") {
                return Some(name);
            }
        }
    }
    None
}

struct OpfParsed {
    base_dir: String,
    title: Option<String>,
    author: Option<String>,
    manifest: HashMap<String, (String, String, String)>, // id -> (href, media_type, properties)
    spine_ids: Vec<String>,
    cover_href: Option<String>,
    ncx_href: Option<String>,
    nav_href: Option<String>,
}

fn parse_opf(opf_path: &str, opf_xml: &str) -> OpfParsed {
    let base_dir = opf_path
        .rsplit_once('/')
        .map(|(d, _)| d.to_string())
        .unwrap_or_default();

    static DC_TITLE_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?is)<dc:title\b[^>]*>(.*?)</dc:title>").unwrap());
    static DC_CREATOR_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?is)<dc:creator\b[^>]*>(.*?)</dc:creator>").unwrap());
    static ITEM_TAG_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?is)<item\b([^>]+)/?>").unwrap());
    static ITEMREF_TAG_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?is)<itemref\b([^>]+)/?>").unwrap());
    static META_TAG_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?is)<meta\b([^>]+)/?>").unwrap());

    let title = DC_TITLE_RE
        .captures(opf_xml)
        .and_then(|c| c.get(1))
        .map(|m| strip_tags_to_text(m.as_str()))
        .filter(|s| !s.is_empty());

    let author = DC_CREATOR_RE
        .captures(opf_xml)
        .and_then(|c| c.get(1))
        .map(|m| strip_tags_to_text(m.as_str()))
        .filter(|s| !s.is_empty());

    let mut manifest = HashMap::new();
    let mut cover_href: Option<String> = None;
    let mut ncx_href: Option<String> = None;
    let mut nav_href: Option<String> = None;

    for cap in ITEM_TAG_RE.captures_iter(opf_xml) {
        let attrs = parse_xml_attrs(&cap[1]);
        let Some(id) = attrs.get("id").cloned() else {
            continue;
        };
        let Some(href) = attrs.get("href").cloned() else {
            continue;
        };
        let media_type = attrs.get("media-type").cloned().unwrap_or_default();
        let props = attrs.get("properties").cloned().unwrap_or_default();

        if props.split_whitespace().any(|p| p == "cover-image") {
            cover_href = Some(href.clone());
        }
        if props.split_whitespace().any(|p| p == "nav") {
            nav_href = Some(href.clone());
        }
        if media_type.eq_ignore_ascii_case("application/x-dtbncx+xml")
            || href.to_lowercase().ends_with(".ncx")
        {
            ncx_href = Some(href.clone());
        }
        manifest.insert(id, (href, media_type, props));
    }

    if cover_href.is_none() {
        for cap in META_TAG_RE.captures_iter(opf_xml) {
            let attrs = parse_xml_attrs(&cap[1]);
            if attrs.get("name").map(|s| s.eq_ignore_ascii_case("cover")).unwrap_or(false) {
                if let Some(cid) = attrs.get("content") {
                    if let Some((href, mt, _)) = manifest.get(cid) {
                        if mt.starts_with("image/") {
                            cover_href = Some(href.clone());
                            break;
                        }
                    }
                }
            }
        }
    }

    if cover_href.is_none() {
        for (id, (href, mt, _)) in &manifest {
            if mt.starts_with("image/")
                && (id.to_lowercase().contains("cover") || href.to_lowercase().contains("cover"))
            {
                cover_href = Some(href.clone());
                break;
            }
        }
    }

    let mut spine_ids = Vec::new();
    for cap in ITEMREF_TAG_RE.captures_iter(opf_xml) {
        let attrs = parse_xml_attrs(&cap[1]);
        if let Some(idref) = attrs.get("idref") {
            spine_ids.push(idref.clone());
        }
    }

    OpfParsed {
        base_dir,
        title,
        author,
        manifest,
        spine_ids,
        cover_href,
        ncx_href,
        nav_href,
    }
}

fn parse_ncx_titles(ncx_xml: &str, base_dir: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    static NAVPOINT_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?is)<navPoint\b[^>]*>.*?<text>(.*?)</text>.*?<content\b([^>]+)/?>").unwrap());
    for cap in NAVPOINT_RE.captures_iter(ncx_xml) {
        let label = strip_tags_to_text(&cap[1]);
        let attrs = parse_xml_attrs(&cap[2]);
        if let Some(src) = attrs.get("src") {
            let full = join_zip_rel(base_dir, src);
            if !label.is_empty() {
                map.entry(full).or_insert(label);
            }
        }
    }
    map
}

fn parse_nav_titles(nav_xhtml: &str, nav_dir: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    static LINK_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r#"(?is)<a\b([^>]*)>(.*?)</a>"#).unwrap());
    for cap in LINK_RE.captures_iter(nav_xhtml) {
        let attrs = parse_xml_attrs(&cap[1]);
        let label = strip_tags_to_text(&cap[2]);
        if let Some(href) = attrs.get("href") {
            let full = join_zip_rel(nav_dir, href);
            if !label.is_empty() {
                map.entry(full).or_insert(label);
            }
        }
    }
    map
}

/// 从 EPUB 提取封面原图字节（供 scanner 自动生成封面缓存）
pub fn extract_epub_cover(epub_path: &Path) -> Option<Vec<u8>> {
    let file = File::open(epub_path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let opf_path = find_opf_path(&mut archive)?;
    let opf_xml = read_zip_text(&mut archive, &opf_path)?;
    let opf = parse_opf(&opf_path, &opf_xml);
    let cover_href = opf.cover_href?;
    let cover_zip_path = join_zip_rel(&opf.base_dir, &cover_href);
    read_zip_bytes(&mut archive, &cover_zip_path)
}

/// 从 EPUB 提取作者名（供 scanner 自动写入 `circle:<作者>` 标签）
pub fn extract_epub_author(epub_path: &Path) -> Option<String> {
    let file = File::open(epub_path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let opf_path = find_opf_path(&mut archive)?;
    let opf_xml = read_zip_text(&mut archive, &opf_path)?;
    let opf = parse_opf(&opf_path, &opf_xml);
    opf.author
}

pub fn parse_epub_book(
    epub_path: &Path,
) -> Result<(Option<String>, Option<String>, Vec<ParsedChapter>), String> {
    let file = File::open(epub_path).map_err(|e| format!("打开 EPUB 失败: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("解析 EPUB 压缩包失败: {e}"))?;
    let opf_path =
        find_opf_path(&mut archive).ok_or_else(|| "EPUB 缺少 OPF 目录清单文件".to_string())?;
    let opf_xml = read_zip_text(&mut archive, &opf_path)
        .ok_or_else(|| "无法读取 EPUB OPF 文件".to_string())?;
    let opf = parse_opf(&opf_path, &opf_xml);

    let mut toc_map: HashMap<String, String> = HashMap::new();
    if let Some(ncx) = &opf.ncx_href {
        let ncx_path = join_zip_rel(&opf.base_dir, ncx);
        let ncx_dir = ncx_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        if let Some(xml) = read_zip_text(&mut archive, &ncx_path) {
            toc_map.extend(parse_ncx_titles(&xml, ncx_dir));
        }
    }
    if toc_map.is_empty() {
        if let Some(nav) = &opf.nav_href {
            let nav_path = join_zip_rel(&opf.base_dir, nav);
            let nav_dir = nav_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            if let Some(xhtml) = read_zip_text(&mut archive, &nav_path) {
                toc_map.extend(parse_nav_titles(&xhtml, nav_dir));
            }
        }
    }

    let mut chapters = Vec::new();
    for (idx, idref) in opf.spine_ids.iter().enumerate() {
        let Some((href, media_type, _)) = opf.manifest.get(idref) else {
            continue;
        };
        if !media_type.is_empty()
            && !media_type.contains("html")
            && !media_type.contains("xml")
        {
            continue;
        }
        let zip_path = join_zip_rel(&opf.base_dir, href);
        let Some(xhtml) = read_zip_text(&mut archive, &zip_path) else {
            continue;
        };
        let (html, plain, char_count, heading_title) = sanitize_epub_xhtml(&xhtml);
        if char_count == 0 {
            continue;
        }
        let title = toc_map
            .get(&zip_path)
            .cloned()
            .or(heading_title)
            .unwrap_or_else(|| format!("第 {} 章", idx + 1));
        chapters.push(ParsedChapter {
            title,
            html,
            plain_text: plain,
            char_count,
        });
    }

    if chapters.is_empty() {
        return Err("未能从该 EPUB 中提取到可读正文内容".to_string());
    }

    Ok((opf.title, opf.author, chapters))
}

fn find_folder_novel_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.is_file() && is_novel_file(&p) {
                files.push(p);
            }
        }
    }
    files.sort_by(|a, b| {
        let na = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let nb = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
        nat_cmp(na, nb)
    });
    files
}

fn ext_lower(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase()
}

fn parse_novel_from_path(
    item_id: &str,
    item_title: &str,
    cover_abs: Option<String>,
    abs_path: &Path,
) -> Result<CachedNovel, String> {
    if !abs_path.exists() {
        return Err(format!("小说文件或目录不存在: {}", abs_path.display()));
    }

    // 文件夹模式：若仅包含单个小说文件则直接按该文件打开；若包含多个 txt/md 文件则按分章目录打开
    if abs_path.is_dir() {
        let files = find_folder_novel_files(abs_path);
        if files.is_empty() {
            return Err("该文件夹中未找到可阅读的文档（支持 TXT / EPUB / MD / PDF）".to_string());
        }
        if files.len() == 1 {
            return parse_novel_from_path(item_id, item_title, cover_abs, &files[0]);
        }
        let text_files: Vec<PathBuf> = files
            .iter()
            .filter(|f| TEXT_NOVEL_EXTS.contains(&ext_lower(f).as_str()))
            .cloned()
            .collect();
        if !text_files.is_empty() {
            let mut chapters = Vec::new();
            for f in text_files {
                let bytes = fs::read(&f).map_err(|e| format!("读取章节文件失败: {e}"))?;
                let text = decode_text_bytes(&bytes);
                let title = f
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("章节")
                    .to_string();
                let ext = ext_lower(&f);
                let (html, plain, count) = if ext == "md" || ext == "markdown" {
                    let norm = text.replace("\r\n", "\n").replace('\r', "\n");
                    let lines: Vec<&str> = norm.lines().collect();
                    render_markdown_lines(&lines)
                } else {
                    let norm = text.replace("\r\n", "\n").replace('\r', "\n");
                    let lines: Vec<&str> = norm.lines().collect();
                    render_plain_lines_to_html(&lines)
                };
                chapters.push(ParsedChapter {
                    title,
                    html,
                    plain_text: plain,
                    char_count: count,
                });
            }
            let total_chars = chapters.iter().map(|c| c.char_count).sum();
            return Ok(CachedNovel {
                item_id: item_id.to_string(),
                title: item_title.to_string(),
                author: extract_filename_author(item_title),
                format: "folder".to_string(),
                abs_path: abs_path.to_string_lossy().into_owned(),
                cover_abs,
                total_chars,
                chapters,
            });
        }
        return parse_novel_from_path(item_id, item_title, cover_abs, &files[0]);
    }

    let ext = ext_lower(abs_path);
    match ext.as_str() {
        "txt" => {
            let bytes = fs::read(abs_path).map_err(|e| format!("读取 TXT 失败: {e}"))?;
            let text = decode_text_bytes(&bytes);
            let chapters = parse_txt_chapters(&text);
            let total_chars = chapters.iter().map(|c| c.char_count).sum();
            let fname = abs_path.file_stem().and_then(|s| s.to_str()).unwrap_or(item_title);
            Ok(CachedNovel {
                item_id: item_id.to_string(),
                title: item_title.to_string(),
                author: extract_filename_author(fname),
                format: "txt".to_string(),
                abs_path: abs_path.to_string_lossy().into_owned(),
                cover_abs,
                total_chars,
                chapters,
            })
        }
        "md" | "markdown" => {
            let bytes = fs::read(abs_path).map_err(|e| format!("读取 Markdown 失败: {e}"))?;
            let text = decode_text_bytes(&bytes);
            let chapters = parse_markdown_chapters(&text, item_title);
            let total_chars = chapters.iter().map(|c| c.char_count).sum();
            Ok(CachedNovel {
                item_id: item_id.to_string(),
                title: item_title.to_string(),
                author: extract_filename_author(item_title),
                format: "md".to_string(),
                abs_path: abs_path.to_string_lossy().into_owned(),
                cover_abs,
                total_chars,
                chapters,
            })
        }
        "epub" => {
            let (epub_title, author, chapters) = parse_epub_book(abs_path)?;
            let total_chars = chapters.iter().map(|c| c.char_count).sum();
            Ok(CachedNovel {
                item_id: item_id.to_string(),
                title: if item_title.trim().is_empty() {
                    epub_title.unwrap_or_else(|| "未命名书籍".to_string())
                } else {
                    item_title.to_string()
                },
                author,
                format: "epub".to_string(),
                abs_path: abs_path.to_string_lossy().into_owned(),
                cover_abs,
                total_chars,
                chapters,
            })
        }
        "pdf" => Ok(CachedNovel {
            item_id: item_id.to_string(),
            title: item_title.to_string(),
            author: extract_filename_author(item_title),
            format: "pdf".to_string(),
            abs_path: abs_path.to_string_lossy().into_owned(),
            cover_abs,
            total_chars: 0,
            chapters: Vec::new(),
        }),
        _ => Err(format!("暂不支持的小说格式: .{ext}")),
    }
}

pub fn load_novel_manifest(
    item_id: &str,
    title: &str,
    cover_abs: Option<String>,
    abs_path: &Path,
    cache: &mut NovelCache,
) -> Result<NovelManifest, String> {
    let parsed = parse_novel_from_path(item_id, title, cover_abs, abs_path)?;
    let manifest = NovelManifest {
        item_id: parsed.item_id.clone(),
        title: parsed.title.clone(),
        author: parsed.author.clone(),
        format: parsed.format.clone(),
        abs_path: parsed.abs_path.clone(),
        cover_abs: parsed.cover_abs.clone(),
        total_chars: parsed.total_chars,
        chapters: parsed
            .chapters
            .iter()
            .enumerate()
            .map(|(i, c)| NovelChapterInfo {
                index: i,
                title: c.title.clone(),
                char_count: c.char_count,
            })
            .collect(),
    };
    cache.insert(parsed);
    Ok(manifest)
}

pub fn get_novel_chapter(
    novel: &CachedNovel,
    chapter_index: usize,
) -> Result<NovelChapterContent, String> {
    let ch = novel
        .chapters
        .get(chapter_index)
        .ok_or_else(|| format!("章节索引越界: {chapter_index}"))?;
    Ok(NovelChapterContent {
        index: chapter_index,
        title: ch.title.clone(),
        html: ch.html.clone(),
        char_count: ch.char_count,
    })
}

pub fn search_novel_text(
    novel: &CachedNovel,
    query: &str,
    max_results: usize,
) -> Vec<NovelSearchHit> {
    let kw = query.trim();
    if kw.is_empty() {
        return Vec::new();
    }
    let kw_lower = kw.to_lowercase();
    let limit = max_results.clamp(1, 200);
    let mut hits = Vec::new();

    for (ch_idx, ch) in novel.chapters.iter().enumerate() {
        let lower = ch.plain_text.to_lowercase();
        let mut search_from = 0usize;
        while let Some(rel_pos) = lower[search_from..].find(&kw_lower) {
            let byte_pos = search_from + rel_pos;
            // 按字符数构建前后文摘要，避免截断 UTF-8 多字节字符
            let char_idx = lower[..byte_pos].chars().count();
            let kw_chars = kw.chars().count();
            let all_chars: Vec<char> = ch.plain_text.chars().collect();
            let start = char_idx.saturating_sub(24);
            let end = (char_idx + kw_chars + 36).min(all_chars.len());
            let mut snippet = String::new();
            if start > 0 {
                snippet.push('…');
            }
            for &c in &all_chars[start..end] {
                snippet.push(if c == '\n' { ' ' } else { c });
            }
            if end < all_chars.len() {
                snippet.push('…');
            }
            hits.push(NovelSearchHit {
                chapter_index: ch_idx,
                chapter_title: ch.title.clone(),
                snippet,
                char_offset: char_idx,
            });
            if hits.len() >= limit {
                return hits;
            }
            search_from = byte_pos + kw_lower.len().max(1);
            if search_from >= lower.len() {
                break;
            }
        }
    }

    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;

    #[test]
    fn decodes_utf8_gbk_and_utf16() {
        let sample = "第一章 风起青萍之末\n这是一个测试段落，包含中文标点。";
        assert_eq!(decode_text_bytes(sample.as_bytes()), sample);

        let (gbk_bytes, _, _) = encoding_rs::GB18030.encode(sample);
        assert_eq!(decode_text_bytes(&gbk_bytes), sample);

        let mut utf16le = vec![0xFF, 0xFE];
        for u in sample.encode_utf16() {
            utf16le.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(decode_text_bytes(&utf16le), sample);
    }

    #[test]
    fn splits_chinese_txt_chapters_cleanly() {
        let txt = "这是一段写在正文之前的简介文字，长度超过二十个字符以便被识别为序言。\n\n\
                   第一章 初入江湖\n\
                   少年背着木剑走出山村。\n\
                   ---\n\
                   天色渐晚。\n\n\
                   第二章 客栈风波\n\
                   小二端来一壶老酒。\n\n\
                   番外 十年之后\n\
                   江湖依旧。";
        let chapters = parse_txt_chapters(txt);
        assert_eq!(chapters.len(), 4);
        assert_eq!(chapters[0].title, "序言 / 开头");
        assert_eq!(chapters[1].title, "第一章 初入江湖");
        assert!(chapters[1].html.contains("<hr class=\"ds-divider\" />"));
        assert_eq!(chapters[2].title, "第二章 客栈风波");
        assert_eq!(chapters[3].title, "番外 十年之后");
    }

    #[test]
    fn falls_back_to_virtual_chunks_when_no_headings() {
        let mut txt = String::new();
        for i in 0..230 {
            txt.push_str(&format!("这是第 {i} 行普通正文内容。\n"));
        }
        let chapters = parse_txt_chapters(&txt);
        assert_eq!(chapters.len(), 3);
        assert_eq!(chapters[0].title, "第 1 节");
        assert_eq!(chapters[2].title, "第 3 节");
    }

    #[test]
    fn parses_epub_chapters_cover_and_search() {
        let dir = tempdir().unwrap();
        let epub_path = dir.path().join("demo.epub");
        let file = File::create(&epub_path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opt = zip::write::SimpleFileOptions::default();

        zip.start_file("META-INF/container.xml", opt).unwrap();
        zip.write_all(
            br#"<?xml version="1.0"?>
            <container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
              <rootfiles>
                <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
              </rootfiles>
            </container>"#,
        )
        .unwrap();

        zip.start_file("OEBPS/content.opf", opt).unwrap();
        zip.write_all(
            r#"<?xml version="1.0" encoding="utf-8"?>
            <package xmlns="http://www.idpf.org/2007/opf" version="3.0">
              <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
                <dc:title>测试小说</dc:title>
                <dc:creator>测试作者</dc:creator>
              </metadata>
              <manifest>
                <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
                <item id="cover" href="images/cover.png" media-type="image/png" properties="cover-image"/>
                <item id="ch1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/>
              </manifest>
              <spine toc="ncx">
                <itemref idref="ch1"/>
              </spine>
            </package>"#
                .as_bytes(),
        )
        .unwrap();

        zip.start_file("OEBPS/toc.ncx", opt).unwrap();
        zip.write_all(
            r#"<ncx><navMap><navPoint id="n1"><navLabel><text>第一回 启程</text></navLabel><content src="text/ch1.xhtml"/></navPoint></navMap></ncx>"#
                .as_bytes(),
        )
        .unwrap();

        zip.start_file("OEBPS/images/cover.png", opt).unwrap();
        zip.write_all(&[0x89, b'P', b'N', b'G']).unwrap();

        zip.start_file("OEBPS/text/ch1.xhtml", opt).unwrap();
        zip.write_all(
            r#"<html><body><script>alert(1)</script><h1>第一回 启程</h1><p>星辰大海的冒险开始了。</p></body></html>"#
                .as_bytes(),
        )
        .unwrap();

        zip.finish().unwrap();

        assert_eq!(extract_epub_cover(&epub_path), Some(vec![0x89, b'P', b'N', b'G']));
        assert_eq!(extract_epub_author(&epub_path).as_deref(), Some("测试作者"));

        let mut cache = NovelCache::default();
        let manifest = load_novel_manifest("n1", "", None, &epub_path, &mut cache).unwrap();
        assert_eq!(manifest.title, "测试小说");
        assert_eq!(manifest.author.as_deref(), Some("测试作者"));
        assert_eq!(manifest.chapters.len(), 1);
        assert_eq!(manifest.chapters[0].title, "第一回 启程");

        let cached = cache.get("n1").unwrap();
        let ch0 = get_novel_chapter(cached, 0).unwrap();
        assert!(!ch0.html.contains("alert(1)"));
        assert!(ch0.html.contains("星辰大海"));

        let hits = search_novel_text(cached, "星辰大海", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].chapter_index, 0);
    }
}
