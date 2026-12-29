import { describe, expect, it } from 'vitest'
import {
  displayTagFilter,
  formatBytes,
  formatPlayTime,
  formatTag,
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
})
