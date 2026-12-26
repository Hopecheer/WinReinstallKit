//! 个人文件夹迁移（Known Folder 重定向）

use crate::backup::{apply_file_meta, capture_file_meta};
use crate::ffi::{
    from_wide, wide_path, wide_path_long, CoTaskMemFree, GetDiskFreeSpaceExW, GetFileAttributesW,
    GetVolumePathNameW, MoveFileExW, SHGetKnownFolderPath, SHSetKnownFolderPath,
    ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, FILE_ATTRIBUTE_REPARSE_POINT, GUID,
    HKEY_CURRENT_USER, INVALID_FILE_ATTRIBUTES, KEY_READ, MAX_PATH_LEN, MOVEFILE_COPY_ALLOWED,
    MOVEFILE_REPLACE_EXISTING, REG_EXPAND_SZ, REG_SZ,
};
use crate::gui::default_backup_root;
use crate::registry::{RegKey, RegValue};
use crate::slim::system_drive_root;
use crate::util::{atomic_write, expand_env, utf16_bytes_to_string};
use std::ffi::c_void;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::path::PathBuf;
use std::ptr::null_mut;

pub(crate) struct KnownFolderDef {
    pub(crate) label: &'static str,
    pub(crate) dir_name: &'static str,
    pub(crate) guid: GUID,
}

/// 适合迁移到非系统盘的个人文件夹（微软受支持的 Known Folder）。
/// AppData（Roaming/Local/LocalLow）不在其中：迁移风险高，另见 docs/10-个人文件夹迁移.md。
pub(crate) const KNOWN_FOLDERS: [KnownFolderDef; 10] = [
    KnownFolderDef {
        label: "桌面",
        dir_name: "Desktop",
        guid: GUID::new(
            0xB4BFCC3A,
            0xDB2C,
            0x424C,
            [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41],
        ),
    },
    KnownFolderDef {
        label: "文档",
        dir_name: "Documents",
        guid: GUID::new(
            0xFDD39AD0,
            0x238F,
            0x46AF,
            [0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7],
        ),
    },
    KnownFolderDef {
        label: "下载",
        dir_name: "Downloads",
        guid: GUID::new(
            0x374DE290,
            0x123F,
            0x4565,
            [0x91, 0x64, 0x39, 0xC4, 0x92, 0x5E, 0x46, 0x7B],
        ),
    },
    KnownFolderDef {
        label: "图片",
        dir_name: "Pictures",
        guid: GUID::new(
            0x33E28130,
            0x4E1E,
            0x4676,
            [0x83, 0x5A, 0x98, 0x39, 0x5C, 0x3B, 0xC3, 0xBB],
        ),
    },
    KnownFolderDef {
        label: "音乐",
        dir_name: "Music",
        guid: GUID::new(
            0x4BD8D571,
            0x6D19,
            0x48D3,
            [0xBE, 0x97, 0x42, 0x22, 0x20, 0x08, 0x0E, 0x43],
        ),
    },
    KnownFolderDef {
        label: "视频",
        dir_name: "Videos",
        guid: GUID::new(
            0x18989B1D,
            0x99B5,
            0x455B,
            [0x84, 0x1C, 0xAB, 0x7C, 0x74, 0xE4, 0xDD, 0xFC],
        ),
    },
    KnownFolderDef {
        label: "保存的游戏",
        dir_name: "Saved Games",
        guid: GUID::new(
            0x4C5C32FF,
            0xBB9D,
            0x43B0,
            [0xB5, 0xB4, 0x2D, 0x72, 0xE5, 0x4E, 0xAA, 0xA4],
        ),
    },
    KnownFolderDef {
        label: "3D 对象",
        dir_name: "3D Objects",
        guid: GUID::new(
            0x31C0DD25,
            0x9439,
            0x4F12,
            [0xBF, 0x41, 0x7F, 0xF4, 0xED, 0xA3, 0x87, 0x22],
        ),
    },
    KnownFolderDef {
        label: "联系人",
        dir_name: "Contacts",
        guid: GUID::new(
            0x56784854,
            0xC6CB,
            0x462B,
            [0x81, 0x69, 0x88, 0xE3, 0x50, 0xAC, 0xB8, 0x82],
        ),
    },
    KnownFolderDef {
        label: "收藏夹",
        dir_name: "Favorites",
        guid: GUID::new(
            0x1777F761,
            0x68AD,
            0x4D8A,
            [0x87, 0xBD, 0x30, 0xB7, 0x59, 0xFA, 0x33, 0xDD],
        ),
    },
];

/// 判定符号链接/目录联接/重解析点。
/// 同时查询 symlink_metadata 与 GetFileAttributesW；权限不足等"无法判定"情形保守返回 true，
/// 仅当两条途径都明确报告"路径不存在"时返回 false（目标尚待创建的正常场景）。
pub(crate) fn is_reparse_point(path: &Path) -> bool {
    let sym = match fs::symlink_metadata(path) {
        Ok(m) => m.file_type().is_symlink(),
        Err(e) => match e.raw_os_error() {
            Some(ERROR_FILE_NOT_FOUND) | Some(ERROR_PATH_NOT_FOUND) => false,
            _ => return true,
        },
    };
    let w = wide_path_long(path);
    let attrs = unsafe { GetFileAttributesW(w.as_ptr()) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        match std::io::Error::last_os_error().raw_os_error() {
            Some(ERROR_FILE_NOT_FOUND) | Some(ERROR_PATH_NOT_FOUND) => sym,
            _ => true,
        }
    } else {
        sym || (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
}

pub(crate) fn path_key(path: &Path) -> String {
    let s = path.to_string_lossy().replace('/', "\\");
    let s = s.trim_end_matches('\\').to_ascii_lowercase();
    if s.is_empty() {
        "\\".to_string()
    } else {
        s
    }
}

pub(crate) fn paths_equal(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

pub(crate) fn path_is_same_or_inside(child: &Path, parent: &Path) -> bool {
    let c = path_key(child);
    let p = path_key(parent);
    c == p || c.starts_with(&format!("{}\\", p))
}

pub(crate) fn known_folder_path(def: &KnownFolderDef) -> Option<PathBuf> {
    let mut ptr: *mut u16 = null_mut();
    let hr = unsafe { SHGetKnownFolderPath(&def.guid, 0, null_mut(), &mut ptr) };
    if hr < 0 || ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
    }
    let s = from_wide(ptr, len);
    unsafe { CoTaskMemFree(ptr as *mut c_void) };
    if s.is_empty() {
        None
    } else {
        Some(PathBuf::from(s))
    }
}

pub(crate) fn set_known_folder_path(def: &KnownFolderDef, target: &Path) -> Result<(), String> {
    let text = target.to_string_lossy();
    if text.chars().count() >= MAX_PATH_LEN {
        return Err(format!(
            "目标路径过长（需短于 MAX_PATH={}）：{}",
            MAX_PATH_LEN, text
        ));
    }
    let w = wide_path(target);
    let hr = unsafe { SHSetKnownFolderPath(&def.guid, 0, null_mut(), w.as_ptr()) };
    if hr >= 0 {
        Ok(())
    } else {
        Err(format!(
            "SHSetKnownFolderPath 失败（HRESULT 0x{:08X}）",
            hr as u32
        ))
    }
}

pub(crate) fn dir_is_effectively_empty(path: &Path) -> bool {
    match fs::read_dir(path) {
        Ok(entries) => entries.flatten().all(|e| {
            e.file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case("desktop.ini")
        }),
        Err(_) => false,
    }
}

pub(crate) fn measure_dir(path: &Path, files: &mut u64, bytes: &mut u64) -> Result<(), String> {
    // 显式栈迭代，避免超深目录耗尽工作线程栈
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries =
            fs::read_dir(&dir).map_err(|e| format!("读取目录 {} 失败: {}", dir.display(), e))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("读取目录项失败: {}", e))?;
            let p = entry.path();
            let meta = fs::symlink_metadata(&p)
                .map_err(|e| format!("读取元数据 {} 失败: {}", p.display(), e))?;
            // 复用已取的元数据判断重解析点，避免 is_reparse_point 的重复系统调用
            if meta.file_type().is_symlink()
                || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
            {
                return Err(format!(
                    "包含符号链接/目录联接/重解析点，暂不支持自动迁移：{}",
                    p.display()
                ));
            }
            if meta.is_dir() {
                stack.push(p);
            } else if meta.is_file() {
                *files = files.saturating_add(1);
                *bytes = bytes.saturating_add(meta.len());
            } else {
                return Err(format!("不支持的条目类型：{}", p.display()));
            }
        }
    }
    Ok(())
}

/// 读取路径所在的卷根（如 "C:\\"，或挂载点），用于判断源与目标是否同卷
pub(crate) fn volume_root(path: &Path) -> Option<String> {
    let w = wide_path(path);
    let mut buf = vec![0u16; 520];
    let ok = unsafe { GetVolumePathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
    if ok == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    if len == 0 {
        None
    } else {
        Some(String::from_utf16_lossy(&buf[..len]).to_ascii_lowercase())
    }
}

pub(crate) fn same_volume(a: &Path, b: &Path) -> bool {
    match (volume_root(a), volume_root(b)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

pub(crate) fn free_bytes_for(path: &Path) -> Option<u64> {
    let mut probe = path;
    while !probe.exists() {
        match probe.parent() {
            Some(p) => probe = p,
            None => break,
        }
    }
    let w = wide_path(probe);
    let mut free = 0u64;
    let mut total = 0u64;
    let mut total_free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut free, &mut total, &mut total_free) };
    if ok != 0 {
        Some(free)
    } else {
        None
    }
}

pub(crate) fn reg_value_to_string(v: &RegValue) -> String {
    if v.ty == REG_SZ || v.ty == REG_EXPAND_SZ {
        if v.data.len() % 2 == 0 {
            let s = utf16_bytes_to_string(&v.data);
            if v.ty == REG_EXPAND_SZ {
                expand_env(&s)
            } else {
                s
            }
        } else {
            String::from_utf8_lossy(&v.data)
                .trim_end_matches('\0')
                .to_string()
        }
    } else {
        String::new()
    }
}

/// 从环境变量与 OneDrive 注册表配置收集所有同步根（含自定义同步目录），
/// 避免 OneDrive 已知文件夹管理（KFM）与本地文件夹迁移同时生效。
pub(crate) fn onedrive_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push_root = |s: String| {
        let p = PathBuf::from(s.trim().trim_matches('"'));
        if p.is_absolute() && !roots.iter().any(|r| paths_equal(r, &p)) {
            roots.push(p);
        }
    };
    if let Some(v) = std::env::var_os("OneDrive") {
        push_root(v.to_string_lossy().into_owned());
    }
    for sub in [
        "SOFTWARE\\Microsoft\\OneDrive",
        "SOFTWARE\\Microsoft\\OneDriveCommercial",
    ] {
        if let Ok(k) = RegKey::open(HKEY_CURRENT_USER, sub, KEY_READ) {
            for name in ["UserFolder", "ClientFolder"] {
                if let Ok(v) = k.value(name) {
                    push_root(reg_value_to_string(&v));
                }
            }
        }
    }
    let sync_base = "SOFTWARE\\SyncEngines\\Providers\\OneDrive";
    if let Ok(k) = RegKey::open(HKEY_CURRENT_USER, sync_base, KEY_READ) {
        if let Ok(subs) = k.sub_keys() {
            for sk in subs {
                let sub = format!("{}\\{}", sync_base, sk);
                if let Ok(ck) = RegKey::open(HKEY_CURRENT_USER, &sub, KEY_READ) {
                    if let Ok(v) = ck.value("MountPoint") {
                        push_root(reg_value_to_string(&v));
                    }
                }
            }
        }
    }
    roots
}

pub(crate) fn is_onedrive_managed(path: &Path) -> bool {
    let s = path
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    for root in onedrive_roots() {
        let r = root
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        if !r.is_empty() && (s == r || s.starts_with(&format!("{}\\", r))) {
            return true;
        }
    }
    s.contains("\\onedrive\\")
}

pub(crate) fn move_file_native(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 {} 失败: {}", parent.display(), e))?;
    }
    // 跨卷复制会丢失创建时间等元数据，先采集再写回
    let meta = capture_file_meta(src);
    let sw = wide_path_long(src);
    let dw = wide_path_long(dst);
    let ok = unsafe {
        MoveFileExW(
            sw.as_ptr(),
            dw.as_ptr(),
            MOVEFILE_COPY_ALLOWED | MOVEFILE_REPLACE_EXISTING,
        )
    };
    if ok != 0 {
        if let Some((attrs, created, accessed, modified)) = meta {
            // 元数据写回失败不影响文件数据本身，忽略返回值
            let _ = apply_file_meta(dst, attrs, &created, &accessed, &modified);
        }
        Ok(())
    } else {
        Err(format!(
            "移动文件失败 {}: {}",
            src.display(),
            std::io::Error::last_os_error()
        ))
    }
}

/// 跨卷逐文件移动（显式栈迭代，避免深层目录递归溢出）。
/// 目录列表携带深度，删除/回滚前按深度降序排序，严格保证子目录先于父目录处理。
pub(crate) fn move_tree_recursive(
    src: &Path,
    dst: &Path,
    moved: &mut Vec<(PathBuf, PathBuf)>,
    src_dirs: &mut Vec<(usize, PathBuf)>,
    dst_dirs: &mut Vec<(usize, PathBuf)>,
) -> Result<(), String> {
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf(), 0usize)];
    while let Some((from_dir, to_dir, depth)) = stack.pop() {
        let entries = fs::read_dir(&from_dir)
            .map_err(|e| format!("读取目录 {} 失败: {}", from_dir.display(), e))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("读取目录项失败: {}", e))?;
            let from = entry.path();
            let to = to_dir.join(entry.file_name());
            if is_reparse_point(&from) {
                return Err(format!(
                    "包含符号链接/目录联接/重解析点，已中止：{}",
                    from.display()
                ));
            }
            let meta = fs::symlink_metadata(&from)
                .map_err(|e| format!("读取元数据 {} 失败: {}", from.display(), e))?;
            if meta.is_dir() {
                fs::create_dir_all(&to)
                    .map_err(|e| format!("创建 {} 失败: {}", to.display(), e))?;
                dst_dirs.push((depth + 1, to.clone()));
                stack.push((from, to, depth + 1));
            } else if meta.is_file() {
                move_file_native(&from, &to)?;
                moved.push((from, to));
            } else {
                return Err(format!("不支持的条目类型：{}", from.display()));
            }
        }
        src_dirs.push((depth, from_dir));
    }
    Ok(())
}

/// 按深度降序删除目录（子目录先于父目录），跳过删除失败项；返回成功删除数
pub(crate) fn remove_dirs_bottom_up(
    dirs: &mut Vec<(usize, PathBuf)>,
    log: &mut dyn FnMut(&str),
) -> usize {
    dirs.sort_by(|a, b| b.0.cmp(&a.0));
    let mut removed = 0usize;
    for (_, d) in dirs.iter() {
        if let Err(e) = fs::remove_dir(d) {
            log(&format!("  源目录未能删除 {}: {}", d.display(), e));
        } else {
            removed += 1;
        }
    }
    removed
}

/// 移动目录（优先同卷重命名；跨卷时逐文件 MoveFileEx，失败则尽量回滚）
pub(crate) fn move_directory(
    src: &Path,
    dst: &Path,
    log: &mut dyn FnMut(&str),
) -> Result<(), String> {
    if !src.is_dir() {
        return Err(format!("源目录不存在或不是目录: {}", src.display()));
    }
    if is_reparse_point(src) {
        return Err(format!("源目录本身是符号链接/重解析点: {}", src.display()));
    }
    let dir_meta = capture_file_meta(src);
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 {} 失败: {}", parent.display(), e))?;
    }
    if dst.exists() {
        if !dst.is_dir() {
            return Err(format!("目标路径已存在且不是目录: {}", dst.display()));
        }
        if !dir_is_effectively_empty(dst) {
            return Err(format!("目标目录已存在且非空: {}", dst.display()));
        }
        // 仅含 desktop.ini 的“空”目录：先删除只读占位文件，否则 remove_dir 会失败
        if let Ok(entries) = fs::read_dir(dst) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file() {
                    if let Ok(meta) = fs::symlink_metadata(&p) {
                        let mut perm = meta.permissions();
                        if perm.readonly() {
                            perm.set_readonly(false);
                            let _ = fs::set_permissions(&p, perm);
                        }
                    }
                    fs::remove_file(&p).map_err(|er| {
                        format!("移除空目标目录占位文件失败 {}: {}", p.display(), er)
                    })?;
                }
            }
        }
        fs::remove_dir(dst).map_err(|e| format!("移除空目标目录失败 {}: {}", dst.display(), e))?;
    }
    match fs::rename(src, dst) {
        Ok(()) => {
            log(&format!(
                "  已移动（卷内重命名）: {} -> {}",
                src.display(),
                dst.display()
            ));
            return Ok(());
        }
        Err(e) if e.raw_os_error() == Some(17) => {
            // ERROR_NOT_SAME_DEVICE：跨卷，走逐文件移动
        }
        Err(e) => {
            return Err(format!("移动目录失败 {}: {}", src.display(), e));
        }
    }
    fs::create_dir_all(dst).map_err(|e| format!("创建 {} 失败: {}", dst.display(), e))?;
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut src_dirs: Vec<(usize, PathBuf)> = Vec::new();
    let mut dst_dirs: Vec<(usize, PathBuf)> = vec![(0, dst.to_path_buf())];
    match move_tree_recursive(src, dst, &mut moved, &mut src_dirs, &mut dst_dirs) {
        Ok(()) => {
            remove_dirs_bottom_up(&mut src_dirs, log);
            if let Some((attrs, created, accessed, modified)) = dir_meta {
                let _ = apply_file_meta(dst, attrs, &created, &accessed, &modified);
            }
            log(&format!(
                "  已跨卷移动 {} 个文件: {} -> {}",
                moved.len(),
                src.display(),
                dst.display()
            ));
            Ok(())
        }
        Err(e) => {
            log(&format!("  跨卷移动失败，尝试回滚: {}", e));
            let mut rollback_fail = 0usize;
            for (from, to) in moved.iter().rev() {
                if let Err(er) = move_file_native(to, from) {
                    rollback_fail += 1;
                    log(&format!(
                        "  回滚失败 {} -> {}: {}",
                        to.display(),
                        from.display(),
                        er
                    ));
                }
            }
            remove_dirs_bottom_up(&mut dst_dirs, &mut |_| {});
            if rollback_fail == 0 {
                Err(format!("移动失败，已回滚到原位置: {}", e))
            } else {
                Err(format!(
                    "移动失败且 {} 个文件回滚失败，数据可能分散在源/目标目录: {}",
                    rollback_fail, e
                ))
            }
        }
    }
}

/// 迁移事务日志：记录「已重定向、文件尚未搬完」的项，供异常退出后自动回滚
#[derive(Clone, Debug)]
pub(crate) struct MigrationJournalEntry {
    pub(crate) done: bool,
    pub(crate) def_index: usize,
    pub(crate) src: PathBuf,
    pub(crate) dst: PathBuf,
}

pub(crate) const MIGRATION_JOURNAL_HEADER: &str = "WRK-MIG-JOURNAL-V1";

pub(crate) fn migration_journal_path() -> PathBuf {
    PathBuf::from(default_backup_root()).join("MigrationJournal.txt")
}

pub(crate) fn load_migration_journal() -> Vec<MigrationJournalEntry> {
    load_migration_journal_from(&migration_journal_path())
}

pub(crate) fn load_migration_journal_from(path: &Path) -> Vec<MigrationJournalEntry> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut lines = text.lines();
    // 头校验：首行必须是 WRK-MIG-JOURNAL-V1（容忍 \r\n），否则视为空日志。
    // 避免把损坏或无关文本当记录解析后触发错误的重定向/回滚
    let header = lines.next().unwrap_or("");
    if header.trim_end() != MIGRATION_JOURNAL_HEADER {
        return Vec::new();
    }
    let mut out = Vec::new();
    for line in lines {
        let mut parts = line.split('\t');
        let (Some(state), Some(idx), Some(src), Some(dst)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        // 第 5 列记录 KNOWN_FOLDERS 的 dir_name:按目录名重新定位索引,
        // 避免版本升级调整 KNOWN_FOLDERS 顺序后 def_index 错位,把错误
        // 的 Known Folder 重定向回旧路径。缺此列时回退用 def_index
        let dir_name_col = parts.next().map(str::trim);
        let resolved = dir_name_col
            .filter(|dn| !dn.is_empty())
            .and_then(|dn| {
                KNOWN_FOLDERS
                    .iter()
                    .position(|d| d.dir_name.eq_ignore_ascii_case(dn))
            })
            .or_else(|| {
                let i = idx.parse::<usize>().ok()?;
                (i < KNOWN_FOLDERS.len()).then_some(i)
            });
        if let Some(def_index) = resolved {
            out.push(MigrationJournalEntry {
                done: state == "DONE",
                def_index,
                src: PathBuf::from(src),
                dst: PathBuf::from(dst),
            });
        }
    }
    out
}

pub(crate) fn save_migration_journal(entries: &[MigrationJournalEntry]) -> Result<(), String> {
    save_migration_journal_to(&migration_journal_path(), entries)
}

pub(crate) fn save_migration_journal_to(
    path: &Path,
    entries: &[MigrationJournalEntry],
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建目录 {} 失败: {}", parent.display(), e))?;
    }
    let mut text = format!("{}\n", MIGRATION_JOURNAL_HEADER);
    for e in entries {
        text.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\n",
            if e.done { "DONE" } else { "PENDING" },
            e.def_index,
            e.src.display(),
            e.dst.display(),
            KNOWN_FOLDERS[e.def_index].dir_name
        ));
    }
    atomic_write(path, text.as_bytes())
}

/// 把 dst 目录树中的内容逐文件移回 src 对应位置，用于跨卷迁移中断后
/// src/dst 双端均非空的合并回滚（整目录 move 会因 src 非空被拒绝）。
/// src 已存在的同名文件跳过并记录；返回移动的文件数与明细日志。
fn merge_move_back(
    dst: &Path,
    src: &Path,
    log: &mut dyn FnMut(&str),
) -> Result<(usize, Vec<String>), String> {
    let mut moved = 0usize;
    let mut notes: Vec<String> = Vec::new();
    let mut stack = vec![(dst.to_path_buf(), src.to_path_buf())];
    while let Some((from_dir, to_dir)) = stack.pop() {
        let entries = fs::read_dir(&from_dir)
            .map_err(|e| format!("读取目录 {} 失败: {}", from_dir.display(), e))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("读取目录项失败: {}", e))?;
            let from = entry.path();
            let to = to_dir.join(entry.file_name());
            if is_reparse_point(&from) {
                return Err(format!(
                    "包含符号链接/重解析点，已中止合并回滚: {}",
                    from.display()
                ));
            }
            if from.is_dir() {
                if !to.exists() {
                    fs::create_dir_all(&to)
                        .map_err(|e| format!("创建 {} 失败: {}", to.display(), e))?;
                }
                stack.push((from, to));
            } else if !to.exists() {
                move_file_native(&from, &to)?;
                moved += 1;
            } else {
                notes.push(format!(
                    "  同名文件两侧均存在，保留原位置文件: {}",
                    to.display()
                ));
            }
        }
    }
    // 合并后自底向上清理 dst 中已搬空的目录（跳过仍非空的目录）
    let mut dirs: Vec<(usize, PathBuf)> = Vec::new();
    let mut dstack = vec![(0usize, dst.to_path_buf())];
    while let Some((depth, d)) = dstack.pop() {
        if let Ok(entries) = fs::read_dir(&d) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    dstack.push((depth + 1, p));
                }
            }
        }
        dirs.push((depth, d));
    }
    remove_dirs_bottom_up(&mut dirs, log);
    Ok((moved, notes))
}

/// 启动时检测并回滚未完成的迁移：优先恢复 Known Folder 指向，再搬回数据
pub(crate) fn recover_pending_migrations() -> Option<String> {
    let mut entries = load_migration_journal();
    if !entries.iter().any(|e| !e.done) {
        return None;
    }
    let mut lines = Vec::new();
    for idx in (0..entries.len()).rev() {
        if entries[idx].done {
            continue;
        }
        let e = entries[idx].clone();
        let def = &KNOWN_FOLDERS[e.def_index];
        // 源位置已消失或为空、目标位置有数据：说明数据搬移已基本完成
        // （如完成标记落盘前崩溃、或崩溃后重装重建了空目录）。此时按
        // “完成迁移”处理（重新指向 dst），而不是回滚——避免把 Known Folder
        // 指回空目录造成桌面/文档“空了”的假象
        let src_gone = !e.src.exists();
        let src_empty = e.src.is_dir() && dir_is_effectively_empty(&e.src);
        let dst_has_data = e.dst.is_dir() && !dir_is_effectively_empty(&e.dst);
        if (src_gone || src_empty) && dst_has_data {
            if set_known_folder_path(def, &e.dst).is_ok() {
                entries[idx].done = true;
                lines.push(format!(
                    "{}：原位置已空且数据在 {}，已按完成迁移处理并保持指向",
                    def.label,
                    e.dst.display()
                ));
            } else {
                lines.push(format!(
                    "{}：无法将已知文件夹指向 {}，请检查后手工处理",
                    def.label,
                    e.dst.display()
                ));
            }
            continue;
        }
        let restored = set_known_folder_path(def, &e.src).is_ok();
        let moved_back = if e.dst.exists() && e.dst.is_dir() {
            if src_gone || src_empty {
                // src 空/不存在且 dst 无数据：整目录搬回（目标为空可安全重命名）
                match move_directory(&e.dst, &e.src, &mut |_| {}) {
                    Ok(()) => true,
                    Err(err) => {
                        lines.push(format!(
                            "{}：数据回搬失败，请手工将 {} 移回 {}（{}）",
                            def.label,
                            e.dst.display(),
                            e.src.display(),
                            err
                        ));
                        false
                    }
                }
            } else {
                // src/dst 双端均非空（跨卷复制中断）：逐文件合并回滚
                let mut notes: Vec<String> = Vec::new();
                let mut merge_log = |s: &str| notes.push(s.to_string());
                let result = merge_move_back(&e.dst, &e.src, &mut merge_log);
                drop(merge_log);
                match result {
                    Ok((n, extra)) => {
                        lines.push(format!(
                            "{}：已把 {} 个文件合并回原位置 {}",
                            def.label,
                            n,
                            e.src.display()
                        ));
                        lines.extend(extra);
                        true
                    }
                    Err(err) => {
                        lines.push(format!(
                            "{}：数据合并回滚失败，数据分散于 {} 与 {}，请手工合并（{}）",
                            def.label,
                            e.src.display(),
                            e.dst.display(),
                            err
                        ));
                        false
                    }
                }
            }
        } else {
            true
        };
        if restored && moved_back {
            entries[idx].done = true;
            lines.push(format!("{}：已恢复原位置与已知文件夹指向", def.label));
        } else {
            lines.push(format!(
                "{}：已知文件夹恢复{}，请检查后手工处理",
                def.label,
                if restored { "成功" } else { "失败" }
            ));
        }
    }
    if let Err(err) = save_migration_journal(&entries) {
        lines.push(format!("保存迁移事务日志失败: {}", err));
    }
    Some(lines.join("\n"))
}

/// 迁移/重新关联选中的个人文件夹。返回 (成功数, 跳过/失败数)。
pub(crate) fn migrate_personal_folders(
    selected: &[bool],
    base: &Path,
    log: &mut dyn FnMut(&str),
) -> Result<(usize, usize), String> {
    if selected.len() != KNOWN_FOLDERS.len() {
        return Err("迁移选择数量与支持的文件夹数量不一致。".into());
    }
    if !selected.iter().any(|&b| b) {
        return Err("请至少勾选一个要迁移的个人文件夹。".into());
    }
    let base_text = base.to_string_lossy();
    if base_text.trim().is_empty() || !base.is_absolute() {
        return Err("目标根目录必须是绝对路径（例如 D:\\Users\\张三）。".into());
    }
    if is_onedrive_managed(base) {
        return Err("目标根目录不能位于 OneDrive 同步目录内，请改选本地非系统盘目录。".into());
    }
    let sys_root = PathBuf::from(system_drive_root());
    if path_is_same_or_inside(base, &sys_root) || same_volume(base, &sys_root) {
        return Err(format!(
            "目标根目录位于系统盘（{}），无法实现释放系统盘空间；请选择非系统盘目录。",
            sys_root.display()
        ));
    }
    // base 不得位于任何已知文件夹内部（无论本次是否勾选），否则迁移结果语义混乱
    // （如“文档”内容出现在桌面，或历史已重定向的文件夹成为迁移目标的父目录）。
    // 此校验须在创建目录之前完成，避免校验失败时已在源目录树内留下新建目录。
    for def in KNOWN_FOLDERS.iter() {
        if let Some(src) = known_folder_path(def) {
            if path_is_same_or_inside(base, &src) {
                return Err(format!(
                    "目标根目录（{}）不能位于待迁移的个人文件夹（{}）内部，请改选其他目录。",
                    base.display(),
                    src.display()
                ));
            }
        }
    }
    fs::create_dir_all(base)
        .map_err(|e| format!("创建目标根目录 {} 失败: {}", base.display(), e))?;
    log(&format!("目标根目录: {}", base.display()));
    let mut ok_count = 0usize;
    let mut skip_count = 0usize;

    for (idx, def) in KNOWN_FOLDERS.iter().enumerate() {
        if !selected[idx] {
            continue;
        }
        let Some(src) = known_folder_path(def) else {
            log(&format!(
                "[{}] 无法读取当前已知文件夹路径，跳过。",
                def.label
            ));
            skip_count += 1;
            continue;
        };
        let dst = base.join(def.dir_name);
        log(&format!(
            "[{}] {} -> {}",
            def.label,
            src.display(),
            dst.display()
        ));
        if paths_equal(&src, &dst) {
            log("  已位于目标位置，跳过。");
            skip_count += 1;
            continue;
        }
        if is_onedrive_managed(&src) {
            log("  当前目录由 OneDrive 接管，请在 OneDrive 设置中更改位置；已跳过。");
            skip_count += 1;
            continue;
        }
        if path_is_same_or_inside(&dst, &src) || path_is_same_or_inside(&src, &dst) {
            log("  源目录与目标目录存在包含关系，跳过以免误操作。");
            skip_count += 1;
            continue;
        }
        if is_reparse_point(&src) {
            log("  源目录本身是符号链接/重解析点，跳过。");
            skip_count += 1;
            continue;
        }
        if dst.exists() && !dst.is_dir() {
            log("  目标路径已存在且不是目录，跳过。");
            skip_count += 1;
            continue;
        }
        if dst.exists() && is_reparse_point(&dst) {
            log("  目标路径是符号链接/重解析点，跳过。");
            skip_count += 1;
            continue;
        }
        let src_is_dir = src.is_dir();
        let dst_nonempty = dst.exists() && !dir_is_effectively_empty(&dst);
        let src_empty = !src_is_dir || dir_is_effectively_empty(&src);
        if dst_nonempty {
            if src_empty {
                // 典型场景：WIM 重装后新用户目录为空，而旧数据仍在目标盘
                match set_known_folder_path(def, &dst) {
                    Ok(()) => {
                        log(
                            "  目标目录已有数据且源目录为空：直接重新关联（可用于 WIM 重装恢复）。",
                        );
                        ok_count += 1;
                    }
                    Err(e) => {
                        log(&format!("  重新关联失败: {}", e));
                        skip_count += 1;
                    }
                }
            } else {
                log("  目标目录已存在且非空，同时源目录仍有数据；为避免覆盖已跳过（请手工合并或更换目标根目录）。");
                skip_count += 1;
            }
            continue;
        }
        if !src_is_dir {
            log("  源目录不存在，跳过。");
            skip_count += 1;
            continue;
        }
        let mut files = 0u64;
        let mut bytes = 0u64;
        if let Err(e) = measure_dir(&src, &mut files, &mut bytes) {
            log(&format!("  预检查失败，跳过: {}", e));
            skip_count += 1;
            continue;
        }
        let cross_volume = !same_volume(&src, base);
        if cross_volume {
            // 跨卷移动在删除源前需要完整复制，额外预留 64 MiB 安全余量
            let reserve = bytes.saturating_add(64 * 1024 * 1024);
            if let Some(free) = free_bytes_for(base) {
                if free < reserve {
                    log(&format!(
                        "  目标磁盘可用空间不足（需要约 {} 字节含安全余量，可用 {} 字节），跳过。",
                        reserve, free
                    ));
                    skip_count += 1;
                    continue;
                }
            } else {
                log("  警告：无法读取目标磁盘可用空间，继续迁移。");
            }
            log(&format!(
                "  预检查通过：{} 个文件，约 {} 字节（跨卷移动，需要额外空间）。",
                files, bytes
            ));
        } else {
            log(&format!(
                "  预检查通过：{} 个文件，约 {} 字节（同卷重命名，不额外占用空间）。",
                files, bytes
            ));
        }
        // 官方「属性 → 位置 → 移动」顺序：先重定向 Known Folder，再搬移数据。
        // 写事务日志保证中途崩溃/断电时，下次启动可自动恢复指向并回搬数据。
        let mut journal = load_migration_journal();
        journal.retain(|e| !paths_equal(&e.src, &src) && !paths_equal(&e.dst, &dst));
        journal.push(MigrationJournalEntry {
            done: false,
            def_index: idx,
            src: src.clone(),
            dst: dst.clone(),
        });
        if let Err(e) = save_migration_journal(&journal) {
            // 事务日志是中断后自动回滚的唯一保障，写盘失败时不应继续迁移
            log(&format!(
                "  错误：写入迁移事务日志失败（{}）。为保障中途异常可自动回滚，本次迁移已中止；此前已完成的文件夹保持不变，可重新执行迁移。",
                e
            ));
            return Err(format!("写入迁移事务日志失败（{}），已中止本次迁移", e));
        }
        if let Err(e) = set_known_folder_path(def, &dst) {
            journal.retain(|e| !(e.def_index == idx && paths_equal(&e.src, &src)));
            let _ = save_migration_journal(&journal);
            log(&format!("  重定向已知文件夹失败: {}，未移动任何文件。", e));
            skip_count += 1;
            continue;
        }
        match move_directory(&src, &dst, log) {
            Ok(()) => {
                let verified = known_folder_path(def)
                    .map(|p| paths_equal(&p, &dst))
                    .unwrap_or(false);
                if verified {
                    log(&format!("  完成：已重定向并移动到 {}", dst.display()));
                } else {
                    log(&format!(
                        "  完成：已重定向到 {}（回读路径略有差异，可能为规范化差异）",
                        dst.display()
                    ));
                }
                ok_count += 1;
            }
            Err(e) => {
                log(&format!(
                    "  移动文件失败: {}，尝试恢复已知文件夹指向并回退数据...",
                    e
                ));
                let restored = set_known_folder_path(def, &src).is_ok();
                let moved_back = if dst.exists() && dst.is_dir() {
                    move_directory(&dst, &src, log).is_ok()
                } else {
                    true
                };
                if restored && moved_back {
                    journal.retain(|e| !(e.def_index == idx && paths_equal(&e.src, &src)));
                    let _ = save_migration_journal(&journal);
                    log("  已恢复原位置与已知文件夹指向。");
                } else {
                    log(&format!(
                        "  未能完全回滚（数据可能位于 {}），已保留事务日志供下次启动恢复。",
                        dst.display()
                    ));
                }
                skip_count += 1;
                continue;
            }
        }
        if let Some(entry) = journal
            .iter_mut()
            .find(|e| e.def_index == idx && paths_equal(&e.src, &src))
        {
            entry.done = true;
            if let Err(err) = save_migration_journal(&journal) {
                log(&format!(
                    "  警告：写入迁移事务日志失败（{}），重启后该迁移可能被再次提示恢复。",
                    err
                ));
            }
        }
    }
    log(&format!(
        "处理结束：成功 {} 个，跳过/失败 {} 个。建议注销或重启资源管理器后检查桌面/文档等位置。",
        ok_count, skip_count
    ));
    Ok((ok_count, skip_count))
}
