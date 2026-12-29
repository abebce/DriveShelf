<script setup lang="ts">
defineProps<{
  isDark?: boolean
}>()
</script>

<template>
  <!-- Classic Double-Ring Distressed Green Postmark Stamp (130px, -29px offset, -35deg, medium wear) -->
  <div
    class="pointer-events-none select-none absolute z-[5]"
    :class="isDark ? 'mix-blend-normal' : 'mix-blend-multiply'"
    :style="{
      top: '-29px',
      right: '-29px',
      width: '130px',
      height: '130px',
      transform: 'rotate(-35deg)',
      opacity: 0.92,
      borderRadius: '999px',
      background: isDark
        ? 'radial-gradient(circle, rgba(24,28,36,0.55) 0%, rgba(24,28,36,0.18) 65%, transparent 100%)'
        : 'radial-gradient(circle, rgba(255,252,244,0.62) 0%, rgba(255,252,244,0.18) 68%, transparent 100%)',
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
          :stroke="isDark ? '#4ade80' : '#1f7a4c'"
          stroke-width="4.2"
        />
        <circle
          cx="60"
          cy="60"
          r="45"
          fill="none"
          :stroke="isDark ? '#4ade80' : '#1f7a4c'"
          stroke-width="1.6"
        />
        <line
          x1="15"
          y1="43"
          x2="105"
          y2="43"
          :stroke="isDark ? '#4ade80' : '#1f7a4c'"
          stroke-width="1.5"
          opacity="0.8"
        />
        <line
          x1="15"
          y1="77"
          x2="105"
          y2="77"
          :stroke="isDark ? '#4ade80' : '#1f7a4c'"
          stroke-width="1.5"
          opacity="0.8"
        />
        <text
          x="60"
          y="66"
          text-anchor="middle"
          :fill="isDark ? '#4ade80' : '#1f7a4c'"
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
          :fill="isDark ? '#4ade80' : '#1f7a4c'"
          font-size="8.5"
          font-weight="800"
          letter-spacing="1.6"
          opacity="0.85"
        >
          CLEARED
        </text>
        <text
          x="60"
          y="92"
          text-anchor="middle"
          :fill="isDark ? '#4ade80' : '#1f7a4c'"
          font-size="8.5"
          font-weight="800"
          letter-spacing="1.4"
          opacity="0.8"
        >
          ★ ★ ★
        </text>
      </svg>
    </div>
  </div>
</template>
