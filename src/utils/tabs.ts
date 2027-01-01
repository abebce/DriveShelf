import type { ComicTab, ComicTabGroup, ComicTabGroupColor } from '../types'

export const TAB_GROUP_COLORS: ReadonlyArray<{
  key: ComicTabGroupColor
  label: string
  dotClass: string
  chipClass: string
  ringClass: string
  barClass: string
}> = [
  {
    key: 'sky',
    label: '晴蓝',
    dotClass: 'bg-sky-400',
    chipClass: 'bg-sky-500/20 text-sky-200 border-sky-400/40',
    ringClass: 'border-t-sky-400',
    barClass: 'bg-sky-400/80',
  },
  {
    key: 'amber',
    label: '琥珀',
    dotClass: 'bg-amber-400',
    chipClass: 'bg-amber-500/20 text-amber-200 border-amber-400/40',
    ringClass: 'border-t-amber-400',
    barClass: 'bg-amber-400/80',
  },
  {
    key: 'emerald',
    label: '翠绿',
    dotClass: 'bg-emerald-400',
    chipClass: 'bg-emerald-500/20 text-emerald-200 border-emerald-400/40',
    ringClass: 'border-t-emerald-400',
    barClass: 'bg-emerald-400/80',
  },
  {
    key: 'violet',
    label: '紫罗兰',
    dotClass: 'bg-violet-400',
    chipClass: 'bg-violet-500/20 text-violet-200 border-violet-400/40',
    ringClass: 'border-t-violet-400',
    barClass: 'bg-violet-400/80',
  },
  {
    key: 'rose',
    label: '玫红',
    dotClass: 'bg-rose-400',
    chipClass: 'bg-rose-500/20 text-rose-200 border-rose-400/40',
    ringClass: 'border-t-rose-400',
    barClass: 'bg-rose-400/80',
  },
]

export function tabGroupColorMeta(color: ComicTabGroupColor) {
  return TAB_GROUP_COLORS.find((c) => c.key === color) ?? TAB_GROUP_COLORS[0]
}

export type TabStripSegment =
  | { kind: 'group'; group: ComicTabGroup; tabs: ComicTab[] }
  | { kind: 'tab'; tab: ComicTab }

/**
 * 将平铺的标签列表按首次出现的分组聚合成渲染片段，方便在标签栏内渲染可折叠的彩色标签组。
 */
export function buildTabStripSegments(
  tabs: readonly ComicTab[],
  groups: readonly ComicTabGroup[],
): TabStripSegment[] {
  const groupMap = new Map<string, ComicTabGroup>()
  for (const g of groups) {
    groupMap.set(g.id, g)
  }

  const emittedGroups = new Set<string>()
  const segments: TabStripSegment[] = []

  for (const tab of tabs) {
    if (tab.groupId && groupMap.has(tab.groupId)) {
      if (emittedGroups.has(tab.groupId)) continue
      emittedGroups.add(tab.groupId)
      const group = groupMap.get(tab.groupId)!
      const groupedTabs = tabs.filter((t) => t.groupId === group.id)
      segments.push({ kind: 'group', group, tabs: groupedTabs })
    } else {
      segments.push({ kind: 'tab', tab })
    }
  }
  return segments
}

/**
 * 在关闭某个标签后，计算下一个应该激活的标签 ID（优先右侧相邻，其次左侧）。
 */
export function resolveNextActiveTabId(
  tabs: readonly ComicTab[],
  closedTabId: string,
  currentActiveId: string | null,
): string | null {
  const remaining = tabs.filter((t) => t.id !== closedTabId)
  if (remaining.length === 0) return null
  if (currentActiveId && currentActiveId !== closedTabId) {
    return remaining.some((t) => t.id === currentActiveId) ? currentActiveId : remaining[0].id
  }
  const idx = tabs.findIndex((t) => t.id === closedTabId)
  if (idx < 0) return remaining[0].id
  return tabs[idx + 1]?.id ?? tabs[idx - 1]?.id ?? remaining[0].id
}

/**
 * 清理没有任何成员标签的空分组。
 */
export function pruneEmptyTabGroups(
  tabs: readonly ComicTab[],
  groups: readonly ComicTabGroup[],
): ComicTabGroup[] {
  const used = new Set(tabs.map((t) => t.groupId).filter((id): id is string => Boolean(id)))
  return groups.filter((g) => used.has(g.id))
}

export type SplitSide = 'left' | 'right'

/**
 * 仿 Windows 贴边分屏 / Chrome 拆分视图：根据拖拽指针在阅读区域的位置判断落入左半区还是右半区。
 */
export function resolveSplitDropSide(
  clientX: number,
  clientY: number,
  headerBottomY: number,
  viewportWidth: number,
  tabCount: number,
): SplitSide | null {
  if (tabCount < 2 || viewportWidth <= 0) return null
  if (clientY <= headerBottomY + 8) return null
  return clientX < viewportWidth / 2 ? 'left' : 'right'
}

/**
 * 计算将某个标签拖入左侧或右侧拆分视图后的左右标签 ID。
 * 保证左右两侧始终为两个不同的标签（若已在拆分视图中拖到另一侧则自动交换）。
 */
export function applySplitSnap(
  currentLeftId: string | null,
  currentRightId: string | null,
  draggedTabId: string,
  side: SplitSide,
  allTabIds: readonly string[],
): { leftTabId: string; rightTabId: string | null } {
  if (allTabIds.length < 2) {
    return { leftTabId: draggedTabId, rightTabId: null }
  }
  const hasSplit =
    Boolean(currentLeftId) &&
    Boolean(currentRightId) &&
    currentLeftId !== currentRightId &&
    allTabIds.includes(currentLeftId!) &&
    allTabIds.includes(currentRightId!)

  const firstOther = (excludeId: string): string | null =>
    allTabIds.find((id) => id !== excludeId) ?? null

  if (side === 'left') {
    const right = hasSplit
      ? currentRightId === draggedTabId
        ? currentLeftId!
        : currentRightId!
      : currentLeftId && currentLeftId !== draggedTabId && allTabIds.includes(currentLeftId)
        ? currentLeftId
        : firstOther(draggedTabId)
    return { leftTabId: draggedTabId, rightTabId: right }
  }

  const left = hasSplit
    ? currentLeftId === draggedTabId
      ? currentRightId!
      : currentLeftId!
    : currentLeftId && currentLeftId !== draggedTabId && allTabIds.includes(currentLeftId)
      ? currentLeftId
      : firstOther(draggedTabId)
  return { leftTabId: left ?? draggedTabId, rightTabId: left && left !== draggedTabId ? draggedTabId : null }
}

export type MultiPaneDropZone = 'left' | 'center' | 'right' | 'float'

/**
 * 仿 Google Chrome 标签拖出逻辑：
 * - 停留在标签栏内（clientY <= headerBottomY + 12）：标签栏内排序
 * - 一旦拖出标签栏下方：默认立即变为悬浮小窗（不需要拖到屏幕最底部！）
 * - 仅当贴近屏幕最左 / 最右边缘时触发多栏并排贴边分屏
 */
export function resolveMultiPaneDropZone(
  clientX: number,
  clientY: number,
  headerBottomY: number,
  viewportWidth: number,
  viewportHeight: number,
  dockedTabCount: number,
): MultiPaneDropZone | null {
  if (viewportWidth <= 0 || viewportHeight <= 0) return null
  if (clientY <= headerBottomY + 12) return null
  if (dockedTabCount >= 2) {
    const edgeSnapPx = Math.min(88, viewportWidth * 0.08)
    if (clientX <= edgeSnapPx) return 'left'
    if (clientX >= viewportWidth - edgeSnapPx) return 'right'
  }
  return 'float'
}

/**
 * 将标签插入/移动到多栏并排列表（支持 1 / 2 / 3 / 4 本不同漫画同时并排阅读）。
 */
export function insertPaneTab(
  currentPaneIds: readonly string[],
  draggedTabId: string,
  zone: Exclude<MultiPaneDropZone, 'float'>,
  maxPanes = 4,
): string[] {
  const without = currentPaneIds.filter((id) => id !== draggedTabId)
  if (zone === 'left') {
    const next = [draggedTabId, ...without]
    return next.slice(0, maxPanes)
  }
  if (zone === 'right') {
    const trimmed = without.length >= maxPanes ? without.slice(without.length - (maxPanes - 1)) : without
    return [...trimmed, draggedTabId]
  }
  // center: insert into the middle slot (e.g. 2 panes -> 3 panes!)
  const mid = Math.ceil(without.length / 2)
  const next = [...without.slice(0, mid), draggedTabId, ...without.slice(mid)]
  return next.slice(0, maxPanes)
}

/**
 * 生成等分比例数组（总和 100）。
 */
export function equalPaneRatios(count: number): number[] {
  if (count <= 0) return []
  const each = 100 / count
  return Array.from({ length: count }, () => each)
}
