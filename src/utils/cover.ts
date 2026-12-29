import type { MediaType } from '../types'

export interface CoverFrameSpec {
  aspectClass: string
  frameRatio: number
  gridClass: string
  detailPlaceholderClass: string
}

export interface CoverDimensions {
  w: number
  h: number
}

export interface DetailCoverBox {
  width: number
  height: number
  fit: 'cover' | 'contain'
}

export const COVER_FRAME_SPECS: Record<MediaType, CoverFrameSpec> = {
  // Games: 16:9 widescreen card frame (matches Steam / Galgame 16:9 covers cleanly)
  game: {
    aspectClass: 'aspect-[16/9]',
    frameRatio: 16 / 9,
    gridClass: 'ds-grid-landscape-card',
    detailPlaceholderClass: 'w-60 aspect-[16/9]',
  },
  // ASMR (DLsite RJ covers are overwhelmingly 4:3 / 560x420)
  audio: {
    aspectClass: 'aspect-[4/3]',
    frameRatio: 4 / 3,
    gridClass: 'ds-grid-landscape-card',
    detailPlaceholderClass: 'w-52 aspect-[4/3]',
  },
  // Movies & TV series posters (Douban / TMDB 2:3 portrait posters)
  video: {
    aspectClass: 'aspect-[2/3]',
    frameRatio: 2 / 3,
    gridClass: 'ds-grid-poster',
    detailPlaceholderClass: 'w-40 aspect-[2/3]',
  },
  // Comics / Manga portrait covers
  comic: {
    aspectClass: 'aspect-[3/4]',
    frameRatio: 3 / 4,
    gridClass: 'ds-grid-portrait',
    detailPlaceholderClass: 'w-40 aspect-[3/4]',
  },
  // Novels / E-books portrait book covers (2:3)
  novel: {
    aspectClass: 'aspect-[2/3]',
    frameRatio: 2 / 3,
    gridClass: 'ds-grid-poster',
    detailPlaceholderClass: 'w-40 aspect-[2/3]',
  },
}

export function getCoverFrameSpec(mediaType: MediaType): CoverFrameSpec {
  return COVER_FRAME_SPECS[mediaType]
}

/**
 * Decides whether a cover image should fill edge-to-edge ('cover') or show
 * completely uncropped ('contain' with ambient backdrop) inside a card frame.
 *
 * Uses a tight mismatch threshold (default 1.12, at most ~5.4% trim per edge)
 * so near-matching ratios fill cleanly while mismatched ratios (e.g. 16:9 or
 * 3:4 inside a 4:3 frame) are never aggressively cropped.
 */
export function computeCoverFitMode(
  imageRatio: number | null | undefined,
  frameRatio: number,
  maxMismatch = 1.12,
): 'cover' | 'contain' {
  if (
    imageRatio == null ||
    !Number.isFinite(imageRatio) ||
    imageRatio <= 0 ||
    !Number.isFinite(frameRatio) ||
    frameRatio <= 0
  ) {
    return 'contain'
  }
  const mismatch = Math.max(imageRatio / frameRatio, frameRatio / imageRatio)
  return mismatch <= maxMismatch ? 'cover' : 'contain'
}

/**
 * Ambient blurred backdrop should only mount AFTER the cover's natural
 * dimensions have loaded AND confirmed a meaningful aspect-ratio mismatch.
 * This prevents double-decoding / flickering on matching 4:3 and 2:3 covers.
 */
export function shouldShowCoverBackdrop(
  size: CoverDimensions | null | undefined,
  frameRatio: number,
  maxMismatch = 1.12,
): boolean {
  if (!size || !Number.isFinite(size.w) || !Number.isFinite(size.h) || size.w <= 0 || size.h <= 0) {
    return false
  }
  return computeCoverFitMode(size.w / size.h, frameRatio, maxMismatch) === 'contain'
}

/**
 * Computes a natural-aspect container box for the DetailModal hero cover so
 * every cover (16:9, 4:3, 1:1, 3:4, 2:3) renders uncropped at its real shape
 * without exceeding the hero bounds.
 */
export function computeDetailCoverBox(
  naturalWidth: number,
  naturalHeight: number,
  opts?: {
    maxWidth?: number
    maxHeight?: number
    minWidth?: number
    minHeight?: number
    maxUpscale?: number
  },
): DetailCoverBox | null {
  if (
    !Number.isFinite(naturalWidth) ||
    !Number.isFinite(naturalHeight) ||
    naturalWidth <= 0 ||
    naturalHeight <= 0
  ) {
    return null
  }

  const maxWidth = opts?.maxWidth ?? 280
  const maxHeight = opts?.maxHeight ?? 224
  const minWidth = opts?.minWidth ?? 136
  const minHeight = opts?.minHeight ?? 128
  const maxUpscale = opts?.maxUpscale ?? 2

  const scale = Math.min(maxWidth / naturalWidth, maxHeight / naturalHeight, maxUpscale)
  const scaledW = Math.round(naturalWidth * scale)
  const scaledH = Math.round(naturalHeight * scale)

  if (scaledW < minWidth || scaledH < minHeight) {
    return {
      width: Math.min(maxWidth, Math.max(minWidth, scaledW)),
      height: Math.min(maxHeight, Math.max(minHeight, scaledH)),
      fit: 'contain',
    }
  }

  return {
    width: scaledW,
    height: scaledH,
    fit: 'cover',
  }
}
