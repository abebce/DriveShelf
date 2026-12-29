import { describe, expect, it } from 'vitest'
import {
  buildTabStripSegments,
  pruneEmptyTabGroups,
  resolveNextActiveTabId,
} from './tabs'
import type { ComicTab, ComicTabGroup } from '../types'

function makeTab(id: string, groupId: string | null = null): ComicTab {
  return {
    id,
    manifest: {
      item_id: id,
      title: `Comic ${id}`,
      is_archive: true,
      pages: [],
    },
    progress: null,
    groupId,
  }
}

describe('comic multi-tab helpers', () => {
  it('groups tabs under their group pill while preserving ungrouped order', () => {
    const groups: ComicTabGroup[] = [
      { id: 'g1', name: '合集组', color: 'sky', collapsed: false },
    ]
    const tabs: ComicTab[] = [
      makeTab('a', null),
      makeTab('b', 'g1'),
      makeTab('c', null),
      makeTab('d', 'g1'),
    ]
    const segments = buildTabStripSegments(tabs, groups)
    expect(segments.length).toBe(3)
    expect(segments[0].kind).toBe('tab')
    expect(segments[1].kind).toBe('group')
    if (segments[1].kind === 'group') {
      expect(segments[1].tabs.map((t) => t.id)).toEqual(['b', 'd'])
    }
    expect(segments[2].kind).toBe('tab')
  })

  it('picks right neighbor then left neighbor on close', () => {
    const tabs = [makeTab('a'), makeTab('b'), makeTab('c')]
    expect(resolveNextActiveTabId(tabs, 'b', 'b')).toBe('c')
    expect(resolveNextActiveTabId(tabs, 'c', 'c')).toBe('b')
    expect(resolveNextActiveTabId(tabs, 'a', 'b')).toBe('b')
    expect(resolveNextActiveTabId([makeTab('a')], 'a', 'a')).toBeNull()
  })

  it('prunes empty tab groups after last member closes', () => {
    const groups: ComicTabGroup[] = [
      { id: 'g1', name: 'One', color: 'sky', collapsed: false },
      { id: 'g2', name: 'Two', color: 'amber', collapsed: true },
    ]
    const pruned = pruneEmptyTabGroups([makeTab('a', 'g2')], groups)
    expect(pruned.map((g) => g.id)).toEqual(['g2'])
  })
})
