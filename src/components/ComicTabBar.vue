<script setup lang="ts">
import { computed } from 'vue'
import { BookOpen, Maximize2, X } from 'lucide-vue-next'
import type { ComicTab, ComicTabGroup } from '../types'
import { buildTabStripSegments, tabGroupColorMeta } from '../utils/tabs'

const props = defineProps<{
  tabs: ComicTab[]
  groups: ComicTabGroup[]
  activeTabId: string | null
}>()

const emit = defineEmits<{
  restore: [tabId?: string]
  closeTab: [tabId: string]
  closeAll: []
}>()

const segments = computed(() => buildTabStripSegments(props.tabs, props.groups))
</script>

<template>
  <div class="shrink-0 h-11 px-4 border-t border-ds-subtle bg-ds-surface/95 backdrop-blur-sm flex items-center gap-2 select-none">
    <div class="flex items-center gap-1.5 text-[11px] font-medium text-ds-secondary shrink-0">
      <BookOpen class="w-3.5 h-3.5 text-ds-accent" />
      <span>阅读中 ({{ tabs.length }})</span>
    </div>

    <div class="flex-1 min-w-0 flex items-center gap-1.5 overflow-x-auto no-scrollbar">
      <template v-for="seg in segments" :key="seg.kind === 'group' ? seg.group.id : seg.tab.id">
        <div
          v-if="seg.kind === 'group'"
          class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-lg border border-ds-hairline bg-ds-inset shrink-0"
        >
          <span
            class="w-2 h-2 rounded-full shrink-0"
            :class="tabGroupColorMeta(seg.group.color).dotClass"
            :title="seg.group.name"
          />
          <span class="text-[10px] font-medium text-ds-secondary max-w-[80px] truncate">{{ seg.group.name }}</span>
          <button
            v-for="tab in seg.tabs"
            :key="tab.id"
            type="button"
            class="inline-flex items-center gap-1 px-2 py-0.5 rounded text-[11px] max-w-[140px] transition"
            :class="
              tab.id === activeTabId
                ? 'bg-[var(--accent-soft)] text-ds-accent font-medium'
                : 'text-ds-primary hover:bg-ds-hover'
            "
            @click="emit('restore', tab.id)"
          >
            <span class="truncate">{{ tab.manifest.title }}</span>
            <X class="w-3 h-3 opacity-60 hover:opacity-100 shrink-0" @click.stop="emit('closeTab', tab.id)" />
          </button>
        </div>

        <button
          v-else
          type="button"
          class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg border text-[11px] max-w-[170px] shrink-0 transition"
          :class="
            seg.tab.id === activeTabId
              ? 'border-ds-accent/40 bg-[var(--accent-soft)] text-ds-accent font-medium'
              : 'border-ds-hairline bg-ds-inset text-ds-primary hover:bg-ds-hover'
          "
          @click="emit('restore', seg.tab.id)"
        >
          <span class="truncate">{{ seg.tab.manifest.title }}</span>
          <X class="w-3 h-3 opacity-60 hover:opacity-100 shrink-0" @click.stop="emit('closeTab', seg.tab.id)" />
        </button>
      </template>
    </div>

    <div class="flex items-center gap-1 shrink-0">
      <button
        type="button"
        class="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-ds-accent hover:bg-ds-accent-hover text-white text-[11px] font-medium transition"
        @click="emit('restore')"
      >
        <Maximize2 class="w-3 h-3" />
        回到阅读
      </button>
      <button
        type="button"
        class="p-1 rounded-md text-ds-muted hover:text-rose-500 hover:bg-ds-hover transition"
        title="关闭全部阅读标签"
        @click="emit('closeAll')"
      >
        <X class="w-3.5 h-3.5" />
      </button>
    </div>
  </div>
</template>
