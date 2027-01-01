import { describe, expect, it } from 'vitest'
import {
  displayTagFilter,
  formatBytes,
  formatLastPlayed,
  formatPlayTime,
  formatTag,
  getTagCategoriesForMedia,
  groupItemsByCircle,
  normalizeNamespace,
  parseTagsInput,
  reorderWithinList,
  TAG_CATEGORIES,
} from './format'

describe('format utils', () => {
  it('formats byte sizes cleanly', () => {
    expect(formatBytes(0)).toBe('0 B')
    expect(formatBytes(1024)).toBe('1.0 KB')
    expect(formatBytes(1024 * 1024 * 52)).toBe('52 MB')
    expect(formatBytes(1024 ** 4 * 14)).toBe('14 TB')
  })

  it('formats play time cleanly', () => {
    expect(formatPlayTime(0)).toBeNull()
    expect(formatPlayTime(35)).toBe('< 1 分钟')
    expect(formatPlayTime(780)).toBe('13 分钟')
    expect(formatPlayTime(3600)).toBe('1 小时')
    expect(formatPlayTime(5400)).toBe('1.5 小时')
    expect(formatPlayTime(3600 * 124.6)).toBe('125 小时')
  })

  it('formats namespaced tags', () => {
    expect(formatTag({ namespace: 'tag', name: '纯爱' })).toBe('纯爱')
    expect(formatTag({ namespace: 'artist', name: 'Alice' })).toBe('artist:Alice')
  })

  it('parses and deduplicates tags separated by commas or newlines', () => {
    expect(parseTagsInput('circle:Foo, artist:Bar，ADV\nadv')).toEqual([
      'circle:Foo',
      'artist:Bar',
      'ADV',
    ])
  })

  it('normalizes namespaces into the 3 fixed categories', () => {
    expect(TAG_CATEGORIES.map((c) => c.key)).toEqual(['circle', 'series', 'tag'])
    expect(normalizeNamespace('circle')).toBe('circle')
    expect(normalizeNamespace('artist')).toBe('circle')
    expect(normalizeNamespace('series')).toBe('series')
    expect(normalizeNamespace('tag')).toBe('tag')
    expect(normalizeNamespace('genre')).toBe('tag')
  })

  it('strips english prefix for tag filter display', () => {
    expect(displayTagFilter('circle:Hangover Cat')).toEqual({
      namespace: 'circle',
      name: 'Hangover Cat',
    })
    expect(displayTagFilter('series:狂想曲')).toEqual({
      namespace: 'series',
      name: '狂想曲',
    })
    expect(displayTagFilter('神作')).toEqual({
      namespace: 'tag',
      name: '神作',
    })
    expect(displayTagFilter('Re:Zero')).toEqual({
      namespace: 'tag',
      name: 'Re:Zero',
    })
    expect(displayTagFilter('tag:Re:Zero')).toEqual({
      namespace: 'tag',
      name: 'Re:Zero',
    })
  })

  it('reorders tags cleanly within a category list', () => {
    expect(reorderWithinList(['a', 'b', 'c', 'd'], 3, 1)).toEqual(['a', 'd', 'b', 'c'])
    expect(reorderWithinList(['a', 'b', 'c'], 0, 2)).toEqual(['b', 'c', 'a'])
    expect(reorderWithinList(['a', 'b'], -1, 1)).toEqual(['a', 'b'])
  })

  it('formats relative last played timestamps cleanly', () => {
    const now = 1_700_000_000
    expect(formatLastPlayed(null, now)).toBeNull()
    expect(formatLastPlayed(0, now)).toBeNull()
    expect(formatLastPlayed(now - 20, now)).toBe('刚刚')
    expect(formatLastPlayed(now - 300, now)).toBe('5 分钟前')
    expect(formatLastPlayed(now - 7200, now)).toBe('2 小时前')
    expect(formatLastPlayed(now - 90000, now)).toBe('昨天')
    expect(formatLastPlayed(now - 3 * 86400, now)).toBe('3 天前')
  })

  it('hides series category for non-game media types', () => {
    expect(getTagCategoriesForMedia('game').map((c) => c.key)).toEqual(['circle', 'series', 'tag'])
    expect(getTagCategoriesForMedia('comic').map((c) => c.key)).toEqual(['circle', 'tag'])
    expect(getTagCategoriesForMedia('novel').map((c) => c.key)).toEqual(['circle', 'tag'])
    expect(getTagCategoriesForMedia('video').map((c) => c.key)).toEqual(['circle', 'tag'])
    expect(getTagCategoriesForMedia('audio').map((c) => c.key)).toEqual(['circle', 'tag'])
  })

  it('groups comics by circle tag with multi-work authors first and untagged last', () => {
    const mk = (id: string, title: string, circles: string[]) =>
      ({
        id,
        title,
        tags: circles.map((name, i) => ({
          id: i + 1,
          namespace: 'circle',
          name,
          count: 1,
          sort_order: i + 1,
        })),
      }) as Parameters<typeof groupItemsByCircle>[0][number]

    const input = [
      mk('1', 'Work 10', ['Alpha']),
      mk('2', 'NoAuthor B', []),
      mk('3', 'Solo Book', ['Solo']),
      mk('4', 'Work 2', ['alpha']),
      mk('5', 'Work 1', ['Alpha']),
      mk('6', 'NoAuthor A', []),
    ]
    const groups = groupItemsByCircle(input)
    expect(groups.map((g) => g.label)).toEqual(['Alpha', 'Solo', '未标记作者'])
    expect(groups[0].items.map((i) => i.title)).toEqual(['Work 1', 'Work 2', 'Work 10'])
    expect(groups[0].filterTag).toBe('circle:Alpha')
    expect(groups[1].items.map((i) => i.title)).toEqual(['Solo Book'])
    expect(groups[2].isUntagged).toBe(true)
    expect(groups[2].filterTag).toBeNull()
    expect(groups[2].items.map((i) => i.title)).toEqual(['NoAuthor A', 'NoAuthor B'])
    // 不修改原数组顺序
    expect(input[0].id).toBe('1')
  })
})
