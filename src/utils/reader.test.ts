import { describe, expect, it } from 'vitest'
import {
  applyDialogueHighlight,
  comicPageUrl,
  computeNovelPercent,
  computeSpreadIndices,
  findActiveCueIndex,
  formatDuration,
  parseNovelProgress,
  stepPage,
} from './reader'

describe('reader utils', () => {
  it('builds comic custom protocol URLs', () => {
    expect(comicPageUrl('abc-123', 4)).toBe('http://comic.localhost/abc-123/4')
  })

  it('computes single and double spreads with RTL support', () => {
    expect(computeSpreadIndices(0, 10, 'double', false)).toEqual([0])
    expect(computeSpreadIndices(1, 10, 'double', false)).toEqual([1, 2])
    expect(computeSpreadIndices(1, 10, 'double', true)).toEqual([2, 1])
    expect(computeSpreadIndices(2, 10, 'double', true)).toEqual([2, 1])
    expect(computeSpreadIndices(9, 10, 'double', true)).toEqual([9])
    expect(computeSpreadIndices(3, 10, 'single', true)).toEqual([3])
  })

  it('steps pages cleanly across single and double modes', () => {
    expect(stepPage(0, 10, 1, 'double')).toBe(1)
    expect(stepPage(1, 10, 1, 'double')).toBe(3)
    expect(stepPage(3, 10, -1, 'double')).toBe(1)
    expect(stepPage(1, 10, -1, 'double')).toBe(0)
    expect(stepPage(9, 10, 1, 'single')).toBe(9)
  })

  it('finds active subtitle cue via binary search', () => {
    const cues = [
      { start_ms: 1000, end_ms: 3000, text: 'A' },
      { start_ms: 5000, end_ms: 8000, text: 'B' },
    ]
    expect(findActiveCueIndex(cues, 500)).toBe(-1)
    expect(findActiveCueIndex(cues, 1500)).toBe(0)
    expect(findActiveCueIndex(cues, 4000)).toBe(-1)
    expect(findActiveCueIndex(cues, 6500)).toBe(1)
  })

  it('formats durations cleanly', () => {
    expect(formatDuration(0)).toBe('00:00')
    expect(formatDuration(65)).toBe('01:05')
    expect(formatDuration(3661)).toBe('1:01:01')
  })

  it('parses novel progress and computes overall percentage', () => {
    expect(parseNovelProgress(null)).toBeNull()
    const parsed = parseNovelProgress(
      JSON.stringify({
        chapter: 2,
        total_chapters: 10,
        chapter_title: '第三章',
        scroll_ratio: 0.5,
        bookmarks: [],
      }),
    )
    expect(parsed).toEqual({
      chapter: 2,
      total_chapters: 10,
      chapter_title: '第三章',
      scroll_ratio: 0.5,
      bookmarks: [],
    })
    expect(computeNovelPercent(2, 10, 0.5)).toBe(25)
    expect(computeNovelPercent(9, 10, 1)).toBe(100)
  })

  it('highlights CJK dialogue quotes without corrupting HTML tags', () => {
    const html = '<p class="lead">他笑道：“你好，世界！”然后转身离开。</p>'
    const out = applyDialogueHighlight(html)
    expect(out).toBe(
      '<p class="lead">他笑道：<span class="ds-dialogue">“你好，世界！”</span>然后转身离开。</p>',
    )
  })
})
