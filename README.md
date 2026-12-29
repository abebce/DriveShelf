# DriveShelf

面向 14TB 移动硬盘的**极简便携式本地资源管理器**（Tauri 2 + Vue 3 + TypeScript + SQLite）。

## 当前已完成（Phase 1 + Phase 2）
- **便携模式与防盘符漂移**：检测到同级 `portable.flag`（或目录可写）时，所有数据保存在 `./data/`；资源库与条目全部以**相对盘符根目录路径**入库，换盘符不丢索引。
- **SQLite 移动硬盘安全模式**：使用 `PRAGMA journal_mode = DELETE; PRAGMA synchronous = FULL;`，避免 USB 热拔插导致 `-wal` 损坏；启动前自动滚动备份最近 5 份数据库至 `./data/backups/`。
- **增量扫描与隐藏侧边锚点**：支持游戏 / 漫画 / 视频 / ASMR 四类库，自动识别 `RJ/VJ/BJ` 编号、分卷压缩包归组（`.part1.rar` / `.7z.001`）、游戏主 `.exe` 候选打分，并写入 `.driveshelf.json` 锚点文件，手动改名/移动文件夹后重新扫描可自动找回记录。
- **内置沉浸式漫画阅读器**：基于自定义 `comic://` 协议实现文件夹与 `.zip/.cbz` **免解压直读**，支持单页 / 双页 / 条漫垂直滚动、日漫 RTL 从右向左翻页、适应高度/宽度、键盘与滚轮翻页、自动预读下一页与阅读进度持久化。
- **极简 ASMR 播放条**：利用系统 WebView2 原生解码 `mp3/flac/wav/m4a/ogg/opus`（零额外体积），支持分轨列表、0.75x–2x 倍速、单轨循环、同级 `.lrc/.vtt/.srt` 台本字幕自动匹配与同步高亮点击跳转、播放进度记忆及一键外部播放器打开。
- **FFmpeg 视频缩略图**：自动检测 `tools/ffmpeg.exe` / 设置路径 / 系统 `PATH`，静默在约 15% 时长处截帧生成 WebP 缩略图，并在详情抽屉支持一键重新提取封面；视频双击或点击播放支持自动定位文件夹内主视频文件并调用 PotPlayer / mpv。

## 开发命令
```powershell
pnpm install
pnpm typecheck
pnpm test
pnpm build
cd src-tauri; cargo test
pnpm tauri dev
pnpm tauri build
```

## 便携部署（拷入 14TB 移动硬盘）
1. 将编译出的 `DriveShelf.exe` 放到移动硬盘 `DriveShelf\` 目录。
2. 在同级创建空文件 `portable.flag`。
3. 可选：将便携版 `7z.exe` / `7z.dll`、`ffmpeg.exe` 放入 `DriveShelf\tools\`。
