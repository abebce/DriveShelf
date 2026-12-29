<script setup lang="ts">
import { computed, ref } from 'vue'
import { Star } from 'lucide-vue-next'

const props = withDefaults(
  defineProps<{
    modelValue: number | null
    readonly?: boolean
    size?: 'xs' | 'sm' | 'md' | 'lg'
    showLabel?: boolean
  }>(),
  {
    readonly: false,
    size: 'md',
    showLabel: false,
  },
)

const emit = defineEmits<{
  'update:modelValue': [value: number | null]
  change: [value: number | null]
}>()

const hoverValue = ref<number | null>(null)

const currentRounded = computed(() => {
  if (props.modelValue == null || props.modelValue <= 0) return 0
  return Math.max(1, Math.min(5, Math.round(props.modelValue)))
})

const displayValue = computed(() => hoverValue.value ?? currentRounded.value)

const sizeClass = computed(() => {
  switch (props.size) {
    case 'xs':
      return 'w-3.5 h-3.5'
    case 'sm':
      return 'w-4 h-4'
    case 'lg':
      return 'w-6 h-6'
    default:
      return 'w-5 h-5'
  }
})

const ratingTexts = ['未评分', '1 星 · 较差', '2 星 · 一般', '3 星 · 还行', '4 星 · 推荐', '5 星 · 神作']

function handleClick(star: number) {
  if (props.readonly) return
  const next = currentRounded.value === star ? null : star
  emit('update:modelValue', next)
  emit('change', next)
}
</script>

<template>
  <div
    class="inline-flex items-center gap-0.5"
    @mouseleave="hoverValue = null"
  >
    <button
      v-for="star in 5"
      :key="star"
      type="button"
      :disabled="readonly"
      class="transition-transform duration-150 focus:outline-none"
      :class="
        readonly
          ? 'cursor-default'
          : 'cursor-pointer hover:scale-110 active:scale-95 p-0.5'
      "
      :title="readonly ? undefined : currentRounded === star ? '点击取消评分' : `评为 ${star} 颗星`"
      @mouseenter="!readonly && (hoverValue = star)"
      @click.stop="handleClick(star)"
    >
      <Star
        :class="[
          sizeClass,
          star <= displayValue
            ? 'fill-amber-400 text-amber-400'
            : 'fill-transparent text-ds-muted/45 hover:text-amber-400/70',
        ]"
      />
    </button>

    <span
      v-if="showLabel"
      class="ml-2 text-xs font-medium"
      :class="displayValue > 0 ? 'text-amber-500 dark:text-amber-400' : 'text-ds-muted'"
    >
      {{ ratingTexts[displayValue] }}
    </span>
  </div>
</template>
