<script setup lang="ts">
defineProps<{
  isDark?: boolean
}>()
</script>

<template>
  <!-- Classic Double-Ring Distressed Deep-Green Postmark Stamp (130px, -29px offset, -35deg, medium wear) -->
  <div
    class="pointer-events-none select-none absolute z-[5]"
    :class="isDark ? 'mix-blend-normal' : 'mix-blend-multiply'"
    :style="{
      top: '-29px',
      right: '-29px',
      width: '130px',
      height: '130px',
      transform: 'rotate(-35deg)',
      opacity: 0.95,
      borderRadius: '999px',
      background: isDark
        ? 'radial-gradient(circle, rgba(20,24,32,0.58) 0%, rgba(20,24,32,0.20) 65%, transparent 100%)'
        : 'radial-gradient(circle, rgba(255,252,244,0.65) 0%, rgba(255,252,244,0.20) 68%, transparent 100%)',
    }"
    aria-hidden="true"
  >
    <div class="w-full h-full" style="filter: url(#ds-stamp-distress-med)">
      <svg viewBox="0 0 120 120" class="w-full h-full">
        <circle
          cx="60"
          cy="60"
          r="52"
          fill="none"
          :stroke="isDark ? '#22a858' : '#0f4d2e'"
          stroke-width="4.4"
        />
        <circle
          cx="60"
          cy="60"
          r="45"
          fill="none"
          :stroke="isDark ? '#22a858' : '#0f4d2e'"
          stroke-width="1.7"
        />
        <line
          x1="15"
          y1="43"
          x2="105"
          y2="43"
          :stroke="isDark ? '#22a858' : '#0f4d2e'"
          stroke-width="1.6"
          opacity="0.85"
        />
        <line
          x1="15"
          y1="77"
          x2="105"
          y2="77"
          :stroke="isDark ? '#22a858' : '#0f4d2e'"
          stroke-width="1.6"
          opacity="0.85"
        />
        <text
          x="60"
          y="66"
          text-anchor="middle"
          :fill="isDark ? '#22a858' : '#0f4d2e'"
          font-size="21"
          font-weight="900"
          letter-spacing="2.5"
        >
          已通关
        </text>
        <text
          x="60"
          y="34"
          text-anchor="middle"
          :fill="isDark ? '#22a858' : '#0f4d2e'"
          font-size="8.5"
          font-weight="800"
          letter-spacing="1.6"
          opacity="0.9"
        >
          CLEARED
        </text>
        <text
          x="60"
          y="92"
          text-anchor="middle"
          :fill="isDark ? '#22a858' : '#0f4d2e'"
          font-size="8.5"
          font-weight="800"
          letter-spacing="1.4"
          opacity="0.85"
        >
          ★ ★ ★
        </text>
      </svg>
    </div>
  </div>
</template>
