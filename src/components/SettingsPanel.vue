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
    <div class="p-6 space-y-6 max-w-4xl">
    <!-- Portable Environment Info -->
    <section class="space-y-2.5">
      <h2 class="text-sm font-semibold text-ds-primary">运行环境</h2>
      <div
        v-if="store.envInfo"
        class="rounded-xl border border-ds-hairline bg-ds-surface p-4 text-xs font-mono space-y-1.5 text-ds-secondary"
      >
        <div>
          运行模式：<span class="font-semibold text-ds-primary">{{ store.envInfo.is_portable ? '便携模式（数据随盘走）' : '本地模式' }}</span>
        </div>
        <div>程序目录：{{ store.envInfo.exe_dir }}</div>
        <div>数据库路径：{{ store.envInfo.db_path }}</div>
        <div class="pt-2 border-t border-ds-hairline flex flex-wrap gap-x-5 gap-y-1 text-[11px] text-ds-muted">
          <span>7-Zip：{{ store.envInfo.seven_zip_found ?? '未检测到' }}</span>
          <span>FFmpeg：{{ store.envInfo.ffmpeg_found ?? '未检测到' }}</span>
          <span>视频播放器：{{ store.envInfo.video_player_found ?? '系统默认' }}</span>
        </div>
      </div>
    </section>

    <!-- Data Maintenance Note -->
    <section class="space-y-2.5">
      <h2 class="text-sm font-semibold text-ds-primary">数据整理工具</h2>
      <div class="rounded-xl border border-ds-hairline bg-ds-surface p-4 flex flex-col sm:flex-row sm:items-center justify-between gap-4">
        <div class="space-y-1">
          <div class="text-sm font-medium text-ds-primary">自动标题/评价/作者整理已合并到顶部「刷新」</div>
          <p class="text-xs text-ds-secondary leading-relaxed">
            每次点击顶部「刷新」会自动识别游戏评语与 <code>#社团</code>、漫画开头 <code>[作者]</code> 并清理标题与补全标签；全程仅更新数据库与侧边文件，<strong>绝不重命名或改动硬盘原文件</strong>。
          </p>
        </div>
        <div class="flex items-center gap-2 shrink-0">
          <button
            type="button"
            class="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg border border-sky-500/40 bg-sky-500/10 text-sky-600 dark:text-sky-300 hover:bg-sky-500/20 text-xs font-medium transition"
            @click="store.showVolumeGroupModal = true"
          >
            <Layers class="w-3.5 h-3.5" />
            识别漫画分卷
          </button>
          <button
            type="button"
            class="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg bg-ds-accent hover:bg-ds-accent-hover text-white text-xs font-semibold disabled:opacity-55 transition"
            :disabled="store.scanning"
            @click="store.scanAll()"
          >
            <RefreshCw class="w-3.5 h-3.5" :class="store.scanning ? 'animate-spin' : ''" />
            立即刷新
          </button>
        </div>
      </div>

      <!-- Database Backup -->
      <div class="rounded-xl border border-ds-hairline bg-ds-surface p-4 flex flex-col sm:flex-row sm:items-center justify-between gap-4">
        <div class="space-y-1">
          <div class="text-sm font-medium text-ds-primary flex items-center gap-2">
            <Archive class="w-4 h-4 text-ds-accent" />
            数据库备份（每日自动留 1 份，保留 7 天）
          </div>
          <p v-if="backupInfo" class="text-xs text-ds-secondary leading-relaxed">
            共 <strong>{{ backupInfo.count }}</strong> 份备份（每日自动 {{ backupInfo.daily_count }} / 快照 {{ backupInfo.snapshot_count }}，共 {{ formatBytes(backupInfo.total_size) }}）；最新备份：{{ formatTime(backupInfo.latest_mtime) }}
          </p>
          <p v-else class="text-xs text-ds-muted">正在读取备份信息...</p>
        </div>
        <div class="flex items-center gap-2 shrink-0">
          <button
            type="button"
            class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition disabled:opacity-55"
            :disabled="backingUp"
            @click="handleManualBackup"
          >
            <Save class="w-3.5 h-3.5 text-ds-accent" />
            {{ backingUp ? '备份中...' : '立即备份' }}
          </button>
          <button
            type="button"
            class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition"
            @click="handleOpenBackups"
          >
            <FolderOpen class="w-3.5 h-3.5 text-ds-secondary" />
            打开目录
          </button>
        </div>
      </div>

      <!-- Missing Records Cleanup -->
      <div class="rounded-xl border border-ds-hairline bg-ds-surface p-4 space-y-3">
        <div class="flex flex-col sm:flex-row sm:items-center justify-between gap-4">
          <div class="space-y-1">
            <div class="text-sm font-medium text-ds-primary flex items-center gap-2">
              <AlertTriangle
                class="w-4 h-4"
                :class="missingItems.length > 0 ? 'text-amber-500' : 'text-emerald-500'"
              />
              缺失记录核对与清理
            </div>
            <p class="text-xs text-ds-secondary leading-relaxed">
              <template v-if="loadingMissing">正在检查缺失记录...</template>
              <template v-else-if="missingItems.length === 0">
                当前数据库很干净，没有找不到原文件的失效记录。
              </template>
              <template v-else>
                发现 <strong>{{ missingItems.length }}</strong> 条找不到原文件的旧记录（多为改名、合并或删除后残留）。清理时<strong>只移除数据库记录，绝不碰硬盘文件</strong>，且清理前会自动快照备份。
              </template>
            </p>
          </div>
          <div class="flex items-center gap-2 shrink-0">
            <button
              v-if="missingItems.length > 0"
              type="button"
              class="px-3 py-1.5 rounded-lg border border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition"
              @click="showMissingList = !showMissingList"
            >
              {{ showMissingList ? '收起清单' : '查看清单' }}
            </button>
            <button
              v-if="missingItems.length > 0 && !confirmCleanAll"
              type="button"
              class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-rose-500/40 bg-rose-500/10 text-rose-600 dark:text-rose-300 hover:bg-rose-500/20 text-xs font-medium transition disabled:opacity-55"
              :disabled="cleaningMissing"
              @click="confirmCleanAll = true"
            >
              <Trash2 class="w-3.5 h-3.5" />
              一键清理全部
            </button>
            <template v-else-if="missingItems.length > 0 && confirmCleanAll">
              <button
                type="button"
                class="px-3 py-1.5 rounded-lg bg-rose-600 hover:bg-rose-700 text-white text-xs font-semibold transition disabled:opacity-55"
                :disabled="cleaningMissing"
                @click="handleCleanAllMissing"
              >
                确认删除 {{ missingItems.length }} 条记录
              </button>
              <button
                type="button"
                class="px-2.5 py-1.5 rounded-lg border border-ds-subtle hover:bg-ds-hover text-xs text-ds-secondary transition"
                @click="confirmCleanAll = false"
              >
                取消
              </button>
            </template>
            <button
              type="button"
              class="p-1.5 rounded-lg border border-ds-subtle text-ds-secondary hover:text-ds-primary hover:bg-ds-hover transition"
              title="重新检查"
              @click="loadMaintenanceInfo"
            >
              <RefreshCw class="w-3.5 h-3.5" :class="loadingMissing ? 'animate-spin' : ''" />
            </button>
          </div>
        </div>

        <div
          v-if="showMissingList && missingItems.length > 0"
          class="border-t border-ds-hairline pt-2.5 max-h-64 overflow-y-auto divide-y divide-ds-hairline"
        >
          <div
            v-for="item in missingItems"
            :key="item.id"
            class="py-2 flex items-center justify-between gap-3 text-xs"
          >
            <div class="min-w-0">
              <div class="font-medium text-ds-primary flex items-center gap-2">
                <span class="text-[10px] px-1.5 py-0.5 rounded bg-ds-inset border border-ds-hairline text-ds-secondary shrink-0">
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
              class="px-2 py-1 rounded text-[11px] text-rose-500 hover:bg-rose-500/10 transition shrink-0 disabled:opacity-55"
              :disabled="cleaningMissing"
              @click="handleCleanOneMissing(item)"
            >
              移除记录
            </button>
          </div>
        </div>
      </div>
    </section>

    <!-- Libraries -->
    <section class="space-y-2.5">
      <h2 class="text-sm font-semibold text-ds-primary">资源库目录</h2>
      <div class="rounded-xl border border-ds-hairline bg-ds-surface p-4 space-y-4">
        <div class="grid grid-cols-1 md:grid-cols-12 gap-2.5 items-end">
          <label class="md:col-span-3 block text-xs">
            <span class="text-ds-secondary">名称</span>
            <input
              v-model="newName"
              placeholder="如：同人游戏"
              class="mt-1 w-full px-2.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-inset text-sm text-ds-primary placeholder-ds-muted focus:outline-none focus:border-ds-accent"
            />
          </label>
          <label class="md:col-span-2 block text-xs">
            <span class="text-ds-secondary">类型</span>
            <select
              v-model="newType"
              class="mt-1 w-full px-2.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-inset text-sm text-ds-primary focus:outline-none focus:border-ds-accent"
            >
              <option value="game">游戏</option>
              <option value="comic">漫画</option>
              <option value="video">视频</option>
              <option value="audio">ASMR</option>
              <option value="novel">小说</option>
            </select>
          </label>
          <label class="md:col-span-5 block text-xs">
            <span class="text-ds-secondary">目录路径（支持跨盘符，自动绑定卷序列号）</span>
            <div class="mt-1 flex gap-1.5">
              <input
                v-model="newPath"
                placeholder="点击右侧浏览文件夹"
                class="flex-1 min-w-0 px-2.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-inset text-xs font-mono text-ds-primary placeholder-ds-muted focus:outline-none focus:border-ds-accent"
              />
              <button
                type="button"
                class="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition shrink-0"
                @click="pickFolder"
              >
                <FolderOpen class="w-3.5 h-3.5 text-ds-secondary" />
                浏览
              </button>
            </div>
          </label>
          <button
            type="button"
            class="md:col-span-2 inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-lg bg-ds-accent hover:bg-ds-accent-hover text-white text-xs font-semibold h-[34px] transition"
            @click="handleAddLib"
          >
            <FolderPlus class="w-4 h-4" />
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

    <!-- External Tools with Browse Buttons -->
    <section class="space-y-2.5">
      <h2 class="text-sm font-semibold text-ds-primary">外部工具与侧边文件</h2>
      <div class="rounded-xl border border-ds-hairline bg-ds-surface p-4 space-y-3.5 text-sm">
        <div class="space-y-1">
          <span class="text-xs text-ds-secondary">外部视频播放器路径（留空自动探测 PotPlayer / mpv）</span>
          <div class="flex gap-1.5">
            <input
              v-model="form.video_player_path"
              placeholder="如 C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe"
              class="flex-1 min-w-0 px-2.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-inset font-mono text-xs text-ds-primary placeholder-ds-muted focus:outline-none focus:border-ds-accent"
            />
            <button
              type="button"
              class="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition shrink-0"
              @click="pickExecutable('video_player_path', '选择视频播放器可执行文件')"
            >
              <FolderOpen class="w-3.5 h-3.5 text-ds-secondary" />
              浏览
            </button>
          </div>
        </div>

        <div class="space-y-1">
          <span class="text-xs text-ds-secondary">Locale Emulator 路径（LEProc.exe，用于日系游戏转区启动）</span>
          <div class="flex gap-1.5">
            <input
              v-model="form.locale_emulator_path"
              placeholder="如 E:\Tools\LocaleEmulator\LEProc.exe"
              class="flex-1 min-w-0 px-2.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-inset font-mono text-xs text-ds-primary placeholder-ds-muted focus:outline-none focus:border-ds-accent"
            />
            <button
              type="button"
              class="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition shrink-0"
              @click="pickExecutable('locale_emulator_path', '选择 LEProc.exe')"
            >
              <FolderOpen class="w-3.5 h-3.5 text-ds-secondary" />
              浏览
            </button>
          </div>
        </div>

        <div class="grid grid-cols-1 md:grid-cols-2 gap-3.5">
          <div class="space-y-1">
            <span class="text-xs text-ds-secondary">7-Zip 路径（留空自动探测 tools/7z.exe）</span>
            <div class="flex gap-1.5">
              <input
                v-model="form.seven_zip_path"
                placeholder="可选"
                class="flex-1 min-w-0 px-2.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-inset font-mono text-xs text-ds-primary placeholder-ds-muted focus:outline-none focus:border-ds-accent"
              />
              <button
                type="button"
                class="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition shrink-0"
                @click="pickExecutable('seven_zip_path', '选择 7z.exe')"
              >
                <FolderOpen class="w-3.5 h-3.5 text-ds-secondary" />
                浏览
              </button>
            </div>
          </div>

          <div class="space-y-1">
            <span class="text-xs text-ds-secondary">FFmpeg 路径（留空自动探测 tools/ffmpeg.exe）</span>
            <div class="flex gap-1.5">
              <input
                v-model="form.ffmpeg_path"
                placeholder="可选"
                class="flex-1 min-w-0 px-2.5 py-1.5 rounded-lg border border-ds-subtle bg-ds-inset font-mono text-xs text-ds-primary placeholder-ds-muted focus:outline-none focus:border-ds-accent"
              />
              <button
                type="button"
                class="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-ds-subtle hover:bg-ds-hover text-xs text-ds-primary transition shrink-0"
                @click="pickExecutable('ffmpeg_path', '选择 ffmpeg.exe')"
              >
                <FolderOpen class="w-3.5 h-3.5 text-ds-secondary" />
                浏览
              </button>
            </div>
          </div>
        </div>

        <label class="flex items-center gap-2 pt-1.5 cursor-pointer text-xs text-ds-secondary">
          <input v-model="form.write_sidecar" type="checkbox" class="rounded accent-[var(--accent)]" />
          <span>写入隐藏锚点侧边文件（<code>.driveshelf.json</code>），手动改名或移动文件夹后可自动找回记录</span>
        </label>

        <label class="flex items-center gap-2 cursor-pointer text-xs text-ds-secondary">
          <input v-model="form.close_to_tray" type="checkbox" class="rounded accent-[var(--accent)]" />
          <span>点击关闭按钮时最小化到系统托盘（可左键点击托盘图标恢复，或右键退出）</span>
        </label>

        <div class="pt-2">
          <button
            type="button"
            class="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg bg-ds-accent hover:bg-ds-accent-hover text-white text-xs font-semibold transition"
            @click="store.saveConfig(form)"
          >
            <Save class="w-3.5 h-3.5" />
            保存设置
          </button>
        </div>
      </div>
    </section>
    </div>
  </div>
</template>
