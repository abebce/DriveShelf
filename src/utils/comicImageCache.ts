/**
 * Strong-reference LRU decoded image cache for zero-flicker comic page turns.
 *
 * Why this exists:
 * - Simply calling `new Image()` without holding a reference lets Chromium GC the decoded
 *   GPU texture before the user turns the page, causing a visible black flash.
 * - Calling `img.decode()` before swapping the visible spread guarantees the next frame
 *   paints atomically with zero blank frames and exact natural aspect ratio known up front.
 */

export interface DecodedPageEntry {
  url: string
  img: HTMLImageElement
  width: number
  height: number
  ratio: number
  ready: boolean
  promise: Promise<DecodedPageEntry>
}

const MAX_DECODED_PAGES = 42
const cache = new Map<string, DecodedPageEntry>()

function touch(key: string, entry: DecodedPageEntry) {
  cache.delete(key)
  cache.set(key, entry)
  while (cache.size > MAX_DECODED_PAGES) {
    const oldestKey = cache.keys().next().value
    if (oldestKey == null) break
    cache.delete(oldestKey)
  }
}

export function getDecodedPage(url: string): DecodedPageEntry | undefined {
  const hit = cache.get(url)
  if (hit) {
    touch(url, hit)
  }
  return hit
}

export function isPageReady(url: string): boolean {
  const hit = cache.get(url)
  return Boolean(hit && hit.ready)
}

export function getPageRatio(url: string): number | undefined {
  const hit = cache.get(url)
  return hit && hit.ready && hit.ratio > 0 ? hit.ratio : undefined
}

export function ensurePageDecoded(url: string): Promise<DecodedPageEntry> {
  const existing = cache.get(url)
  if (existing) {
    touch(url, existing)
    return existing.promise
  }

  const img = new Image()
  img.decoding = 'async'

  const entry: DecodedPageEntry = {
    url,
    img,
    width: 0,
    height: 0,
    ratio: 0,
    ready: false,
    promise: Promise.resolve(null as unknown as DecodedPageEntry),
  }

  const finalize = (): DecodedPageEntry => {
    entry.width = img.naturalWidth || 0
    entry.height = img.naturalHeight || 0
    entry.ratio = entry.height > 0 ? entry.width / entry.height : 0
    entry.ready = entry.width > 0 && entry.height > 0
    return entry
  }

  entry.promise = new Promise<DecodedPageEntry>((resolve) => {
    const done = () => {
      if (typeof img.decode === 'function') {
        img
          .decode()
          .then(() => resolve(finalize()))
          .catch(() => resolve(finalize()))
      } else {
        resolve(finalize())
      }
    }
    img.onload = done
    img.onerror = () => {
      // Drop broken entry so a later retry can succeed
      if (cache.get(url) === entry) {
        cache.delete(url)
      }
      resolve(entry)
    }
    img.src = url
    if (img.complete && img.naturalWidth > 0) {
      done()
    }
  })

  touch(url, entry)
  return entry.promise
}

export function preloadComicUrls(urls: readonly string[]): void {
  for (const url of urls) {
    if (!url) continue
    void ensurePageDecoded(url)
  }
}

export function clearComicImageCache(): void {
  cache.clear()
}
