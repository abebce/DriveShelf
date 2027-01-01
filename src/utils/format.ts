import type { Item, MediaType, Tag, TagNamespace } from '../types'

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let val = bytes
  let idx = 0
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024
    idx += 1
  }
  return `${val >= 10 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`
}

export function formatPlayTime(seconds: number | null | undefined): string | null {
  if (seconds == null || !Number.isFinite(seconds) || seconds <= 0) return null
  if (seconds < 60) return '< 1 分钟'
  if (seconds < 3600) {
    return `${Math.floor(seconds / 60)} 分钟`
  }
  const hours = seconds / 3600
  const display = hours >= 100 ? String(Math.round(hours)) : String(Number(hours.toFixed(1)))
  return `${display} 小时`
}

export function formatLastPlayed(unixSec: number | null | undefined, nowSec = Math.floor(Date.now() / 1000)): string | null {
  if (unixSec == null || !Number.isFinite(unixSec) || unixSec <= 0) return null
  const diff = Math.max(0, nowSec - unixSec)
  if (diff < 60) return '刚刚'
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`
  const days = Math.floor(diff / 86400)
  if (days === 1) return '昨天'
  if (days < 7) return `${days} 天前`
  const d = new Date(unixSec * 1000)
  const y = d.getFullYear()
  const m = String(d.getMonth() + 1).padStart(2, '0')
  const day = String(d.getDate()).padStart(2, '0')
  return `${y}/${m}/${day}`
}

export function normalizeNamespace(ns: string): TagNamespace {
  const clean = ns.trim().toLowerCase()
  if (clean === 'circle' || clean === 'artist' || clean === 'author' || clean === '社团' || clean === '作者' || clean === '社团/作者') {
    return 'circle'
  }
  if (clean === 'series' || clean === '系列') {
    return 'series'
  }
  return 'tag'
}

export function formatTag(tag: Pick<Tag, 'namespace' | 'name'>): string {
  return tag.namespace === 'tag' ? tag.name : `${tag.namespace}:${tag.name}`
}

const KNOWN_NS_SET = new Set([
  'circle',
  'artist',
  'author',
  '社团',
  '作者',
  '社团/作者',
  'series',
  '系列',
  'tag',
  '标签',
  'genre',
  'cv',
])

export function displayTagFilter(raw: string): { namespace: TagNamespace; name: string } {
  const idx = raw.indexOf(':')
  if (idx > 0) {
    const prefix = raw.slice(0, idx).trim().toLowerCase()
    const rest = raw.slice(idx + 1).trim()
    if (KNOWN_NS_SET.has(prefix) && rest) {
      return {
        namespace: normalizeNamespace(prefix),
        name: rest,
      }
    }
  }
  return { namespace: 'tag', name: raw.trim() }
}

export function parseTagsInput(raw: string): string[] {
  const seen = new Set<string>()
  const out: string[] = []
  for (const part of raw.split(/[,，\n]+/)) {
    const clean = part.trim()
    if (!clean) continue
    const key = clean.toLowerCase()
    if (seen.has(key)) continue
    seen.add(key)
    out.push(clean)
  }
  return out
}

export function reorderWithinList<T>(list: readonly T[], fromIndex: number, toIndex: number): T[] {
  if (
    fromIndex < 0 ||
    toIndex < 0 ||
    fromIndex >= list.length ||
    toIndex >= list.length ||
    fromIndex === toIndex
  ) {
    return [...list]
  }
  const next = [...list]
  const [moved] = next.splice(fromIndex, 1)
  next.splice(toIndex, 0, moved)
  return next
}

export const MEDIA_LABELS: Record<MediaType, string> = {
  game: '游戏',
  comic: '漫画',
  video: '视频',
  audio: 'ASMR',
  novel: '小说',
}

export const TAG_CATEGORIES: ReadonlyArray<{
  key: TagNamespace
  label: string
  shortLabel: string
  emptyHint: string
}> = [
  { key: 'circle', label: '社团 / 作者', shortLabel: '社团/作者', emptyHint: '暂无社团或作者' },
  { key: 'series', label: '系列', shortLabel: '系列', emptyHint: '暂无系列分组' },
  { key: 'tag', label: '标签', shortLabel: '标签', emptyHint: '暂无自定义标签' },
]

export function getTagCategoriesForMedia(mediaType?: MediaType | 'settings' | 'stats') {
  if (!mediaType || mediaType === 'game' || mediaType === 'settings' || mediaType === 'stats') {
    return TAG_CATEGORIES
  }
  return TAG_CATEGORIES.filter((c) => c.key !== 'series')
}

export const NAMESPACE_LABELS: Record<string, string> = {
  circle: '社团 / 作者',
  artist: '社团 / 作者',
  series: '系列',
  tag: '标签',
  genre: '标签',
  cv: '标签',
}

export function tagDotClass(ns: string): string {
  const norm = normalizeNamespace(ns)
  if (norm === 'circle') return 'bg-sky-400'
  if (norm === 'series') return 'bg-teal-400'
  return 'bg-amber-400'
}

export function tagPillClass(ns: string): string {
  const norm = normalizeNamespace(ns)
  if (norm === 'circle') {
    return 'bg-sky-500/10 text-sky-700 dark:text-sky-300 border-sky-500/20'
  }
  if (norm === 'series') {
    return 'bg-teal-500/10 text-teal-700 dark:text-teal-300 border-teal-500/20'
  }
  return 'bg-amber-500/10 text-amber-700 dark:text-amber-300 border-amber-500/20'
}

export interface CircleGroup {
  key: string
  label: string
  filterTag: string | null
  isUntagged: boolean
  items: Item[]
}

export function groupItemsByCircle(items: readonly Item[]): CircleGroup[] {
  const map = new Map<string, CircleGroup>()
  for (const item of items) {
    const circleTag = item.tags.find((t) => normalizeNamespace(t.namespace) === 'circle')
    const label = circleTag?.name.trim() || ''
    const isUntagged = !label
    const key = isUntagged ? '__untagged__' : `circle:${label.toLowerCase()}`
    let group = map.get(key)
    if (!group) {
      group = {
        key,
        label: isUntagged ? '未标记作者' : label,
        filterTag: isUntagged ? null : `circle:${label}`,
        isUntagged,
        items: [],
      }
      map.set(key, group)
    }
    group.items.push(item)
  }

  const groups = Array.from(map.values())
  for (const g of groups) {
    g.items.sort((a, b) =>
      a.title.localeCompare(b.title, 'zh-Hans-CN', { numeric: true, sensitivity: 'base' }),
    )
  }
  groups.sort((a, b) => {
    if (a.isUntagged !== b.isUntagged) return a.isUntagged ? 1 : -1
    if (a.items.length !== b.items.length) return b.items.length - a.items.length
    return a.label.localeCompare(b.label, 'zh-Hans-CN', { sensitivity: 'base' })
  })
  return groups
}
