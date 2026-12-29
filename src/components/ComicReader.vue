<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue'
import {
  ChevronDown,
  ChevronRight,
  FolderPlus,
  Library,
  Plus,
  Trash2,
  Ungroup,
  X,
} from 'lucide-vue-next'
import ComicReaderPane from './ComicReaderPane.vue'
import type { ComicProgress, ComicTab, ComicTabGroup, ComicTabGroupColor } from '../types'
import { reorderWithinList } from '../utils/format'
import { buildTabStripSegments, TAB_GROUP_COLORS, tabGroupColorMeta } from '../utils/tabs'

const props = defineProps<{
  tabs: ComicTab[]
  groups: ComicTabGroup[]
  activeTabId: string | null
  minimized: boolean
}>()

const emit = defineEmits<{
  switchTab: [tabId: string]
  closeTab: [tabId: string]
  closeOtherTabs: [tabId: string]
  minimize: []
  closeAll: []
  reorderTabs: [orderedIds: string[]]
  createGroup: [tabIds: string[], name?: string, color?: ComicTabGroupColor]
  assignGroup: [tabId: string, groupId: string | null]
  updateGroup: [groupId: string, patch: Partial<Pick<ComicTabGroup, 'name' | 'color' | 'collapsed'>>]
  toggleGroupCollapse: [groupId: string]
  ungroup: [groupId: string]
  closeGroup: [groupId: string]
  saveProgress: [itemId: string, progress: ComicProgress]
}>()

const segments = computed(() => buildTabStripSegments(props.tabs, props.groups))

// Tab context menu state
const tabMenu = ref<{ tabId: string; x: number; y: number } | null>(null)
// Group popover editor state
const groupMenu = ref<{ groupId: string; x: number; y: number } | null>(null)
const groupNameDraft = ref('')

const tabMenuTarget = computed(() =>
  tabMenu.value ? props.tabs.find((t) => t.id === tabMenu.value!.tabId) ?? null : null,
)
const groupMenuTarget = computed(() =>
  groupMenu.value ? props.groups.find((g) => g.id === groupMenu.value!.groupId) ?? null : null,
)

function openTabMenu(tabId: string, e: MouseEvent) {
  e.preventDefault()
  groupMenu.value = null
  const x = Math.min(e.clientX, window.innerWidth - 210)
  const y = Math.min(e.clientY + 4, window.innerHeight - 260)
  tabMenu.value = { tabId, x: Math.max(8, x), y: Math.max(8, y) }
}

function openGroupMenu(group: ComicTabGroup, e: MouseEvent) {
  e.preventDefault()
  tabMenu.value = null
  groupNameDraft.value = group.name
  const x = Math.min(e.clientX, window.innerWidth - 230)
  const y = Math.min(e.clientY + 4, window.innerHeight - 240)
  groupMenu.value = { groupId: group.id, x: Math.max(8, x), y: Math.max(8, y) }
}

function closeMenus() {
  tabMenu.value = null
  groupMenu.value = null
}

function handleCreateNewGroupForTab(tabId: string) {
  emit('createGroup', [tabId])
  closeMenus()
}

function commitGroupName() {
  if (!groupMenuTarget.value) return
  emit('updateGroup', groupMenuTarget.value.id, { name: groupNameDraft.value })
}

// Pointer drag-to-reorder across tabs
const dragTabId = ref<string | null>(null)
const dropTabId = ref<string | null>(null)
let dragStartX = 0
let dragActivated = false
let dragJustFinished = false
let pendingTabId: string | null = null

function startTabDrag(tabId: string, e: PointerEvent) {
  if (e.button !== 0) return
  pendingTabId = tabId
  dragStartX = e.clientX
  dragActivated = false
  window.addEventListener('pointermove', onTabPointerMove)
  window.addEventListener('pointerup', onTabPointerUp)
  window.addEventListener('pointercancel', onTabPointerUp)
}

function onTabPointerMove(e: PointerEvent) {
  if (!pendingTabId) return
  if (!dragActivated) {
    if (Math.abs(e.clientX - dragStartX) < 5) return
    dragActivated = true
    dragTabId.value = pendingTabId
    closeMenus()
  }
  const el = document.elementFromPoint(e.clientX, e.clientY)?.closest('[data-comic-tab-id]') as HTMLElement | null
  if (el?.dataset.comicTabId) {
    dropTabId.value = el.dataset.comicTabId
  }
}

function onTabPointerUp() {
  window.removeEventListener('pointermove', onTabPointerMove)
  window.removeEventListener('pointerup', onTabPointerUp)
  window.removeEventListener('pointercancel', onTabPointerUp)

  if (dragActivated && dragTabId.value && dropTabId.value && dragTabId.value !== dropTabId.value) {
    const fromIdx = props.tabs.findIndex((t) => t.id === dragTabId.value)
    const toIdx = props.tabs.findIndex((t) => t.id === dropTabId.value)
    if (fromIdx >= 0 && toIdx >= 0) {
      const targetTab = props.tabs[toIdx]
      const reordered = reorderWithinList(props.tabs, fromIdx, toIdx)
      emit('reorderTabs', reordered.map((t) => t.id))
      // 拖到某个分组的标签上时，自动加入该组合
      if (targetTab && targetTab.groupId !== props.tabs[fromIdx].groupId) {
        emit('assignGroup', dragTabId.value, targetTab.groupId)
      }
    }
    dragJustFinished = true
    window.setTimeout(() => {
      dragJustFinished = false
    }, 100)
  }

  pendingTabId = null
  dragTabId.value = null
  dropTabId.value = null
  dragActivated = false
}

function handleTabClick(tabId: string) {
  if (dragJustFinished) return
  emit('switchTab', tabId)
}

onBeforeUnmount(() => {
  window.removeEventListener('pointermove', onTabPointerMove)
  window.removeEventListener('pointerup', onTabPointerUp)
  window.removeEventListener('pointercancel', onTabPointerUp)
})
</script>

<template>
  <div
    v-show="!minimized"
    class="fixed inset-0 z-50 bg-[#0d0e11] text-[#edeff3] flex flex-col select-none"
  >
    <!-- Browser-Style Top Tab Strip -->
    <div class="h-10 px-2 bg-[#0a0b0e] border-b border-white/[0.08] flex items-center gap-1 shrink-0 relative z-30">
      <div class="flex-1 min-w-0 flex items-center gap-1 overflow-x-auto no-scrollbar">
        <template v-for="seg in segments" :key="seg.kind === 'group' ? seg.group.id : seg.tab.id">
          <!-- Colored Collapsible Tab Group -->
          <div
            v-if="seg.kind === 'group'"
            class="flex items-center gap-1 shrink-0 rounded-t-lg px-1 pt-0.5 bg-white/[0.03] border border-b-0 border-white/[0.07]"
          >
            <button
              type="button"
              class="inline-flex items-center gap-1 px-2 py-1 rounded-md border text-[11px] font-medium transition max-w-[140px] shrink-0"
              :class="tabGroupColorMeta(seg.group.color).chipClass"
              :title="`${seg.group.name}（点击折叠/展开 · 右键改名或换色）`"
              @click="emit('toggleGroupCollapse', seg.group.id)"
              @contextmenu="openGroupMenu(seg.group, $event)"
            >
              <span class="w-1.5 h-1.5 rounded-full shrink-0" :class="tabGroupColorMeta(seg.group.color).dotClass" />
              <span class="truncate">{{ seg.group.name }}</span>
              <span class="text-[10px] opacity-70 font-mono">{{ seg.tabs.length }}</span>
              <ChevronRight v-if="seg.group.collapsed" class="w-3 h-3 shrink-0 opacity-75" />
              <ChevronDown v-else class="w-3 h-3 shrink-0 opacity-75" />
            </button>

            <template v-if="!seg.group.collapsed">
              <div
                v-for="tab in seg.tabs"
                :key="tab.id"
                :data-comic-tab-id="tab.id"
                class="group relative flex items-center gap-1.5 h-7 pl-2.5 pr-1.5 rounded-t-md border-t-2 max-w-[190px] min-w-[96px] cursor-pointer transition shrink-0"
                :class="[
                  tabGroupColorMeta(seg.group.color).ringClass,
                  tab.id === activeTabId
                    ? 'bg-[#14161a] text-white'
                    : 'bg-white/[0.04] text-[#a7b0be] hover:bg-white/[0.08] hover:text-white',
                  dragTabId === tab.id ? 'opacity-40' : '',
                  dropTabId === tab.id && dragTabId && dragTabId !== tab.id ? 'ring-1 ring-[#4c8bf5]' : '',
                ]"
                :title="`${tab.manifest.title}（右键分组 · 拖动排序）`"
                @pointerdown="startTabDrag(tab.id, $event)"
                @click="handleTabClick(tab.id)"
                @contextmenu="openTabMenu(tab.id, $event)"
              >
                <span class="text-[11px] truncate flex-1">{{ tab.manifest.title }}</span>
                <button
                  type="button"
                  class="p-0.5 rounded hover:bg-white/[0.14] text-[#8d96a5] hover:text-white opacity-70 group-hover:opacity-100 shrink-0"
                  title="关闭标签"
                  @pointerdown.stop
                  @click.stop="emit('closeTab', tab.id)"
                >
                  <X class="w-3 h-3" />
                </button>
              </div>
            </template>
          </div>

          <!-- Standalone Tab -->
          <div
            v-else
            :data-comic-tab-id="seg.tab.id"
            class="group relative flex items-center gap-1.5 h-8 pl-3 pr-1.5 rounded-t-lg border border-b-0 max-w-[210px] min-w-[110px] cursor-pointer transition shrink-0"
            :class="[
              seg.tab.id === activeTabId
                ? 'bg-[#14161a] border-white/[0.12] text-white'
                : 'bg-transparent border-transparent text-[#a7b0be] hover:bg-white/[0.06] hover:text-white',
              dragTabId === seg.tab.id ? 'opacity-40' : '',
              dropTabId === seg.tab.id && dragTabId && dragTabId !== seg.tab.id ? 'ring-1 ring-[#4c8bf5]' : '',
            ]"
            :title="`${seg.tab.manifest.title}（右键加入组合 · 拖动排序）`"
            @pointerdown="startTabDrag(seg.tab.id, $event)"
            @click="handleTabClick(seg.tab.id)"
            @contextmenu="openTabMenu(seg.tab.id, $event)"
          >
            <span class="text-[11px] font-medium truncate flex-1">{{ seg.tab.manifest.title }}</span>
            <button
              type="button"
              class="p-0.5 rounded hover:bg-white/[0.14] text-[#8d96a5] hover:text-white opacity-70 group-hover:opacity-100 shrink-0"
              title="关闭标签"
              @pointerdown.stop
              @click.stop="emit('closeTab', seg.tab.id)"
            >
              <X class="w-3 h-3" />
            </button>
          </div>
        </template>

        <!-- New Tab (+) Button: returns to bookshelf keeping open tabs alive -->
        <button
          type="button"
          class="ml-0.5 w-7 h-7 rounded-md inline-flex items-center justify-center text-[#989fab] hover:text-white hover:bg-white/[0.1] transition shrink-0"
          title="返回书架新开一本漫画标签（保留当前已打开标签）"
          @click="emit('minimize')"
        >
          <Plus class="w-4 h-4" />
        </button>
      </div>

      <!-- Right Actions: Back to Shelf / Close All -->
      <div class="flex items-center gap-1 shrink-0 pl-2 border-l border-white/[0.08]">
        <button
          type="button"
          class="inline-flex items-center gap-1 px-2.5 h-7 rounded-md text-[11px] font-medium text-[#c5ccd8] hover:text-white hover:bg-white/[0.09] transition"
          title="收起到书架底部（Esc），不关闭已打开的漫画"
          @click="emit('minimize')"
        >
          <Library class="w-3.5 h-3.5" />
          <span class="hidden sm:inline">返回书架</span>
        </button>
        <button
          type="button"
          class="p-1.5 rounded-md hover:bg-rose-500/20 text-[#989fab] hover:text-rose-300 transition"
          title="关闭全部标签并退出阅读器"
          @click="emit('closeAll')"
        >
          <X class="w-4 h-4" />
        </button>
      </div>
    </div>

    <!-- Keep-alive Reader Panes (Zero Reload / Preserved Scroll Position!) -->
    <ComicReaderPane
      v-for="tab in tabs"
      :key="tab.id"
      v-show="tab.id === activeTabId"
      :manifest="tab.manifest"
      :initial-progress="tab.progress"
      :jump-seq="tab.jumpSeq"
      :active="!minimized && tab.id === activeTabId"
      @save-progress="(p) => emit('saveProgress', tab.id, p)"
      @minimize="emit('minimize')"
    />

    <!-- Backdrop for Context Menus -->
    <div v-if="tabMenu || groupMenu" class="fixed inset-0 z-40" @click="closeMenus" />

    <!-- Tab Right-Click Menu -->
    <div
      v-if="tabMenu && tabMenuTarget"
      class="fixed z-50 w-52 rounded-xl border border-white/[0.14] bg-[#1a1d23] shadow-2xl p-1.5 text-xs space-y-0.5"
      :style="{ left: `${tabMenu.x}px`, top: `${tabMenu.y}px` }"
    >
      <button
        type="button"
        class="w-full px-2.5 py-2 rounded-lg text-left flex items-center gap-2 text-[#dce2ee] hover:bg-white/[0.08] transition"
        @click="handleCreateNewGroupForTab(tabMenuTarget.id)"
      >
        <FolderPlus class="w-3.5 h-3.5 text-sky-400" />
        加入新组合
      </button>

      <template v-if="groups.length > 0">
        <div class="px-2.5 pt-1.5 pb-0.5 text-[10px] text-[#7f8899]">移到已有组合</div>
        <button
          v-for="g in groups"
          :key="g.id"
          type="button"
          class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 text-[#d0d5df] hover:bg-white/[0.08] transition"
          @click="emit('assignGroup', tabMenuTarget.id, g.id); closeMenus()"
        >
          <span class="w-2 h-2 rounded-full shrink-0" :class="tabGroupColorMeta(g.color).dotClass" />
          <span class="truncate flex-1">{{ g.name }}</span>
          <span v-if="tabMenuTarget.groupId === g.id" class="text-[10px] text-sky-400">当前</span>
        </button>
      </template>

      <button
        v-if="tabMenuTarget.groupId"
        type="button"
        class="w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2 text-[#d0d5df] hover:bg-white/[0.08] transition"
        @click="emit('assignGroup', tabMenuTarget.id, null); closeMenus()"
      >
        <Ungroup class="w-3.5 h-3.5 text-[#989fab]" />
        移出组合
      </button>

      <div class="my-1 border-t border-white/[0.08]" />

      <button
        type="button"
        class="w-full px-2.5 py-1.5 rounded-lg text-left text-[#d0d5df] hover:bg-white/[0.08] disabled:opacity-35 transition"
        :disabled="tabs.length <= 1"
        @click="emit('closeOtherTabs', tabMenuTarget.id); closeMenus()"
      >
        关闭其他标签
      </button>
      <button
        type="button"
        class="w-full px-2.5 py-1.5 rounded-lg text-left text-rose-300 hover:bg-rose-500/15 transition"
        @click="emit('closeTab', tabMenuTarget.id); closeMenus()"
      >
        关闭此标签
      </button>
    </div>

    <!-- Group Right-Click Menu -->
    <div
      v-if="groupMenu && groupMenuTarget"
      class="fixed z-50 w-56 rounded-xl border border-white/[0.14] bg-[#1a1d23] shadow-2xl p-2.5 text-xs space-y-2.5"
      :style="{ left: `${groupMenu.x}px`, top: `${groupMenu.y}px` }"
    >
      <div class="space-y-1">
        <div class="text-[10px] text-[#7f8899]">组合名称</div>
        <input
          v-model="groupNameDraft"
          class="w-full px-2.5 py-1.5 rounded-lg border border-white/[0.14] bg-[#111318] text-xs text-white focus:outline-none focus:border-sky-400"
          @input="commitGroupName"
          @keydown.enter.prevent="commitGroupName(); closeMenus()"
        />
      </div>

      <div class="space-y-1">
        <div class="text-[10px] text-[#7f8899]">组合颜色</div>
        <div class="flex items-center gap-2">
          <button
            v-for="c in TAB_GROUP_COLORS"
            :key="c.key"
            type="button"
            class="w-5 h-5 rounded-full transition ring-offset-2 ring-offset-[#1a1d23]"
            :class="[c.dotClass, groupMenuTarget.color === c.key ? 'ring-2 ring-white scale-110' : 'opacity-75 hover:opacity-100']"
            :title="c.label"
            @click="emit('updateGroup', groupMenuTarget.id, { color: c.key })"
          />
        </div>
      </div>

      <div class="pt-1 border-t border-white/[0.08] space-y-0.5">
        <button
          type="button"
          class="w-full px-2 py-1.5 rounded-lg text-left flex items-center gap-2 text-[#d0d5df] hover:bg-white/[0.08] transition"
          @click="emit('ungroup', groupMenuTarget.id); closeMenus()"
        >
          <Ungroup class="w-3.5 h-3.5" />
          解散组合（保留标签）
        </button>
        <button
          type="button"
          class="w-full px-2 py-1.5 rounded-lg text-left flex items-center gap-2 text-rose-300 hover:bg-rose-500/15 transition"
          @click="emit('closeGroup', groupMenuTarget.id); closeMenus()"
        >
          <Trash2 class="w-3.5 h-3.5" />
          关闭整组标签
        </button>
      </div>
    </div>
  </div>
</template>
