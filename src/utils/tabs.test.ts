import { describe, expect, it } from 'vitest'
import {
  applySplitSnap,
  buildTabStripSegments,
  equalPaneRatios,
  insertPaneTab,
  pruneEmptyTabGroups,
  resolveMultiPaneDropZone,
  resolveNextActiveTabId,
  resolveSplitDropSide,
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

  it('resolves left and right split drop zones only below tab strip with 2+ tabs', () => {
    expect(resolveSplitDropSide(100, 200, 40, 1200, 1)).toBeNull()
    expect(resolveSplitDropSide(100, 30, 40, 1200, 2)).toBeNull()
    expect(resolveSplitDropSide(200, 200, 40, 1200, 2)).toBe('left')
    expect(resolveSplitDropSide(900, 200, 40, 1200, 2)).toBe('right')
  })

  it('snaps tabs into Chrome-style left/right split view, swaps, and replaces cleanly', () => {
    // Starting from single view (active='a'), drag 'b' to right
    expect(applySplitSnap('a', null, 'b', 'right', ['a', 'b'])).toEqual({
      leftTabId: 'a',
      rightTabId: 'b',
    })
    // Starting from single view (active='a'), drag 'b' to left
    expect(applySplitSnap('a', null, 'b', 'left', ['a', 'b'])).toEqual({
      leftTabId: 'b',
      rightTabId: 'a',
    })
    // Dragging active tab 'a' to right while only 2 tabs exist puts 'b' on left and 'a' on right
    expect(applySplitSnap('a', null, 'a', 'right', ['a', 'b'])).toEqual({
      leftTabId: 'b',
      rightTabId: 'a',
    })
    // Already split (a | b), drag 'b' to left swaps to (b | a)
    expect(applySplitSnap('a', 'b', 'b', 'left', ['a', 'b', 'c'])).toEqual({
      leftTabId: 'b',
      rightTabId: 'a',
    })
    // Already split (a | b), drag 'c' to right replaces right -> (a | c)
    expect(applySplitSnap('a', 'b', 'c', 'right', ['a', 'b', 'c'])).toEqual({
      leftTabId: 'a',
      rightTabId: 'c',
    })
    // Already split (a | b), drag 'c' to left replaces left -> (c | b)
    expect(applySplitSnap('a', 'b', 'c', 'left', ['a', 'b', 'c'])).toEqual({
      leftTabId: 'c',
      rightTabId: 'b',
    })
  })

  it('supports Chrome-style immediate float tear-off and edge split snapping', () => {
    // Still inside tab strip -> reorder only
    expect(resolveMultiPaneDropZone(600, 30, 40, 1200, 800, 3)).toBeNull()
    // Pulled just below tab strip -> immediately floats!
    expect(resolveMultiPaneDropZone(600, 60, 40, 1200, 800, 3)).toBe('float')
    expect(resolveMultiPaneDropZone(300, 120, 40, 1200, 800, 1)).toBe('float')
    // Pushed against far left/right edge with 2+ tabs -> edge snap split
    expect(resolveMultiPaneDropZone(40, 300, 40, 1200, 800, 3)).toBe('left')
    expect(resolveMultiPaneDropZone(1160, 300, 40, 1200, 800, 3)).toBe('right')
    // Single tab near edge still floats
    expect(resolveMultiPaneDropZone(40, 300, 40, 1200, 800, 1)).toBe('float')

    expect(insertPaneTab(['a'], 'b', 'right', 4)).toEqual(['a', 'b'])
    expect(insertPaneTab(['a', 'b'], 'c', 'center', 4)).toEqual(['a', 'c', 'b'])
    expect(insertPaneTab(['a', 'b'], 'c', 'left', 4)).toEqual(['c', 'a', 'b'])
    expect(insertPaneTab(['a', 'b', 'c'], 'd', 'right', 3)).toEqual(['b', 'c', 'd'])
    expect(equalPaneRatios(3)).toHaveLength(3)
    expect(equalPaneRatios(3).reduce((s, v) => s + v, 0)).toBeCloseTo(100)
  })
})
