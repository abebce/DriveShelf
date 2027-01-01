<script setup lang="ts">
import { onMounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import {
  AlertTriangle,
  Archive,
  FolderOpen,
  FolderPlus,
  Layers,
  RefreshCw,
  Save,
  Trash2,
} from 'lucide-vue-next'
import { useLibraryStore } from '../stores/library'
import type { AppConfig, BackupInfo, MediaType, MissingItemSummary } from '../types'
import { formatBytes, MEDIA_LABELS } from '../utils/format'

const store = useLibraryStore()

const newName = ref('')
const newType = ref<MediaType>('game')
const newPath = ref('')
const form = ref<AppConfig>({ ...store.config })

const backupInfo = ref<BackupInfo | null>(null)
const backingUp = ref(false)
const missingItems = ref<MissingItemSummary[]>([])
const loadingMissing = ref(false)
const cleaningMissing = ref(false)
const showMissingList = ref(false)
const confirmCleanAll = ref(false)

async function loadMaintenanceInfo() {
  loadingMissing.value = true
  try {
    const [bInfo, mList] = await Promise.all([
      invoke<BackupInfo>('get_backup_info'),
      invoke<MissingItemSummary[]>('list_missing_items'),
    ])
    backupInfo.value = bInfo
    missingItems.value = mList
  } catch (e) {
    store.showToast(`读取维护信息失败: ${String(e)}`, 'error')
  } finally {
    loadingMissing.value = false
  }
}

async function handleManualBackup() {
  backingUp.value = true
  try {
    backupInfo.value = await invoke<BackupInfo>('create_manual_backup')
    store.showToast('已创建手动数据库快照', 'success')
  } catch (e) {
    store.showToast(`备份失败: ${String(e)}`, 'error')
  } finally {
    backingUp.value = false
  }
}

async function handleOpenBackups() {
  try {
    await invoke('open_backups_folder')
  } catch (e) {
    store.showToast(`打开备份目录失败: ${String(e)}`, 'error')
  }
}

async function handleCleanOneMissing(item: MissingItemSummary) {
  cleaningMissing.value = true
  try {
    const count = await invoke<number>('cleanup_missing_items', { itemIds: [item.id] })
    store.showToast(`已清理 ${count} 条失效记录（未触碰硬盘文件）`, 'success')
    await loadMaintenanceInfo()
  } catch (e) {
    store.showToast(`清理失败: ${String(e)}`, 'error')
  } finally {
    cleaningMissing.value = false
  }
}

async function handleCleanAllMissing() {
  cleaningMissing.value = true
  try {
    const count = await invoke<number>('cleanup_missing_items', { itemIds: null })
    confirmCleanAll.value = false
    showMissingList.value = false
    store.showToast(`已清理 ${count} 条失效记录（清理前已自动快照备份）`, 'success')
    await loadMaintenanceInfo()
  } catch (e) {
    store.showToast(`批量清理失败: ${String(e)}`, 'error')
  } finally {
    cleaningMissing.value = false
  }
}

function formatTime(unixSec: number | null | undefined): string {
  if (!unixSec) return '暂无'
  return new Date(unixSec * 1000).toLocaleString('zh-CN', { hour12: false })
}

onMounted(() => {
  loadMaintenanceInfo()
})

watch(
  () => store.config,
  (val) => {
    form.value = { ...val }
  },
  { deep: true },
)

async function pickFolder() {
  const selected = await open({
    directory: true,
    multiple: false,
    title: '选择资源库文件夹（支持跨盘符，自动绑定卷序列号）',
  })
  if (typeof selected === 'string') {
    newPath.value = selected
    if (!newName.value.trim()) {
      const parts = selected.split(/[/\\]/)
      newName.value = parts[parts.length - 1] || '新资源库'
    }
  }
}

async function pickExecutable(
  field: 'video_player_path' | 'locale_emulator_path' | 'seven_zip_path' | 'ffmpeg_path',
  title: string,
) {
  const selected = await open({
    directory: false,
    multiple: false,
    title,
    filters: [{ name: '可执行文件', extensions: ['exe', 'bat', 'cmd'] }],
  })
  if (typeof selected === 'string') {
    form.value[field] = selected
  }
}

async function handleAddLib() {
  if (!newName.value.trim() || !newPath.value.trim()) {
    store.showToast('请填写名称并选择目录', 'error')
    return
  }
  await store.addLibrary(newName.value.trim(), newType.value, newPath.value.trim())
  newName.value = ''
  newPath.value = ''
}
</script>

<template>
  <div class="flex-1 overflow-y-auto select-text">
    <div class="p-6 space-y-8 max-w-4xl">
    <!-- Environment -->
    <section class="space-y-2.5">
      <h2 class="text-xs font-semibold text-ds-secondary">环境</h2>
      <div
        v-if="store.envInfo"
        class="divide-y divide-ds-hairline border-y border-ds-hairline text-xs"
      >
        <div class="py-2.5 flex items-center justify-between gap-4">
          <span class="text-ds-muted">模式</span>
          <span class="text-ds-primary">{{ store.envInfo.is_portable ? '便携' : '本地' }}</span>
        </div>
        <div class="py-2.5 flex items-center justify-between gap-4">
          <span class="text-ds-muted shrink-0">程序</span>
          <span class="font-mono text-ds-secondary truncate">{{ store.envInfo.exe_dir }}</span>
        </div>
        <div class="py-2.5 flex items-center justify-between gap-4">
          <span class="text-ds-muted shrink-0">数据库</span>
          <span class="font-mono text-ds-secondary truncate">{{ store.envInfo.db_path }}</span>
        </div>
        <div class="py-2.5 flex flex-wrap items-center gap-x-6 gap-y-1 text-[11px] text-ds-muted">
          <span>7-Zip：{{ store.envInfo.seven_zip_found ?? '未检测到' }}</span>
          <span>FFmpeg：{{ store.envInfo.ffmpeg_found ?? '未检测到' }}</span>
          <span>播放器：{{ store.envInfo.video_player_found ?? '系统默认' }}</span>
        </div>
      </div>
    </section>

    <!-- Display -->
    <section class="space-y-2.5">
      <h2 class="text-xs font-semibold text-ds-secondary">显示</h2>
      <div class="border-y border-ds-hairline py-3 flex items-center justify-between gap-4">
        <span class="text-sm text-ds-primary">游戏 / ASMR 列数</span>
        <div class="inline-flex rounded-md bg-ds-inset p-0.5 shrink-0" role="group" aria-label="每行卡片数量">
          <button
            type="button"
            class="px-3 py-1 rounded text-xs font-medium whitespace-nowrap transition-colors"
            :class="
              store.landscapeColumns === 4
                ? 'bg-ds-surface text-ds-primary shadow-sm'
                : 'text-ds-muted hover:text-ds-primary'
            "
            @click="store.setLandscapeColumns(4)"
          >
            4 列
          </button>
          <button
            type="button"
            class="px-3 py-1 rounded text-xs font-medium whitespace-nowrap transition-colors"
            :class="
              store.landscapeColumns === 5
                ? 'bg-ds-surface text-ds-primary shadow-sm'
                : 'text-ds-muted hover:text-ds-primary'
            "
            @click="store.setLandscapeColumns(5)"
          >
            5 列
          </button>
        </div>
      </div>
    </section>

    <!-- Maintenance -->
    <section class="space-y-2.5">
      <h2 class="text-xs font-semibold text-ds-secondary">维护</h2>
      <div class="divide-y divide-ds-hairline border-y border-ds-hairline">
        <div class="py-3.5 flex items-center justify-between gap-4">
          <span class="text-sm text-ds-primary">扫描与整理</span>
          <div class="flex items-center gap-2 shrink-0">
            <button
              type="button"
              class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-ds-hairline hover:border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition-colors"
              @click="store.showVolumeGroupModal = true"
            >
              <Layers class="w-3.5 h-3.5 text-ds-secondary" aria-hidden="true" />
              识别漫画分卷
            </button>
            <button
              type="button"
              class="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-md ds-btn-primary text-xs font-medium disabled:opacity-55 transition-colors"
              :disabled="store.scanning"
              @click="store.scanAll()"
            >
              <RefreshCw class="w-3.5 h-3.5" :class="store.scanning ? 'animate-spin' : ''" aria-hidden="true" />
              {{ store.scanning ? '刷新中…' : '刷新全部' }}
            </button>
          </div>
        </div>

        <div class="py-3.5 flex items-center justify-between gap-4">
          <div class="space-y-0.5 min-w-0">
            <div class="text-sm text-ds-primary flex items-center gap-2">
              <Archive class="w-3.5 h-3.5 text-ds-muted" aria-hidden="true" />
              数据库备份
            </div>
            <p v-if="backupInfo" class="text-[11px] text-ds-muted ds-num truncate">
              {{ backupInfo.count }} 份 · {{ formatBytes(backupInfo.total_size) }} · {{ formatTime(backupInfo.latest_mtime) }}
            </p>
            <p v-else class="text-[11px] text-ds-muted">读取中…</p>
          </div>
          <div class="flex items-center gap-2 shrink-0">
            <button
              type="button"
              class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-ds-hairline hover:border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition-colors disabled:opacity-55"
              :disabled="backingUp"
              @click="handleManualBackup"
            >
              <Save class="w-3.5 h-3.5 text-ds-secondary" aria-hidden="true" />
              {{ backingUp ? '备份中…' : '备份' }}
            </button>
            <button
              type="button"
              class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-ds-hairline hover:border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition-colors"
              @click="handleOpenBackups"
            >
              <FolderOpen class="w-3.5 h-3.5 text-ds-secondary" aria-hidden="true" />
              目录
            </button>
          </div>
        </div>

        <div class="py-3.5 space-y-3">
          <div class="flex items-center justify-between gap-4">
            <div class="text-sm text-ds-primary flex items-center gap-2">
              <AlertTriangle
                class="w-3.5 h-3.5"
                :class="missingItems.length > 0 ? 'text-amber-500' : 'text-emerald-500'"
                aria-hidden="true"
              />
              <span>缺失记录</span>
              <span class="text-xs font-mono text-ds-muted tabular-nums">
                {{ loadingMissing ? '…' : missingItems.length }}
              </span>
            </div>
            <div class="flex items-center gap-2 shrink-0">
              <button
                v-if="missingItems.length > 0"
                type="button"
                class="px-3 py-1.5 rounded-md border border-ds-hairline hover:border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition-colors"
                @click="showMissingList = !showMissingList"
              >
                {{ showMissingList ? '收起' : '查看' }}
              </button>
              <button
                v-if="missingItems.length > 0 && !confirmCleanAll"
                type="button"
                class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md border border-rose-500/35 text-rose-600 dark:text-rose-400 hover:bg-rose-500/10 text-xs font-medium transition-colors disabled:opacity-55"
                :disabled="cleaningMissing"
                @click="confirmCleanAll = true"
              >
                <Trash2 class="w-3.5 h-3.5" aria-hidden="true" />
                清理
              </button>
              <template v-else-if="missingItems.length > 0 && confirmCleanAll">
                <button
                  type="button"
                  class="px-3 py-1.5 rounded-md bg-rose-600 hover:bg-rose-700 text-white text-xs font-medium transition-colors disabled:opacity-55"
                  :disabled="cleaningMissing"
                  @click="handleCleanAllMissing"
                >
                  确认删除 {{ missingItems.length }} 条
                </button>
                <button
                  type="button"
                  class="px-2.5 py-1.5 rounded-md border border-ds-hairline hover:bg-ds-hover text-xs text-ds-secondary transition-colors"
                  @click="confirmCleanAll = false"
                >
                  取消
                </button>
              </template>
              <button
                type="button"
                aria-label="重新检查缺失记录"
                class="p-1.5 rounded-md border border-ds-hairline text-ds-secondary hover:text-ds-primary hover:bg-ds-hover transition-colors"
                @click="loadMaintenanceInfo"
              >
                <RefreshCw class="w-3.5 h-3.5" :class="loadingMissing ? 'animate-spin' : ''" aria-hidden="true" />
              </button>
            </div>
          </div>

          <div
            v-if="showMissingList && missingItems.length > 0"
            class="border-t border-ds-hairline pt-2 max-h-60 overflow-y-auto divide-y divide-ds-hairline"
          >
            <div
              v-for="item in missingItems"
              :key="item.id"
              class="py-2 flex items-center justify-between gap-3 text-xs"
            >
              <div class="min-w-0">
                <div class="font-medium text-ds-primary flex items-center gap-2">
                  <span class="text-[10px] text-ds-muted shrink-0">
                    {{ MEDIA_LABELS[item.media_type] }}
                  </span>
                  <span class="truncate">{{ item.title }}</span>
                </div>
                <div class="text-[11px] font-mono text-ds-muted truncate mt-0.5">
                  {{ item.rel_path }}
                </div>
              </div>
              <button
                type="button"
                class="px-2 py-1 rounded text-[11px] text-rose-500 hover:bg-rose-500/10 transition-colors shrink-0 disabled:opacity-55"
                :disabled="cleaningMissing"
                @click="handleCleanOneMissing(item)"
              >
                移除
              </button>
            </div>
          </div>
        </div>
      </div>
    </section>

    <!-- Libraries -->
    <section class="space-y-3">
      <h2 class="text-xs font-semibold text-ds-secondary">资源库</h2>
      <div class="border-y border-ds-hairline py-4 space-y-4">
        <div class="grid grid-cols-1 md:grid-cols-12 gap-2.5 items-end">
          <label class="md:col-span-3 block text-xs">
            <span class="text-ds-muted">名称</span>
            <input
              v-model="newName"
              placeholder="同人游戏"
              class="mt-1 w-full px-2.5 py-1.5 rounded-md border border-ds-subtle bg-ds-inset text-sm text-ds-primary placeholder-ds-muted focus:border-ds-accent"
            />
          </label>
          <label class="md:col-span-2 block text-xs">
            <span class="text-ds-muted">类型</span>
            <select
              v-model="newType"
              class="mt-1 w-full px-2.5 py-1.5 rounded-md border border-ds-subtle bg-ds-inset text-sm text-ds-primary focus:border-ds-accent"
            >
              <option value="game">游戏</option>
              <option value="comic">漫画</option>
              <option value="video">视频</option>
              <option value="audio">ASMR</option>
              <option value="novel">小说</option>
            </select>
          </label>
          <label class="md:col-span-5 block text-xs">
            <span class="text-ds-muted">目录</span>
            <div class="mt-1 flex gap-1.5">
              <input
                v-model="newPath"
                placeholder="选择文件夹"
                class="flex-1 min-w-0 px-2.5 py-1.5 rounded-md border border-ds-subtle bg-ds-inset text-xs font-mono text-ds-primary placeholder-ds-muted focus:border-ds-accent"
              />
              <button
                type="button"
                class="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-ds-hairline hover:border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition-colors shrink-0"
                @click="pickFolder"
              >
                <FolderOpen class="w-3.5 h-3.5 text-ds-secondary" aria-hidden="true" />
                浏览
              </button>
            </div>
          </label>
          <button
            type="button"
            class="md:col-span-2 inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-md ds-btn-primary text-xs font-medium h-[34px] transition-colors"
            @click="handleAddLib"
          >
            <FolderPlus class="w-4 h-4" aria-hidden="true" />
            添加
          </button>
        </div>

        <div class="divide-y divide-ds-hairline">
          <div
            v-if="store.libraries.length === 0"
            class="py-6 text-center text-xs text-ds-muted"
          >
            尚未添加任何资源库
          </div>
          <div
            v-for="lib in store.libraries"
            :key="lib.id"
            class="py-2.5 flex items-center justify-between gap-4 text-sm"
          >
            <div class="min-w-0">
              <div class="font-medium text-ds-primary flex items-center gap-2">
                <span>{{ lib.name }}</span>
                <span class="text-[11px] px-1.5 py-0.5 rounded bg-ds-inset border border-ds-hairline text-ds-secondary">
                  {{ MEDIA_LABELS[lib.media_type] }}
                </span>
                <span class="text-xs font-mono text-ds-muted">{{ lib.item_count }} 项</span>
              </div>
              <div class="text-xs font-mono text-ds-muted truncate mt-0.5">
                {{ lib.drive_letter ? `${lib.drive_letter}:\\` : '' }}{{ lib.rel_root }}
                <span v-if="lib.volume_serial" class="opacity-75"> (卷序列号 {{ lib.volume_serial }})</span>
              </div>
            </div>
            <button
              type="button"
              class="p-1.5 rounded-lg text-ds-muted hover:text-rose-500 hover:bg-rose-500/10 transition"
              title="移除索引（不删原文件）"
              @click="store.removeLibrary(lib.id)"
            >
              <Trash2 class="w-4 h-4" />
            </button>
          </div>
        </div>
      </div>
    </section>

    <!-- External Tools -->
    <section class="space-y-2.5">
      <h2 class="text-xs font-semibold text-ds-secondary">外部工具</h2>
      <div class="border-y border-ds-hairline py-4 space-y-3.5 text-sm">
        <div class="space-y-1">
          <span class="text-xs text-ds-muted">视频播放器</span>
          <div class="flex gap-1.5">
            <input
              v-model="form.video_player_path"
              placeholder="PotPlayer / mpv"
              class="flex-1 min-w-0 px-2.5 py-1.5 rounded-md border border-ds-subtle bg-ds-inset font-mono text-xs text-ds-primary placeholder-ds-muted focus:border-ds-accent"
            />
            <button
              type="button"
              class="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-ds-hairline hover:border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition-colors shrink-0"
              @click="pickExecutable('video_player_path', '选择视频播放器可执行文件')"
            >
              <FolderOpen class="w-3.5 h-3.5 text-ds-secondary" aria-hidden="true" />
              浏览
            </button>
          </div>
        </div>

        <div class="space-y-1">
          <span class="text-xs text-ds-muted">Locale Emulator</span>
          <div class="flex gap-1.5">
            <input
              v-model="form.locale_emulator_path"
              placeholder="LEProc.exe"
              class="flex-1 min-w-0 px-2.5 py-1.5 rounded-md border border-ds-subtle bg-ds-inset font-mono text-xs text-ds-primary placeholder-ds-muted focus:border-ds-accent"
            />
            <button
              type="button"
              class="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-ds-hairline hover:border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition-colors shrink-0"
              @click="pickExecutable('locale_emulator_path', '选择 LEProc.exe')"
            >
              <FolderOpen class="w-3.5 h-3.5 text-ds-secondary" aria-hidden="true" />
              浏览
            </button>
          </div>
        </div>

        <div class="grid grid-cols-1 md:grid-cols-2 gap-3.5">
          <div class="space-y-1">
            <span class="text-xs text-ds-muted">7-Zip</span>
            <div class="flex gap-1.5">
              <input
                v-model="form.seven_zip_path"
                placeholder="7z.exe"
                class="flex-1 min-w-0 px-2.5 py-1.5 rounded-md border border-ds-subtle bg-ds-inset font-mono text-xs text-ds-primary placeholder-ds-muted focus:border-ds-accent"
              />
              <button
                type="button"
                class="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-ds-hairline hover:border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition-colors shrink-0"
                @click="pickExecutable('seven_zip_path', '选择 7z.exe')"
              >
                <FolderOpen class="w-3.5 h-3.5 text-ds-secondary" aria-hidden="true" />
                浏览
              </button>
            </div>
          </div>

          <div class="space-y-1">
            <span class="text-xs text-ds-muted">FFmpeg</span>
            <div class="flex gap-1.5">
              <input
                v-model="form.ffmpeg_path"
                placeholder="ffmpeg.exe"
                class="flex-1 min-w-0 px-2.5 py-1.5 rounded-md border border-ds-subtle bg-ds-inset font-mono text-xs text-ds-primary placeholder-ds-muted focus:border-ds-accent"
              />
              <button
                type="button"
                class="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-md border border-ds-hairline hover:border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition-colors shrink-0"
                @click="pickExecutable('ffmpeg_path', '选择 ffmpeg.exe')"
              >
                <FolderOpen class="w-3.5 h-3.5 text-ds-secondary" aria-hidden="true" />
                浏览
              </button>
            </div>
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-x-6 gap-y-2 pt-1.5 text-xs text-ds-secondary">
          <label class="flex items-center gap-2 cursor-pointer">
            <input v-model="form.write_sidecar" type="checkbox" class="rounded accent-[var(--accent)]" />
            <span>写入 <code>.driveshelf.json</code> 侧边文件</span>
          </label>

          <label class="flex items-center gap-2 cursor-pointer">
            <input v-model="form.close_to_tray" type="checkbox" class="rounded accent-[var(--accent)]" />
            <span>关闭时最小化到托盘</span>
          </label>
        </div>

        <div class="pt-1">
          <button
            type="button"
            class="inline-flex items-center gap-1.5 px-4 py-2 rounded-md ds-btn-primary text-xs font-medium transition-colors"
            @click="store.saveConfig(form)"
          >
            <Save class="w-3.5 h-3.5" aria-hidden="true" />
            保存
          </button>
        </div>
      </div>
    </section>
    </div>
  </div>
</template>
