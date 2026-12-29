<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { convertFileSrc } from '@tauri-apps/api/core'
import { Check, Crop, RotateCcw, Sparkles, X } from 'lucide-vue-next'
import type { CoverSourceInfo, CropRect } from '../types'

const props = defineProps<{
  itemTitle: string
  sourceInfo: CoverSourceInfo
  coverVersion: number
}>()

const emit = defineEmits<{
  close: []
  apply: [crop: CropRect | null]
  autoCrop: []
}>()

const presets = [
  { key: 'free', label: '自由', ratio: null },
  { key: '16:9', label: '16:9', ratio: 16 / 9 },
  { key: '4:3', label: '4:3', ratio: 4 / 3 },
  { key: '3:4', label: '3:4', ratio: 3 / 4 },
  { key: '2:3', label: '2:3', ratio: 2 / 3 },
] as const

const activePreset = ref<(typeof presets)[number]['key']>('free')
const canvasEl = ref<HTMLCanvasElement | null>(null)
const containerEl = ref<HTMLElement | null>(null)
const busy = ref(false)
const loadError = ref<string | null>(null)

// Normalized crop rect [0..1] in image coordinates
const rect = ref<CropRect>({ x: 0, y: 0, w: 1, h: 1 })
const imgNatural = ref<{ w: number; h: number } | null>(null)

let loadedImg: HTMLImageElement | null = null
// Rendered image box inside CSS canvas pixels
let drawBox = { x: 0, y: 0, w: 0, h: 0 }

type DragMode = 'move' | 'nw' | 'ne' | 'sw' | 'se'
let drag: {
  mode: DragMode
  startX: number
  startY: number
  orig: CropRect
} | null = null

function parseInitialRect(raw: string | null): CropRect {
  if (!raw) return { x: 0, y: 0, w: 1, h: 1 }
  try {
    const o = JSON.parse(raw)
    if (
      typeof o?.x === 'number' &&
      typeof o?.y === 'number' &&
      typeof o?.w === 'number' &&
      typeof o?.h === 'number' &&
      o.w > 0.02 &&
      o.h > 0.02
    ) {
      return {
        x: Math.max(0, Math.min(o.x, 0.95)),
        y: Math.max(0, Math.min(o.y, 0.95)),
        w: Math.max(0.05, Math.min(o.w, 1 - Math.max(0, o.x))),
        h: Math.max(0.05, Math.min(o.h, 1 - Math.max(0, o.y))),
      }
    }
  } catch {
    // ignore malformed json
  }
  return { x: 0, y: 0, w: 1, h: 1 }
}

function getLockedRatio(): number | null {
  const found = presets.find((p) => p.key === activePreset.value)
  return found?.ratio ?? null
}

function applyPreset(key: (typeof presets)[number]['key']) {
  activePreset.value = key
  const targetRatio = getLockedRatio()
  if (!targetRatio || !imgNatural.value) {
    render()
    return
  }
  const imgRatio = imgNatural.value.w / imgNatural.value.h
  // Fit largest centered crop box of targetRatio inside [0..1]x[0..1]
  let w: number
  let h: number
  if (imgRatio > targetRatio) {
    h = 0.92
    w = Math.min(1, (h * targetRatio) / imgRatio)
  } else {
    w = 0.92
    h = Math.min(1, (w * imgRatio) / targetRatio)
  }
  rect.value = {
    x: (1 - w) / 2,
    y: (1 - h) / 2,
    w,
    h,
  }
  render()
}

function render() {
  const canvas = canvasEl.value
  const container = containerEl.value
  if (!canvas || !container || !loadedImg || !imgNatural.value) return

  const cw = container.clientWidth
  const ch = container.clientHeight
  if (cw <= 0 || ch <= 0) return

  const dpr = window.devicePixelRatio || 1
  if (canvas.width !== Math.round(cw * dpr) || canvas.height !== Math.round(ch * dpr)) {
    canvas.width = Math.round(cw * dpr)
    canvas.height = Math.round(ch * dpr)
  }
  const ctx = canvas.getContext('2d')
  if (!ctx) return

  ctx.save()
  ctx.scale(dpr, dpr)
  ctx.clearRect(0, 0, cw, ch)

  // Fit image with 16px breathing room
  const pad = 16
  const availW = Math.max(40, cw - pad * 2)
  const availH = Math.max(40, ch - pad * 2)
  const scale = Math.min(availW / imgNatural.value.w, availH / imgNatural.value.h)
  const dw = imgNatural.value.w * scale
  const dh = imgNatural.value.h * scale
  const dx = (cw - dw) / 2
  const dy = (ch - dh) / 2
  drawBox = { x: dx, y: dy, w: dw, h: dh }

  // 1. Draw full raw image
  ctx.drawImage(loadedImg, dx, dy, dw, dh)

  // 2. Dim outside crop rect
  const r = rect.value
  const rx = dx + r.x * dw
  const ry = dy + r.y * dh
  const rw = r.w * dw
  const rh = r.h * dh

  ctx.fillStyle = 'rgba(0, 0, 0, 0.62)'
  ctx.fillRect(dx, dy, dw, ry - dy)
  ctx.fillRect(dx, ry + rh, dw, dy + dh - (ry + rh))
  ctx.fillRect(dx, ry, rx - dx, rh)
  ctx.fillRect(rx + rw, ry, dx + dw - (rx + rw), rh)

  // 3. Rule-of-thirds gridlines
  ctx.strokeStyle = 'rgba(255, 255, 255, 0.28)'
  ctx.lineWidth = 1
  ctx.beginPath()
  ctx.moveTo(rx + rw / 3, ry)
  ctx.lineTo(rx + rw / 3, ry + rh)
  ctx.moveTo(rx + (rw * 2) / 3, ry)
  ctx.lineTo(rx + (rw * 2) / 3, ry + rh)
  ctx.moveTo(rx, ry + rh / 3)
  ctx.lineTo(rx + rw, ry + rh / 3)
  ctx.moveTo(rx, ry + (rh * 2) / 3)
  ctx.lineTo(rx + rw, ry + (rh * 2) / 3)
  ctx.stroke()

  // 4. Crisp border & corner handles
  ctx.strokeStyle = '#ffffff'
  ctx.lineWidth = 1.75
  ctx.strokeRect(rx + 0.5, ry + 0.5, Math.max(1, rw - 1), Math.max(1, rh - 1))

  const handleSize = 10
  const corners = [
    [rx, ry],
    [rx + rw, ry],
    [rx, ry + rh],
    [rx + rw, ry + rh],
  ]
  ctx.fillStyle = '#3b6fd8'
  ctx.strokeStyle = '#ffffff'
  ctx.lineWidth = 1.5
  for (const [cx, cy] of corners) {
    ctx.beginPath()
    ctx.rect(cx - handleSize / 2, cy - handleSize / 2, handleSize, handleSize)
    ctx.fill()
    ctx.stroke()
  }
  ctx.restore()
}

function hitTest(cssX: number, cssY: number): DragMode | null {
  const r = rect.value
  const rx = drawBox.x + r.x * drawBox.w
  const ry = drawBox.y + r.y * drawBox.h
  const rw = r.w * drawBox.w
  const rh = r.h * drawBox.h
  const tol = 14

  if (Math.hypot(cssX - rx, cssY - ry) <= tol) return 'nw'
  if (Math.hypot(cssX - (rx + rw), cssY - ry) <= tol) return 'ne'
  if (Math.hypot(cssX - rx, cssY - (ry + rh)) <= tol) return 'sw'
  if (Math.hypot(cssX - (rx + rw), cssY - (ry + rh)) <= tol) return 'se'
  if (cssX >= rx && cssX <= rx + rw && cssY >= ry && cssY <= ry + rh) return 'move'
  return null
}

function getCanvasPoint(e: PointerEvent) {
  const canvas = canvasEl.value
  if (!canvas) return { x: 0, y: 0 }
  const b = canvas.getBoundingClientRect()
  return { x: e.clientX - b.left, y: e.clientY - b.top }
}

function onPointerDown(e: PointerEvent) {
  if (e.button !== 0 || drawBox.w <= 0 || drawBox.h <= 0) return
  const pt = getCanvasPoint(e)
  const mode = hitTest(pt.x, pt.y)
  if (!mode) return
  e.preventDefault()
  drag = {
    mode,
    startX: pt.x,
    startY: pt.y,
    orig: { ...rect.value },
  }
  ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
}

function onPointerMove(e: PointerEvent) {
  const pt = getCanvasPoint(e)
  const canvas = canvasEl.value
  if (!drag) {
    if (canvas) {
      const m = hitTest(pt.x, pt.y)
      canvas.style.cursor =
        m === 'move'
          ? 'move'
          : m === 'nw' || m === 'se'
            ? 'nwse-resize'
            : m === 'ne' || m === 'sw'
              ? 'nesw-resize'
              : 'default'
    }
    return
  }

  const dxNorm = (pt.x - drag.startX) / drawBox.w
  const dyNorm = (pt.y - drag.startY) / drawBox.h
  const o = drag.orig
  const minSize = 0.08
  const locked = getLockedRatio()
  const imgRatio = imgNatural.value ? imgNatural.value.w / imgNatural.value.h : 1

  if (drag.mode === 'move') {
    rect.value = {
      x: Math.max(0, Math.min(1 - o.w, o.x + dxNorm)),
      y: Math.max(0, Math.min(1 - o.h, o.y + dyNorm)),
      w: o.w,
      h: o.h,
    }
    render()
    return
  }

  // Anchor opposite corner
  const anchorRight = o.x + o.w
  const anchorBottom = o.y + o.h
  let nx = o.x
  let ny = o.y
  let nw = o.w
  let nh = o.h

  if (drag.mode === 'se') {
    nw = Math.max(minSize, Math.min(1 - o.x, o.w + dxNorm))
    nh = Math.max(minSize, Math.min(1 - o.y, o.h + dyNorm))
    if (locked) {
      nh = (nw * imgRatio) / locked
      if (o.y + nh > 1) {
        nh = 1 - o.y
        nw = (nh * locked) / imgRatio
      }
    }
  } else if (drag.mode === 'sw') {
    nw = Math.max(minSize, Math.min(anchorRight, o.w - dxNorm))
    nh = Math.max(minSize, Math.min(1 - o.y, o.h + dyNorm))
    if (locked) {
      nh = (nw * imgRatio) / locked
      if (o.y + nh > 1) {
        nh = 1 - o.y
        nw = (nh * locked) / imgRatio
      }
    }
    nx = anchorRight - nw
  } else if (drag.mode === 'ne') {
    nw = Math.max(minSize, Math.min(1 - o.x, o.w + dxNorm))
    nh = Math.max(minSize, Math.min(anchorBottom, o.h - dyNorm))
    if (locked) {
      nh = (nw * imgRatio) / locked
      if (nh > anchorBottom) {
        nh = anchorBottom
        nw = (nh * locked) / imgRatio
      }
    }
    ny = anchorBottom - nh
  } else if (drag.mode === 'nw') {
    nw = Math.max(minSize, Math.min(anchorRight, o.w - dxNorm))
    nh = Math.max(minSize, Math.min(anchorBottom, o.h - dyNorm))
    if (locked) {
      nh = (nw * imgRatio) / locked
      if (nh > anchorBottom) {
        nh = anchorBottom
        nw = (nh * locked) / imgRatio
      }
    }
    nx = anchorRight - nw
    ny = anchorBottom - nh
  }

  rect.value = {
    x: Math.max(0, Math.min(1 - minSize, nx)),
    y: Math.max(0, Math.min(1 - minSize, ny)),
    w: Math.max(minSize, Math.min(1, nw)),
    h: Math.max(minSize, Math.min(1, nh)),
  }
  render()
}

function onPointerUp() {
  drag = null
}

function onWheel(e: WheelEvent) {
  if (!imgNatural.value) return
  e.preventDefault()
  const factor = e.deltaY > 0 ? 1.06 : 0.94
  const r = rect.value
  const cx = r.x + r.w / 2
  const cy = r.y + r.h / 2
  let nw = Math.max(0.08, Math.min(1, r.w * factor))
  let nh = Math.max(0.08, Math.min(1, r.h * factor))
  const locked = getLockedRatio()
  if (locked) {
    const imgRatio = imgNatural.value.w / imgNatural.value.h
    nh = (nw * imgRatio) / locked
    if (nh > 1) {
      nh = 1
      nw = Math.min(1, (nh * locked) / imgRatio)
    }
  }
  rect.value = {
    x: Math.max(0, Math.min(1 - nw, cx - nw / 2)),
    y: Math.max(0, Math.min(1 - nh, cy - nh / 2)),
    w: nw,
    h: nh,
  }
  render()
}

function loadSourceImage() {
  loadError.value = null
  rect.value = parseInitialRect(props.sourceInfo.crop_json)
  if (!props.sourceInfo.source_abs) {
    loadError.value = '未找到可供裁剪的封面原图'
    return
  }
  const img = new Image()
  img.onload = () => {
    loadedImg = img
    imgNatural.value = { w: img.naturalWidth, h: img.naturalHeight }
    render()
  }
  img.onerror = () => {
    loadError.value = '封面原图加载失败'
  }
  img.src = `${convertFileSrc(props.sourceInfo.source_abs)}?v=${props.coverVersion}`
}

function handleConfirm() {
  if (busy.value) return
  busy.value = true
  emit('apply', { ...rect.value })
}

function handleUseOriginal() {
  if (busy.value) return
  busy.value = true
  emit('apply', null)
}

function handleAutoCrop() {
  if (busy.value) return
  busy.value = true
  emit('autoCrop')
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    e.preventDefault()
    emit('close')
  } else if (e.key === 'Enter' && !busy.value && !loadError.value) {
    e.preventDefault()
    handleConfirm()
  }
}

watch(() => props.sourceInfo, loadSourceImage)

onMounted(() => {
  loadSourceImage()
  window.addEventListener('resize', render)
  window.addEventListener('keydown', onKeydown)
})

onBeforeUnmount(() => {
  window.removeEventListener('resize', render)
  window.removeEventListener('keydown', onKeydown)
})
</script>

<template>
  <div
    class="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4 sm:p-6"
    @click.self="emit('close')"
  >
    <div
      class="w-full max-w-3xl rounded-2xl border border-ds-subtle bg-ds-surface shadow-2xl flex flex-col overflow-hidden"
    >
      <!-- Header -->
      <header class="px-5 py-3.5 border-b border-ds-hairline flex items-center justify-between gap-3">
        <div class="flex items-center gap-2 min-w-0">
          <Crop class="w-4 h-4 text-ds-accent shrink-0" />
          <h2 class="text-sm font-semibold text-ds-primary truncate">调整封面裁剪 · {{ itemTitle }}</h2>
          <span
            v-if="imgNatural"
            class="text-[11px] font-mono text-ds-muted shrink-0"
          >
            {{ imgNatural.w }}×{{ imgNatural.h }}
          </span>
        </div>
        <button
          type="button"
          class="p-1.5 rounded-lg hover:bg-ds-hover text-ds-secondary hover:text-ds-primary transition"
          title="关闭 (Esc)"
          @click="emit('close')"
        >
          <X class="w-4 h-4" />
        </button>
      </header>

      <!-- Aspect Ratio Preset Bar -->
      <div class="px-5 py-2.5 border-b border-ds-hairline bg-ds-sidebar/50 flex flex-wrap items-center justify-between gap-2 text-xs">
        <div class="flex items-center gap-1.5">
          <span class="text-ds-muted mr-1">比例预设：</span>
          <button
            v-for="p in presets"
            :key="p.key"
            type="button"
            class="px-2.5 py-1 rounded-md border text-xs font-medium transition"
            :class="
              activePreset === p.key
                ? 'bg-[var(--accent-soft)] text-ds-accent border-ds-accent/40'
                : 'border-ds-subtle text-ds-secondary hover:text-ds-primary hover:bg-ds-hover'
            "
            @click="applyPreset(p.key)"
          >
            {{ p.label }}
          </button>
        </div>
        <span class="text-[11px] text-ds-muted">拖动选区或四角缩放 · 滚轮微调大小</span>
      </div>

      <!-- Canvas Viewport -->
      <div
        ref="containerEl"
        class="relative w-full h-[420px] bg-ds-inset flex items-center justify-center overflow-hidden select-none"
      >
        <div v-if="loadError" class="text-xs text-rose-400">
          {{ loadError }}
        </div>
        <canvas
          v-else
          ref="canvasEl"
          class="w-full h-full block touch-none"
          @pointerdown="onPointerDown"
          @pointermove="onPointerMove"
          @pointerup="onPointerUp"
          @pointercancel="onPointerUp"
          @wheel="onWheel"
        />
      </div>

      <!-- Footer Actions -->
      <footer class="px-5 py-3.5 border-t border-ds-hairline bg-ds-sidebar/40 flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <button
            type="button"
            class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-ds-subtle text-xs font-medium text-ds-secondary hover:text-ds-primary hover:bg-ds-hover transition disabled:opacity-50"
            :disabled="busy || Boolean(loadError)"
            @click="handleUseOriginal"
          >
            <RotateCcw class="w-3.5 h-3.5" />
            使用原图（不裁剪）
          </button>
          <button
            type="button"
            class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-ds-subtle text-xs font-medium text-ds-secondary hover:text-ds-primary hover:bg-ds-hover transition disabled:opacity-50"
            :disabled="busy || Boolean(loadError)"
            @click="handleAutoCrop"
          >
            <Sparkles class="w-3.5 h-3.5 text-amber-400" />
            重新自动计算
          </button>
        </div>

        <div class="flex items-center gap-2">
          <button
            type="button"
            class="px-3.5 py-1.5 rounded-lg text-xs font-medium text-ds-secondary hover:bg-ds-hover transition"
            @click="emit('close')"
          >
            取消
          </button>
          <button
            type="button"
            class="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-lg bg-ds-accent hover:bg-ds-accent-hover text-white text-xs font-semibold shadow-sm transition disabled:opacity-50"
            :disabled="busy || Boolean(loadError)"
            @click="handleConfirm"
          >
            <Check class="w-3.5 h-3.5" />
            确认裁剪
          </button>
        </div>
      </footer>
    </div>
  </div>
</template>
