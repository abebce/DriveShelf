import type {
  AudioProgress,
  ComicProgress,
  ComicReadMode,
  NovelProgress,
  SubtitleCue,
  VideoProgress,
} from '../types'

/**
 * 构建 Tauri 2 Windows 下自定义协议 `comic://` 的图片 URL。
 * Windows WebView2 会将自定义协议映射为 `http://<scheme>.localhost/<path>`。
 */
export function comicPageUrl(itemId: string, pageIndex: number): string {
  return `http://comic.localhost/${encodeURIComponent(itemId)}/${pageIndex}`
}

/**
 * 计算当前页需要渲染的页码索引（从左到右显示顺序）。
 * 双页 + RTL 时右侧是当前页、左侧是下一页。
 */
export function computeSpreadIndices(
  currentPage: number,
  totalPages: number,
  mode: ComicReadMode,
  rtl: boolean,
): number[] {
  if (totalPages <= 0) return []
  const clamped = Math.max(0, Math.min(currentPage, totalPages - 1))
  if (mode !== 'double') return [clamped]

  // 封面页（索引 0）单独居中显示，之后两两配对
  if (clamped === 0) return [0]
  const pairStart = clamped % 2 === 1 ? clamped : clamped - 1
  const next = pairStart + 1
  if (next >= totalPages) return [pairStart]
  return rtl ? [next, pairStart] : [pairStart, next]
}

export function stepPage(
  currentPage: number,
  totalPages: number,
  delta: 1 | -1,
  mode: ComicReadMode,
): number {
  if (totalPages <= 0) return 0
  const maxIdx = totalPages - 1
  if (mode !== 'double') {
    return Math.max(0, Math.min(currentPage + delta, maxIdx))
  }
  if (delta === 1) {
    if (currentPage === 0) return Math.min(1, maxIdx)
    const pairStart = currentPage % 2 === 1 ? currentPage : currentPage - 1
    return Math.min(pairStart + 2, maxIdx)
  } else {
    if (currentPage <= 1) return 0
    const pairStart = currentPage % 2 === 1 ? currentPage : currentPage - 1
    return Math.max(0, pairStart - 2)
  }
}

export function findActiveCueIndex(cues: SubtitleCue[], currentTimeMs: number): number {
  if (cues.length === 0) return -1
  let lo = 0
  let hi = cues.length - 1
  let candidate = -1
  while (lo <= hi) {
    const mid = (lo + hi) >> 1
    if (cues[mid].start_ms <= currentTimeMs) {
      candidate = mid
      lo = mid + 1
    } else {
      hi = mid - 1
    }
  }
  if (candidate >= 0 && currentTimeMs <= cues[candidate].end_ms) {
    return candidate
  }
  return -1
}

export function formatDuration(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return '00:00'
  const total = Math.floor(seconds)
  const h = Math.floor(total / 3600)
  const m = Math.floor((total % 3600) / 60)
  const s = total % 60
  const pad = (n: number) => String(n).padStart(2, '0')
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${pad(m)}:${pad(s)}`
}

export function parseComicProgress(raw: string | null): ComicProgress | null {
  if (!raw) return null
  try {
    const obj = JSON.parse(raw)
    if (typeof obj?.page === 'number' && typeof obj?.total === 'number') {
      return obj as ComicProgress
    }
    return null
  } catch {
    return null
  }
}

/**
 * 为手动合并的多卷漫画生成一个简洁的默认合集书名（去掉末尾卷号）。
 */
export function suggestCollectionTitle(titles: string[]): string {
  const first = (titles[0] ?? '').trim()
  if (!first) return '未命名合集'
  const cleaned = first
    .replace(/\s*(?:第\s*\d+(?:\.\d+)?\s*[卷话話册期部]|vol(?:ume)?\.?\s*\d+(?:\.\d+)?|ch(?:apter)?\.?\s*\d+(?:\.\d+)?|ep\.?\s*\d+|[\(（\[]\s*(?:vol\.?\s*)?\d+(?:\.\d+)?\s*[\)）\]]|\s+\d+(?:\.\d+)?)\s*$/i, '')
    .replace(/[\s\-_·:：]+$/, '')
    .trim()
  return cleaned || first
}

/**
 * 根据全局页码查找所属分卷索引（单卷返回 0）。
 */
export function findVolumeIndexForPage(
  volumes: ReadonlyArray<{ start_page: number; page_count: number }> | undefined,
  pageIndex: number,
): number {
  if (!volumes || volumes.length <= 1) return 0
  for (let i = 0; i < volumes.length; i++) {
    const v = volumes[i]
    if (pageIndex >= v.start_page && pageIndex < v.start_page + v.page_count) {
      return i
    }
  }
  return pageIndex >= (volumes[volumes.length - 1]?.start_page ?? 0)
    ? volumes.length - 1
    : 0
}

export function parseAudioProgress(raw: string | null): AudioProgress | null {
  if (!raw) return null
  try {
    const obj = JSON.parse(raw)
    if (typeof obj?.track === 'number' && typeof obj?.total === 'number') {
      return obj as AudioProgress
    }
    return null
  } catch {
    return null
  }
}

export function parseVideoProgress(raw: string | null): VideoProgress | null {
  if (!raw) return null
  try {
    const obj = JSON.parse(raw)
    if (typeof obj?.episode === 'number' && typeof obj?.total === 'number') {
      return obj as VideoProgress
    }
    return null
  } catch {
    return null
  }
}

export function parseNovelProgress(raw: string | null): NovelProgress | null {
  if (!raw) return null
  try {
    const obj = JSON.parse(raw)
    if (typeof obj?.chapter === 'number' && typeof obj?.total_chapters === 'number') {
      return {
        chapter: Math.max(0, Math.floor(obj.chapter)),
        total_chapters: Math.max(0, Math.floor(obj.total_chapters)),
        chapter_title: typeof obj.chapter_title === 'string' ? obj.chapter_title : undefined,
        scroll_ratio:
          typeof obj.scroll_ratio === 'number' && Number.isFinite(obj.scroll_ratio)
            ? Math.max(0, Math.min(1, obj.scroll_ratio))
            : 0,
        bookmarks: Array.isArray(obj.bookmarks) ? obj.bookmarks : [],
      }
    }
    return null
  } catch {
    return null
  }
}

/**
 * 计算整本书的总体阅读百分比（0..100）
 */
export function computeNovelPercent(
  chapterIndex: number,
  totalChapters: number,
  scrollRatio = 0,
): number {
  if (totalChapters <= 0) return 0
  const clampedChapter = Math.max(0, Math.min(chapterIndex, totalChapters - 1))
  const clampedRatio = Math.max(0, Math.min(1, Number.isFinite(scrollRatio) ? scrollRatio : 0))
  return Math.min(100, Math.round(((clampedChapter + clampedRatio) / totalChapters) * 100))
}

/**
 * 高亮中文/英文对话引号（灵感来自 Readest 的 dialogueHighlight 功能）
 * 仅对已经经过后端安全转义的纯文本/段落 HTML 生效，避免破坏 HTML 标签属性。
 */
export function applyDialogueHighlight(safeHtml: string): string {
  // 按 HTML 标签切分，只处理标签外的纯文本节点
  return safeHtml
    .split(/(<[^>]+>)/g)
    .map((segment) => {
      if (!segment || segment.startsWith('<')) return segment
      return segment.replace(
        /(“[^”\n]{1,300}”|「[^」\n]{1,300}」|『[^』\n]{1,300}』)/g,
        '<span class="ds-dialogue">$1</span>',
      )
    })
    .join('')
}
