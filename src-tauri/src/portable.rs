use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppPaths {
    pub is_portable: bool,
    pub exe_dir: PathBuf,
    pub drive_root: PathBuf,
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub covers_dir: PathBuf,
    pub covers_raw_dir: PathBuf,
    pub backups_dir: PathBuf,
    pub tools_dir: PathBuf,
    pub config_path: PathBuf,
    pub passwords_path: PathBuf,
}

impl AppPaths {
    pub fn resolve() -> Result<Self, String> {
        let exe_path = std::env::current_exe().map_err(|e| format!("无法获取程序路径: {e}"))?;
        let exe_dir = exe_path
            .parent()
            .ok_or_else(|| "无法解析程序所在目录".to_string())?
            .to_path_buf();
        Self::from_exe_dir(&exe_dir)
    }

    pub fn from_exe_dir(exe_dir: &Path) -> Result<Self, String> {
        let portable_flag = exe_dir.join("portable.flag");
        let is_portable = portable_flag.exists() || is_dir_writable(exe_dir);
        let data_dir = if is_portable {
            exe_dir.join("data")
        } else {
            let base = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| exe_dir.to_path_buf());
            base.join("DriveShelf").join("data")
        };

        let drive_root = extract_drive_root(exe_dir);
        let db_path = data_dir.join("library.db");
        let covers_dir = data_dir.join("covers");
        let covers_raw_dir = covers_dir.join("raw");
        let backups_dir = data_dir.join("backups");
        let tools_dir = exe_dir.join("tools");
        let config_path = data_dir.join("config.json");
        let passwords_path = data_dir.join("passwords.txt");

        let paths = Self {
            is_portable,
            exe_dir: exe_dir.to_path_buf(),
            drive_root,
            data_dir,
            db_path,
            covers_dir,
            covers_raw_dir,
            backups_dir,
            tools_dir,
            config_path,
            passwords_path,
        };
        paths.ensure_dirs()?;
        Ok(paths)
    }

    pub fn ensure_dirs(&self) -> Result<(), String> {
        for dir in [&self.data_dir, &self.covers_dir, &self.covers_raw_dir, &self.backups_dir] {
            fs::create_dir_all(dir)
                .map_err(|e| format!("创建目录失败 {}: {e}", dir.display()))?;
        }
        Ok(())
    }

    /// 将绝对路径转换为相对 drive_root 的规范化相对路径（使用 `/`）。
    pub fn to_drive_rel(&self, abs: &Path) -> Option<String> {
        let rel = abs.strip_prefix(&self.drive_root).ok()?;
        let normalized = normalize_rel_path(rel);
        if normalized.is_empty() {
            None
        } else {
            Some(normalized)
        }
    }

    /// 将相对 drive_root 的路径安全地解析为绝对路径，拦截 `..` 路径穿越。
    pub fn resolve_drive_rel(&self, rel: &str) -> Result<PathBuf, String> {
        safe_join_rel(&self.drive_root, rel)
    }

    /// 解析任意资源库的根目录（支持同盘符便携与跨盘符移动硬盘自动按卷序列号定位）。
    pub fn resolve_library_root(
        &self,
        drive_letter: Option<&str>,
        volume_serial: Option<&str>,
        rel_root: &str,
    ) -> Result<PathBuf, String> {
        // 1. 优先按卷序列号查找当前挂载的盘符（即使 F: 漂移成 G: 也能自动找回）
        if let Some(serial) = volume_serial.filter(|s| !s.trim().is_empty()) {
            if let Some(matched_root) = find_drive_by_serial(serial) {
                return safe_join_rel(&matched_root, rel_root);
            }
        }
        // 2. 退化到记录的原盘符
        if let Some(dl) = drive_letter.filter(|s| !s.trim().is_empty()) {
            let letter = dl.trim().trim_end_matches(':').trim_end_matches('\\');
            let root = PathBuf::from(format!("{letter}:\\"));
            return safe_join_rel(&root, rel_root);
        }
        // 3. 兼容旧数据：相对程序所在盘符
        self.resolve_drive_rel(rel_root)
    }
}

/// 拆分任意绝对路径为 `(drive_letter, volume_serial, rel_root)`。
pub fn split_drive_and_rel(abs: &Path) -> Result<(Option<String>, Option<String>, String), String> {
    let root = extract_drive_root(abs);
    let rel = abs
        .strip_prefix(&root)
        .map_err(|_| format!("无法解析路径相对根目录: {}", abs.display()))?;
    let rel_str = normalize_rel_path(rel);
    if rel_str.is_empty() {
        return Err("暂不支持直接将整个磁盘根目录作为单一资源库，请选择子文件夹".to_string());
    }
    let drive_letter = extract_drive_letter(&root);
    let volume_serial = get_volume_serial(&root);
    Ok((drive_letter, volume_serial, rel_str))
}

pub fn extract_drive_letter(root: &Path) -> Option<String> {
    let s = root.to_string_lossy();
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some((bytes[0] as char).to_ascii_uppercase().to_string())
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
extern "system" {
    fn GetVolumeInformationW(
        lpRootPathName: *const u16,
        lpVolumeNameBuffer: *mut u16,
        nVolumeNameSize: u32,
        lpVolumeSerialNumber: *mut u32,
        lpMaximumComponentLength: *mut u32,
        lpFileSystemFlags: *mut u32,
        lpFileSystemNameBuffer: *mut u16,
        nFileSystemNameSize: u32,
    ) -> i32;
}

/// 读取 Windows 分区卷序列号（格式化为 `XXXX-XXXX`，与 `vol` 命令一致且不受系统语言影响）。
#[cfg(target_os = "windows")]
pub fn get_volume_serial(drive_root: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    let mut root_str = drive_root.to_string_lossy().into_owned();
    if !root_str.ends_with('\\') {
        root_str.push('\\');
    }
    let wide: Vec<u16> = std::ffi::OsStr::new(&root_str)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut serial: u32 = 0;
    let ok = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            0,
            &mut serial,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    if ok != 0 && serial != 0 {
        Some(format!("{:04X}-{:04X}", serial >> 16, serial & 0xFFFF))
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
pub fn get_volume_serial(_drive_root: &Path) -> Option<String> {
    None
}

/// 遍历当前已挂载的盘符，按卷序列号反查实际盘符根目录（例如移动硬盘从 F: 变为 G:）。
#[cfg(target_os = "windows")]
pub fn find_drive_by_serial(target_serial: &str) -> Option<PathBuf> {
    let want = target_serial.trim().to_uppercase();
    for letter in b'A'..=b'Z' {
        let root = PathBuf::from(format!("{}:\\", letter as char));
        if let Some(serial) = get_volume_serial(&root) {
            if serial == want {
                return Some(root);
            }
        }
    }
    None
}

#[cfg(not(target_os = "windows"))]
pub fn find_drive_by_serial(_target_serial: &str) -> Option<PathBuf> {
    None
}

pub fn extract_drive_root(path: &Path) -> PathBuf {
    let mut root = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => root.push(p.as_os_str()),
            Component::RootDir => {
                root.push(comp.as_os_str());
                break;
            }
            _ => break,
        }
    }
    if root.as_os_str().is_empty() {
        path.to_path_buf()
    } else {
        root
    }
}

pub fn normalize_rel_path(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    parts.join("/")
}

pub fn safe_join_rel(base: &Path, rel: &str) -> Result<PathBuf, String> {
    let trimmed = rel.trim().replace('\\', "/");
    let mut out = base.to_path_buf();
    for part in trimmed.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains(':') {
            return Err(format!("非法相对路径: {rel}"));
        }
        out.push(part);
    }
    Ok(out)
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(".driveshelf_write_probe");
    match fs::write(&probe, b"ok") {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_safe_join_blocks_traversal() {
        let base = PathBuf::from("E:\\");
        assert!(safe_join_rel(&base, "../Windows/System32").is_err());
        assert!(safe_join_rel(&base, "C:/evil").is_err());
        let ok = safe_join_rel(&base, "Games/Galgame/Sample").unwrap();
        assert_eq!(ok, PathBuf::from("E:\\Games\\Galgame\\Sample"));
    }

    #[test]
    fn test_normalize_and_rel_path_survives_drive_change() {
        let drive_e = AppPaths::from_exe_dir(Path::new(r"E:\DriveShelf")).unwrap_or_else(|_| {
            AppPaths {
                is_portable: true,
                exe_dir: PathBuf::from(r"E:\DriveShelf"),
                drive_root: PathBuf::from(r"E:\"),
                data_dir: PathBuf::from(r"E:\DriveShelf\data"),
                db_path: PathBuf::from(r"E:\DriveShelf\data\library.db"),
                covers_dir: PathBuf::from(r"E:\DriveShelf\data\covers"),
                covers_raw_dir: PathBuf::from(r"E:\DriveShelf\data\covers\raw"),
                backups_dir: PathBuf::from(r"E:\DriveShelf\data\backups"),
                tools_dir: PathBuf::from(r"E:\DriveShelf\tools"),
                config_path: PathBuf::from(r"E:\DriveShelf\data\config.json"),
                passwords_path: PathBuf::from(r"E:\DriveShelf\data\passwords.txt"),
            }
        });
        let rel = drive_e
            .to_drive_rel(Path::new(r"E:\Comics\AuthorA\Book1.cbz"))
            .unwrap();
        assert_eq!(rel, "Comics/AuthorA/Book1.cbz");

        let drive_f_root = PathBuf::from(r"F:\");
        let resolved = safe_join_rel(&drive_f_root, &rel).unwrap();
        assert_eq!(resolved, PathBuf::from(r"F:\Comics\AuthorA\Book1.cbz"));
    }

    #[test]
    fn test_split_drive_and_rel_cross_drive() {
        let (dl, _serial, rel) = split_drive_and_rel(Path::new(r"F:\黄油")).unwrap();
        assert_eq!(dl.as_deref(), Some("F"));
        assert_eq!(rel, "黄油");
    }
}
