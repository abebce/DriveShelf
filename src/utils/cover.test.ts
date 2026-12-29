import { describe, expect, it } from 'vitest'
import {
  computeCoverFitMode,
  computeDetailCoverBox,
  getCoverFrameSpec,
  shouldShowCoverBackdrop,
} from './cover'

describe('getCoverFrameSpec', () => {
  it('uses 16:9 for games, 4:3 for ASMR, 2:3 poster for video, and 3:4 for comics', () => {
    expect(getCoverFrameSpec('game').aspectClass).toBe('aspect-[16/9]')
    expect(getCoverFrameSpec('audio').aspectClass).toBe('aspect-[4/3]')
    expect(getCoverFrameSpec('video').aspectClass).toBe('aspect-[2/3]')
    expect(getCoverFrameSpec('comic').aspectClass).toBe('aspect-[3/4]')
  })
})

describe('computeCoverFitMode', () => {
  it('fills edge-to-edge when image ratio closely matches the card frame', () => {
    const gameRatio = getCoverFrameSpec('game').frameRatio // 16/9 = 1.778
    // Real widescreen game covers (16:9, 1.70, 1.90)
    expect(computeCoverFitMode(420 / 236, gameRatio)).toBe('cover')
    expect(computeCoverFitMode(420 / 247, gameRatio)).toBe('cover')
    expect(computeCoverFitMode(420 / 221, gameRatio)).toBe('cover')

    // Real DLsite 4:3 covers in ASMR 4:3 frame
    const audioRatio = getCoverFrameSpec('audio').frameRatio
    expect(computeCoverFitMode(560 / 420, audioRatio)).toBe('cover')
    expect(computeCoverFitMode(420 / 315, audioRatio)).toBe('cover')
    expect(computeCoverFitMode(420 / 322, audioRatio)).toBe('cover')

    // Real Douban/TMDB 2:3 TV poster (412x600) in video 2:3 frame
    const videoRatio = getCoverFrameSpec('video').frameRatio
    expect(computeCoverFitMode(412 / 600, videoRatio)).toBe('cover')
  })

  it('uses uncropped contain mode when aspect ratio differs significantly', () => {
    const gameRatio = getCoverFrameSpec('game').frameRatio // 1.778
    // Real 4:3, square, and portrait game covers inside 16:9 frame
    expect(computeCoverFitMode(560 / 420, gameRatio)).toBe('contain')
    expect(computeCoverFitMode(420 / 439, gameRatio)).toBe('contain')
    expect(computeCoverFitMode(420 / 552, gameRatio)).toBe('contain')
    expect(computeCoverFitMode(420 / 568, gameRatio)).toBe('contain')

    // 16:9 ffmpeg frame inside 2:3 video poster frame
    const videoRatio = getCoverFrameSpec('video').frameRatio
    expect(computeCoverFitMode(960 / 540, videoRatio)).toBe('contain')
  })

  it('defaults safely to contain when dimensions are unknown or invalid', () => {
    expect(computeCoverFitMode(undefined, 4 / 3)).toBe('contain')
    expect(computeCoverFitMode(null, 4 / 3)).toBe('contain')
    expect(computeCoverFitMode(0, 4 / 3)).toBe('contain')
    expect(computeCoverFitMode(-1.5, 4 / 3)).toBe('contain')
    expect(computeCoverFitMode(Number.NaN, 4 / 3)).toBe('contain')
    expect(computeCoverFitMode(1.33, 0)).toBe('contain')
  })
})

describe('computeDetailCoverBox', () => {
  it('preserves exact natural aspect ratio for standard landscape, square, and portrait covers', () => {
    // 16:9 game cover (420x236) -> 280x157
    const wide = computeDetailCoverBox(420, 236)
    expect(wide).toEqual({ width: 280, height: 157, fit: 'cover' })

    // 4:3 DLsite cover (560x420) -> 280x210
    const fourThree = computeDetailCoverBox(560, 420)
    expect(fourThree).toEqual({ width: 280, height: 210, fit: 'cover' })

    // 2:3 TV poster (412x600) -> 154x224
    const poster = computeDetailCoverBox(412, 600)
    expect(poster).toEqual({ width: 154, height: 224, fit: 'cover' })

    // 3:4 portrait game (420x568) -> 166x224
    const portrait = computeDetailCoverBox(420, 568)
    expect(portrait).toEqual({ width: 166, height: 224, fit: 'cover' })

    // Near-square game (420x439) -> 214x224
    const square = computeDetailCoverBox(420, 439)
    expect(square).toEqual({ width: 214, height: 224, fit: 'cover' })

    // Wide banner (420x221) -> 280x147
    const banner = computeDetailCoverBox(420, 221)
    expect(banner).toEqual({ width: 280, height: 147, fit: 'cover' })
  })

  it('falls back to a bounded contain box for extreme aspect ratios or tiny images', () => {
    const ultraWide = computeDetailCoverBox(1200, 120)
    expect(ultraWide).toEqual({ width: 280, height: 128, fit: 'contain' })

    const ultraTall = computeDetailCoverBox(120, 1200)
    expect(ultraTall).toEqual({ width: 136, height: 224, fit: 'contain' })

    const tiny = computeDetailCoverBox(50, 40)
    expect(tiny).toEqual({ width: 136, height: 128, fit: 'contain' })
  })

  it('returns null for invalid dimensions', () => {
    expect(computeDetailCoverBox(0, 100)).toBeNull()
    expect(computeDetailCoverBox(100, -5)).toBeNull()
    expect(computeDetailCoverBox(Number.NaN, 100)).toBeNull()
  })
})

describe('shouldShowCoverBackdrop', () => {
  it('does not mount blurred backdrop before dimensions load or on invalid dimensions', () => {
    expect(shouldShowCoverBackdrop(undefined, 4 / 3)).toBe(false)
    expect(shouldShowCoverBackdrop(null, 4 / 3)).toBe(false)
    expect(shouldShowCoverBackdrop({ w: 0, h: 315 }, 4 / 3)).toBe(false)
    expect(shouldShowCoverBackdrop({ w: 420, h: -1 }, 4 / 3)).toBe(false)
  })

  it('mounts blurred backdrop only for loaded covers with mismatched aspect ratios', () => {
    // Exact 4:3 ASMR/game covers and 2:3 video poster -> no backdrop needed
    expect(shouldShowCoverBackdrop({ w: 420, h: 315 }, 4 / 3)).toBe(false)
    expect(shouldShowCoverBackdrop({ w: 560, h: 420 }, 4 / 3)).toBe(false)
    expect(shouldShowCoverBackdrop({ w: 412, h: 600 }, 2 / 3)).toBe(false)

    // Mismatched 16:9 / 1:1 / 3:4 game covers in 4:3 frame -> show backdrop
    expect(shouldShowCoverBackdrop({ w: 420, h: 236 }, 4 / 3)).toBe(true)
    expect(shouldShowCoverBackdrop({ w: 420, h: 439 }, 4 / 3)).toBe(true)
    expect(shouldShowCoverBackdrop({ w: 420, h: 552 }, 4 / 3)).toBe(true)
  })
})
