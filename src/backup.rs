//! 备份与恢复核心：目录树、布局文件、宿主刷新

use crate::ffi::{
    wide, wide_path_long, CloseHandle, CreateFileW, CreateToolhelp32Snapshot, GetFileAttributesW,
    GetFileTime, GetLastError, MoveFileExW, OpenProcess, Process32FirstW, Process32NextW,
    RegDeleteTreeW, SetFileAttributesW, SetFileTime, TerminateProcess, WaitForSingleObject,
    ERROR_SUCCESS, FILETIME, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GENERIC_READ,
    GENERIC_WRITE, GUID, HKEY_CURRENT_USER, INVALID_HANDLE_VALUE, KEY_ALL_ACCESS, KEY_READ,
    MOVEFILE_REPLACE_EXISTING, OPEN_EXISTING, PRESERVABLE_FILE_ATTRS, PROCESSENTRY32W,
    PROCESS_TERMINATE, REG_EXPAND_SZ, REG_SZ, SYNCHRONIZE, TH32CS_SNAPPROCESS, WAIT_FAILED,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use crate::layout::{build_win11_layout_json, extract_pin_items};
use crate::migrate::{free_bytes_for, is_reparse_point, known_folder_path, KnownFolderDef};
use crate::path::clean_raw_item;
use crate::registry::{
    collect_env_records, collect_layout_records, load_records, restore_records, root_hkey,
    save_records, RegKey, RegRecord, CLOUDSTORE, EXPLORER_ADVANCED,
};
use crate::util::{
    atomic_write, broadcast_environment_change, compatibility_note, computer_name,
    extract_layout_reference, is_cross_version, now_stamp, os_build, os_family, os_version,
    read_manifest_build, utf16_bytes_to_string,
};
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::ptr::null;
use std::ptr::null_mut;

pub(crate) const PROGRAMS_KNOWN_FOLDER: KnownFolderDef = KnownFolderDef {
    label: "当前用户程序菜单",
    dir_name: "Programs",
    guid: GUID::new(
        0xA77F5D77,
        0x2E2B,
        0x44C3,
        [0xA6, 0xA2, 0xAB, 0xA6, 0x01, 0x05, 0x4A, 0x51],
    ),
};
pub(crate) const COMMON_PROGRAMS_KNOWN_FOLDER: KnownFolderDef = KnownFolderDef {
    label: "所有用户程序菜单",
    dir_name: "CommonPrograms",
    guid: GUID::new(
        0x0139D44E,
        0x6AFE,
        0x49F2,
        [0x86, 0x90, 0x3D, 0xAF, 0xCA, 0xE6, 0xFF, 0xB8],
    ),
};

pub(crate) fn programs_dir(current_user: bool) -> Result<PathBuf, String> {
    // 优先使用 Shell Known Folder，兼容组策略重定向与 Known Folder 迁移；
    // 失败时回退 APPDATA / PROGRAMDATA 拼接。
    let def = if current_user {
        &PROGRAMS_KNOWN_FOLDER
    } else {
        &COMMON_PROGRAMS_KNOWN_FOLDER
    };
    if let Some(p) = known_folder_path(def) {
        return Ok(p);
    }
    let base = if current_user {
        std::env::var("APPDATA").map_err(|_| "无法获取 APPDATA".to_string())?
    } else {
        std::env::var("PROGRAMDATA").map_err(|_| "无法获取 PROGRAMDATA".to_string())?
    };
    Ok(PathBuf::from(base)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs"))
}

#[derive(Clone, Default)]
pub(crate) struct Selection {
    pub(crate) layout: bool,
    pub(crate) current_user: bool,
    pub(crate) all_users: bool,
    pub(crate) environment: bool,
}

/// PATH 值文本拆分为项（trim + 去引号），空项忽略；两侧同口径比较用
pub(crate) fn split_path_items(text: &str) -> Vec<String> {
    text.split(';')
        .map(clean_raw_item)
        .filter(|s| !s.is_empty())
        .collect()
}

/// 从备份记录还原 PATH 值的原始文本（REG_EXPAND_SZ 不展开，保证与当前值同口径比较）
pub(crate) fn path_record_text(rec: &RegRecord) -> String {
    if rec.ty == REG_SZ || rec.ty == REG_EXPAND_SZ {
        if rec.data.len() % 2 == 0 {
            utf16_bytes_to_string(&rec.data)
        } else {
            String::from_utf8_lossy(&rec.data)
                .trim_end_matches('\0')
                .to_string()
        }
    } else {
        String::new()
    }
}

/// 恢复环境变量前提示 PATH 差集：恢复按备份整值覆盖同名变量，
/// 目标机上备份之后新增的 PATH 项会被移除，提前列出供用户核对（同代/跨代恢复均适用）
pub(crate) fn warn_path_overwrite(recs: &[RegRecord], log: &mut dyn FnMut(&str)) {
    let mut handled = std::collections::HashSet::new();
    for rec in recs.iter().filter(|r| r.name.eq_ignore_ascii_case("Path")) {
        let tag = format!("{}|{}", rec.root, rec.key_path);
        if !handled.insert(tag) {
            continue;
        }
        let Ok(root) = root_hkey(&rec.root) else {
            continue;
        };
        let cur = match RegKey::open(root, &rec.key_path, KEY_READ).and_then(|k| k.value("Path")) {
            Ok(v) => utf16_bytes_to_string(&v.data),
            Err(e) => {
                log(&format!(
                    "提示：无法读取当前 {}\\{} 的 PATH（{}）；恢复后将被整值覆盖为备份内容。",
                    rec.root, rec.key_path, e
                ));
                continue;
            }
        };
        let bak_lower: std::collections::HashSet<String> = split_path_items(&path_record_text(rec))
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        let extra: Vec<String> = split_path_items(&cur)
            .into_iter()
            .filter(|s| !bak_lower.contains(&s.to_ascii_lowercase()))
            .collect();
        if !extra.is_empty() {
            log(&format!(
                "警告：恢复将按备份覆盖 {}\\{} 的 PATH；当前值中备份没有的 {} 项将被移除：{}",
                rec.root,
                rec.key_path,
                extra.len(),
                extra.join(" ; ")
            ));
        }
    }
}

/// 采集文件/目录的可移植属性与创建/访问/修改时间（目录需 FILE_FLAG_BACKUP_SEMANTICS）
pub(crate) fn capture_file_meta(path: &Path) -> Option<(u32, FILETIME, FILETIME, FILETIME)> {
    unsafe {
        let w = wide_path_long(path);
        let attrs = GetFileAttributesW(w.as_ptr());
        if attrs == u32::MAX {
            return None;
        }
        let h = CreateFileW(
            w.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            null_mut(),
        );
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        let empty = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut accessed, mut modified) = (empty, empty, empty);
        let ok = GetFileTime(h, &mut created, &mut accessed, &mut modified);
        CloseHandle(h);
        if ok == 0 {
            return None;
        }
        Some((attrs & PRESERVABLE_FILE_ATTRS, created, accessed, modified))
    }
}

/// 清除文件只读位（若已设置）；覆盖复制与写时间戳前调用，避免写入失败
pub(crate) fn clear_readonly_attr(path: &Path) {
    unsafe {
        let w = wide_path_long(path);
        let cur = GetFileAttributesW(w.as_ptr());
        if cur != u32::MAX && (cur & FILE_ATTRIBUTE_READONLY) != 0 {
            SetFileAttributesW(w.as_ptr(), cur & !FILE_ATTRIBUTE_READONLY);
        }
    }
}

/// 将属性与三段时间戳写回目标文件/目录；先清除只读位以免 SetFileTime 失败
pub(crate) fn apply_file_meta(
    path: &Path,
    attrs: u32,
    created: &FILETIME,
    accessed: &FILETIME,
    modified: &FILETIME,
) -> bool {
    clear_readonly_attr(path);
    unsafe {
        let w = wide_path_long(path);
        let h = CreateFileW(
            w.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            null_mut(),
        );
        let mut ok = false;
        if h != INVALID_HANDLE_VALUE {
            ok = SetFileTime(h, created, accessed, modified) != 0;
            CloseHandle(h);
        }
        // 目录位由文件系统维护，其余可移植属性（隐藏/系统/只读/存档等）按源恢复
        let desired = attrs & !FILE_ATTRIBUTE_DIRECTORY;
        if desired != 0 && SetFileAttributesW(w.as_ptr(), desired) == 0 {
            ok = false;
        }
        ok
    }
}

pub(crate) fn copy_tree(
    src: &Path,
    dst: &Path,
    log: &mut dyn FnMut(&str),
) -> Result<(usize, usize), String> {
    let mut files = 0usize;
    let mut errors = 0usize;
    if !src.exists() {
        return Ok((0, 0));
    }
    if !src.is_dir() {
        return Err(format!("源路径不是目录: {}", src.display()));
    }
    if is_reparse_point(src) {
        return Err(format!(
            "源目录是符号链接/重解析点，已跳过: {}",
            src.display()
        ));
    }
    let root_meta = capture_file_meta(src);
    fs::create_dir_all(dst).map_err(|e| format!("创建 {} 失败: {}", dst.display(), e))?;
    type DirMeta = (u32, FILETIME, FILETIME, FILETIME);
    enum Task {
        Enter {
            from: PathBuf,
            to: PathBuf,
            meta: Option<DirMeta>,
        },
        ApplyMeta {
            to: PathBuf,
            meta: DirMeta,
        },
    }
    // 显式栈迭代：避免深层目录递归耗尽工作线程栈；ApplyMeta 在后序阶段恢复目录时间戳
    let mut stack = vec![Task::Enter {
        from: src.to_path_buf(),
        to: dst.to_path_buf(),
        meta: root_meta,
    }];
    while let Some(task) = stack.pop() {
        match task {
            Task::Enter { from, to, meta } => {
                if let Some(m) = meta {
                    stack.push(Task::ApplyMeta {
                        to: to.clone(),
                        meta: m,
                    });
                }
                let entries = match fs::read_dir(&from) {
                    Ok(v) => v,
                    Err(e) => {
                        errors += 1;
                        log(&format!("  读取 {} 失败: {}", from.display(), e));
                        continue;
                    }
                };
                for entry in entries {
                    let entry = match entry {
                        Ok(v) => v,
                        Err(e) => {
                            errors += 1;
                            log(&format!("  枚举目录项失败 {}: {}", from.display(), e));
                            continue;
                        }
                    };
                    let child_from = entry.path();
                    let child_to = to.join(entry.file_name());
                    let ft = match entry.file_type() {
                        Ok(v) => v,
                        Err(e) => {
                            errors += 1;
                            log(&format!(
                                "  读取文件类型失败 {}: {}",
                                child_from.display(),
                                e
                            ));
                            continue;
                        }
                    };
                    if is_reparse_point(&child_from) {
                        errors += 1;
                        log(&format!(
                            "  跳过符号链接/重解析点: {}",
                            child_from.display()
                        ));
                        continue;
                    }
                    if ft.is_dir() {
                        let dmeta = capture_file_meta(&child_from);
                        match fs::create_dir(&child_to) {
                            Ok(()) => stack.push(Task::Enter {
                                from: child_from,
                                to: child_to,
                                meta: dmeta,
                            }),
                            Err(e) => {
                                errors += 1;
                                log(&format!("  创建目录 {} 失败: {}", child_to.display(), e));
                            }
                        }
                    } else if ft.is_file() {
                        let meta = capture_file_meta(&child_from);
                        let mut copied = fs::copy(&child_from, &child_to);
                        if copied.is_err() && child_to.exists() {
                            // 目标为只读文件时 fs::copy 覆盖会失败：清除只读位后重试一次
                            clear_readonly_attr(&child_to);
                            copied = fs::copy(&child_from, &child_to);
                        }
                        match copied {
                            Ok(_) => {
                                files += 1;
                                if let Some((attrs, c, a, m)) = meta {
                                    if !apply_file_meta(&child_to, attrs, &c, &a, &m) {
                                        log(&format!(
                                            "  文件属性/时间戳恢复失败: {}",
                                            child_to.display()
                                        ));
                                    }
                                }
                            }
                            Err(e) => {
                                errors += 1;
                                log(&format!("  文件复制失败 {}: {}", child_from.display(), e));
                            }
                        }
                    }
                }
            }
            Task::ApplyMeta { to, meta } => {
                let (attrs, c, a, m) = meta;
                if !apply_file_meta(&to, attrs, &c, &a, &m) {
                    log(&format!("  目录属性/时间戳恢复失败: {}", to.display()));
                }
            }
        }
    }
    Ok((files, errors))
}

pub(crate) const START_HOST_REL: &str =
    "Packages\\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\\LocalState";
pub(crate) const SHELL_REL: &str = "Microsoft\\Windows\\Shell";

pub(crate) fn local_app_data() -> Result<PathBuf, String> {
    std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .map_err(|_| "无法获取 LOCALAPPDATA".to_string())
}

pub(crate) fn backup_file_if_exists(src: &Path, dst: &Path, log: &mut dyn FnMut(&str)) -> bool {
    if !src.is_file() {
        return false;
    }
    let meta = capture_file_meta(src);
    match fs::copy(src, dst) {
        Ok(_) => {
            if let Some((attrs, c, a, m)) = meta {
                if !apply_file_meta(dst, attrs, &c, &a, &m) {
                    log(&format!("  文件属性/时间戳恢复失败: {}", dst.display()));
                }
            }
            true
        }
        Err(e) => {
            log(&format!(
                "  文件备份失败 {}（可能被占用）: {}",
                src.display(),
                e
            ));
            false
        }
    }
}

/// 备份 start.bin / start2.bin / LayoutModification.* / Caches / StartPage / TileDataLayer
pub(crate) fn backup_layout_files(dir: &Path, log: &mut dyn FnMut(&str)) -> usize {
    let local = match local_app_data() {
        Ok(v) => v,
        Err(e) => {
            log(&format!("布局文件备份跳过: {}", e));
            return 0;
        }
    };
    let shell_dst = dir.join("shell_layout");
    if let Err(e) = fs::create_dir_all(&shell_dst) {
        log(&format!("  创建 {} 失败: {}", shell_dst.display(), e));
        return 0;
    }
    let mut count = 0usize;
    let host = local.join(START_HOST_REL);
    for name in ["start.bin", "start2.bin"] {
        if backup_file_if_exists(&host.join(name), &shell_dst.join(name), log) {
            count += 1;
        }
    }
    let shell_src = local.join(SHELL_REL);
    for name in ["LayoutModification.xml", "LayoutModification.json"] {
        if backup_file_if_exists(&shell_src.join(name), &shell_dst.join(name), log) {
            count += 1;
        }
    }
    for (rel, sub) in [
        ("Microsoft\\Windows\\Caches", "layout_caches"),
        (
            "Microsoft\\Windows\\Explorer\\StartPage",
            "explorer_start_page",
        ),
        ("TileDataLayer\\Database", "tiledatalayer_database"),
    ] {
        let src = local.join(rel);
        if src.is_dir() {
            match copy_tree(&src, &dir.join(sub), log) {
                Ok((f, e)) => {
                    count += f;
                    if e > 0 {
                        log(&format!("  {} 备份有 {} 个文件失败", sub, e));
                    }
                }
                Err(e) => log(&format!("  {} 备份失败: {}", sub, e)),
            }
        }
    }
    count
}

/// 同代恢复布局文件（start.bin / start2.bin / LayoutModification.*）
pub(crate) fn restore_layout_files(dir: &Path, log: &mut dyn FnMut(&str)) -> usize {
    let src_dir = dir.join("shell_layout");
    if !src_dir.is_dir() {
        return 0;
    }
    let local = match local_app_data() {
        Ok(v) => v,
        Err(e) => {
            log(&format!("恢复布局文件跳过: {}", e));
            return 0;
        }
    };
    let mut count = 0usize;
    for (name, dest) in [
        ("start.bin", local.join(START_HOST_REL).join("start.bin")),
        ("start2.bin", local.join(START_HOST_REL).join("start2.bin")),
        (
            "LayoutModification.xml",
            local.join(SHELL_REL).join("LayoutModification.xml"),
        ),
        (
            "LayoutModification.json",
            local.join(SHELL_REL).join("LayoutModification.json"),
        ),
    ] {
        let src = src_dir.join(name);
        if !src.is_file() {
            continue;
        }
        if let Some(parent) = dest.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                log(&format!("  创建 {} 失败: {}", parent.display(), e));
                continue;
            }
        }
        // 先复制到同目录临时文件再原子替换：直接覆盖 start2.bin 若中途失败
        // 会留下截断文件（与 atomic_write 同语义）
        let tmp = dest.with_extension("wrk_tmp");
        let _ = fs::remove_file(&tmp);
        match fs::copy(&src, &tmp) {
            Ok(_) => {
                let tw = wide_path_long(&tmp);
                let dw = wide_path_long(&dest);
                let ok =
                    unsafe { MoveFileExW(tw.as_ptr(), dw.as_ptr(), MOVEFILE_REPLACE_EXISTING) };
                if ok != 0 {
                    count += 1;
                    log(&format!("  已恢复布局文件 {}", dest.display()));
                } else {
                    let _ = fs::remove_file(&tmp);
                    let rc = unsafe { GetLastError() };
                    log(&format!(
                        "  恢复布局文件失败 {}: 错误代码 {}",
                        dest.display(),
                        rc
                    ));
                }
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                log(&format!("  恢复布局文件失败 {}: {}", dest.display(), e))
            }
        }
    }
    count
}

/// 终止 StartMenuExperienceHost 以丢弃旧缓存；Windows 会自动重新拉起该宿主进程
pub(crate) fn refresh_start_host(log: &mut dyn FnMut(&str)) {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            log("  无法枚举进程以刷新开始菜单宿主。");
            return;
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            cntUsage: 0,
            th32ProcessID: 0,
            th32DefaultHeapID: 0,
            th32ModuleID: 0,
            cntThreads: 0,
            th32ParentProcessID: 0,
            pcPriClassBase: 0,
            dwFlags: 0,
            szExeFile: [0; 260],
        };
        let mut found = 0usize;
        let mut terminated = 0usize;
        let mut denied = 0usize;
        let mut ok = Process32FirstW(snap, &mut entry);
        while ok != 0 {
            // szExeFile 是固定长数组，API 只保证写入字符串与结尾 NUL；
            // 后续残留旧数据必须忽略，因此只取到第一个 NUL 为止。
            let end = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            if name.eq_ignore_ascii_case("StartMenuExperienceHost.exe") {
                found += 1;
                // 必须同时请求 SYNCHRONIZE，否则 WaitForSingleObject 会因权限不足直接返回 WAIT_FAILED
                let h = OpenProcess(PROCESS_TERMINATE | SYNCHRONIZE, 0, entry.th32ProcessID);
                if h.is_null() {
                    denied += 1;
                    log(&format!(
                        "  无法打开宿主进程 PID={}: {}",
                        entry.th32ProcessID,
                        std::io::Error::last_os_error()
                    ));
                } else {
                    if TerminateProcess(h, 0) != 0 {
                        terminated += 1;
                        // 等待宿主真正退出（最多 5 秒）：Windows 对布局二进制有内存缓存，
                        // 进程未完全退出时改注册表/删缓存可能被退出前落盘覆盖
                        let wr = WaitForSingleObject(h, 5000);
                        if wr != WAIT_OBJECT_0 {
                            let why = if wr == WAIT_TIMEOUT {
                                "超时".to_string()
                            } else if wr == WAIT_FAILED {
                                format!("失败（{}）", std::io::Error::last_os_error())
                            } else {
                                format!("失败（代码 {}）", wr)
                            };
                            log(&format!(
                                "  等待宿主进程 PID={} 退出{}，新布局可能需重启后生效。",
                                entry.th32ProcessID, why
                            ));
                        }
                    } else {
                        denied += 1;
                        log(&format!(
                            "  终止宿主进程 PID={} 失败: {}",
                            entry.th32ProcessID,
                            std::io::Error::last_os_error()
                        ));
                    }
                    CloseHandle(h);
                }
            }
            ok = Process32NextW(snap, &mut entry);
        }
        CloseHandle(snap);
        if terminated > 0 {
            log(&format!(
                "已重置开始菜单宿主进程（{} 个），布局将重新加载。",
                terminated
            ));
            if denied > 0 {
                log(&format!(
                    "  另有 {} 个宿主进程无法终止（可能权限不足）。",
                    denied
                ));
            }
        } else if found > 0 {
            log(&format!(
                "发现 {} 个开始菜单宿主进程但均无法终止（拒绝访问或权限不足），新布局将在下次登录生效。",
                found
            ));
        } else {
            log("未发现运行中的开始菜单宿主进程，新布局将在下次登录生效。");
        }
    }
}

/// 删除 HKCU CloudStore 中含 start 的顶层键（先做快照才可调用）
/// 收集备份记录中 CloudStore 下的顶层键名（小写），供恢复时差集删除保留
fn cloudstore_top_keys(recs: &[RegRecord]) -> std::collections::HashSet<String> {
    let prefix = format!("{}\\", CLOUDSTORE);
    recs.iter()
        .filter(|r| r.root.eq_ignore_ascii_case("HKCU"))
        .filter_map(|r| r.key_path.strip_prefix(&prefix))
        .filter(|rest| !rest.is_empty())
        .map(|rest| rest.split('\\').next().unwrap_or(rest).to_ascii_lowercase())
        .collect()
}

pub(crate) fn delete_start_layout_keys(
    keep: &std::collections::HashSet<String>,
    log: &mut dyn FnMut(&str),
) -> usize {
    let root = match RegKey::open(HKEY_CURRENT_USER, CLOUDSTORE, KEY_ALL_ACCESS) {
        Ok(k) => k,
        Err(e) => {
            log(&format!("  无法打开 CloudStore 键: {}", e));
            return 0;
        }
    };
    let mut deleted = 0usize;
    let subs = match root.sub_keys() {
        Ok(v) => v,
        Err(e) => {
            // 枚举失败意味着可能存在未被发现的 start 键，必须醒目提示而不是静默返回 0
            log(&format!(
                "  枚举 CloudStore 子键失败（{}），本步删除已中止，CloudStore 中可能残留 start 键。",
                e
            ));
            return 0;
        }
    };
    for sub in subs {
        let lower = sub.to_ascii_lowercase();
        if !lower.contains("start") {
            continue;
        }
        // 差集删除：备份记录中已写回的键保留，只清理目标机多余的旧 start 键，
        // 避免按同一 contains("start") 集合“先写后删”把刚恢复的键又删掉
        if keep.contains(&lower) {
            continue;
        }
        let w = wide(&sub);
        let rc = unsafe { RegDeleteTreeW(root.0, w.as_ptr()) };
        if rc == ERROR_SUCCESS {
            deleted += 1;
        } else {
            log(&format!(
                "  删除 CloudStore 子键 {} 失败（代码 {}）",
                sub, rc
            ));
        }
    }
    deleted
}

pub(crate) fn unique_dir(parent: &Path, prefix: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(parent).map_err(|e| format!("创建目录 {} 失败: {}", parent.display(), e))?;
    let mut candidate = parent.join(format!("{}{}", prefix, now_stamp()));
    let mut n = 2;
    // 有界重试：避免并发或文件锁导致无限循环
    while candidate.exists() {
        if n > 1000 {
            return Err(format!(
                "无法在 {} 下分配唯一备份目录（尝试超限）",
                parent.display()
            ));
        }
        candidate = parent.join(format!("{}{}_{}", prefix, now_stamp(), n));
        n += 1;
    }
    fs::create_dir(&candidate)
        .map_err(|e| format!("创建目录 {} 失败: {}", candidate.display(), e))?;
    Ok(candidate)
}

pub(crate) fn do_backup(
    root: &Path,
    sel: &Selection,
    log: &mut dyn FnMut(&str),
) -> Result<PathBuf, String> {
    // 备份时确保程序当前目录下的默认 Backups 目录存在（不存在则新建）
    let _ = crate::gui::ensure_default_backup_dir();
    // 空间预检放在 unique_dir 之前，避免空间不足报错时留下空备份目录
    match free_bytes_for(root) {
        Some(free) if free < 32 * 1024 * 1024 => {
            return Err(format!(
                "备份目标所在磁盘可用空间不足（{} MiB < 32 MiB），已中止备份以避免产生残缺备份。",
                free / (1024 * 1024)
            ));
        }
        Some(free) if free < 128 * 1024 * 1024 => {
            log(&format!(
                "提示：备份目标磁盘可用空间仅 {} MiB，备份较大目录时可能不足。",
                free / (1024 * 1024)
            ));
        }
        None => log("无法查询备份目标磁盘可用空间，将继续尝试备份。"),
        _ => {}
    }
    let dir = unique_dir(root, "Backup_")?;
    log(&format!("备份目录: {}", dir.display()));
    let mut modules = Vec::new();

    if sel.layout {
        let recs = collect_layout_records(log)?;
        save_records(&dir.join("start_menu_layout.txt"), &recs)?;
        log(&format!("开始菜单布局: 已导出 {} 条注册表记录", recs.len()));
        let files = backup_layout_files(&dir, log);
        log(&format!("开始菜单布局文件: 已备份 {} 个文件（start.bin / start2.bin / LayoutModification.* / 缓存与开始页）", files));
        modules.push("开始菜单布局");
    }
    if sel.current_user {
        let src = programs_dir(true)?;
        let (f, e) = copy_tree(&src, &dir.join("programs_current_user"), log)?;
        log(&format!("程序菜单(当前用户): {} 个文件，{} 个失败", f, e));
        modules.push("程序菜单(当前用户)");
    }
    if sel.all_users {
        let src = programs_dir(false)?;
        let (f, e) = copy_tree(&src, &dir.join("programs_all_users"), log)?;
        log(&format!("程序菜单(所有用户): {} 个文件，{} 个失败", f, e));
        modules.push("程序菜单(所有用户)");
    }
    if sel.environment {
        let recs = collect_env_records()?;
        save_records(&dir.join("environment.txt"), &recs)?;
        log(&format!("环境变量: 已导出 {} 条记录", recs.len()));
        modules.push("环境变量");
    }

    let manifest = format!(
        "开始菜单与环境变量备份清单\n\
         FORMAT=1\n\
         CREATED={}\n\
         COMPUTER={}\n\
         OS_NAME={}\n\
         OS_FAMILY={}\n\
         OS_BUILD={}\n\
         MODULES={}\n",
        now_stamp(),
        computer_name(),
        os_version(),
        os_family(),
        os_build(),
        modules.join(" | ")
    );
    atomic_write(&dir.join("manifest.txt"), manifest.as_bytes())
        .map_err(|e| format!("写入清单失败: {}", e))?;
    log("备份完成。");
    Ok(dir)
}

pub(crate) fn do_restore(
    dir: &Path,
    sel: &Selection,
    apply_pins: bool,
    log: &mut dyn FnMut(&str),
) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("备份目录不存在: {}", dir.display()));
    }
    log(&format!("当前系统: {} ({})", os_version(), os_family()));
    let mut restore_fail = 0usize;
    if let Some(note) = compatibility_note(dir) {
        log(&note.replace('\n', " "));
    }
    // 恢复前自动快照当前布局与环境变量，便于回退；快照失败不应阻断恢复
    let mut snap_ok = false;
    let mut snap_start2_saved = false;
    match unique_dir(dir, "_before_restore_") {
        Ok(snap) => {
            log(&format!("恢复前安全快照: {}", snap.display()));
            if sel.layout {
                match collect_layout_records(log) {
                    Ok(recs) => {
                        if recs.is_empty() {
                            log("警告：快照未采集到任何开始菜单布局记录，为安全起见将不清理目标机旧布局键。");
                        } else {
                            match save_records(&snap.join("start_menu_layout.txt"), &recs) {
                                Ok(()) => snap_ok = true,
                                Err(e) => log(&format!(
                                    "警告：布局快照写入失败（{}），本次布局恢复不可经快照回退。",
                                    e
                                )),
                            }
                        }
                    }
                    Err(e) => log(&format!(
                        "警告：布局快照采集失败（{}），为安全起见将不清理目标机旧布局键。",
                        e
                    )),
                }
                backup_layout_files(&snap, log);
                snap_start2_saved = snap.join("shell_layout").join("start2.bin").is_file();
            }
            if sel.environment {
                match collect_env_records() {
                    Ok(recs) => {
                        if let Err(e) = save_records(&snap.join("environment.txt"), &recs) {
                            log(&format!(
                                "警告：环境变量快照写入失败（{}），本次环境变量恢复不可经快照回退。",
                                e
                            ));
                        }
                    }
                    Err(e) => log(&format!(
                        "警告：环境变量快照采集失败（{}），本次环境变量恢复不可经快照回退。",
                        e
                    )),
                }
            }
        }
        Err(e) => {
            // 快照是唯一的回退手段：失败时必须醒目提示不可回退风险
            log("══════════════════════════════════════════");
            log(&format!("警告：无法创建恢复前安全快照（{}）。", e));
            log("警告：本次恢复将无法回退；若写回失败，布局/环境变量可能丢失。");
            log("建议：先执行一次完整备份，或确认磁盘可写后再恢复。");
            log("══════════════════════════════════════════");
        }
    }

    if sel.layout {
        let f = dir.join("start_menu_layout.txt");
        let cross_version = is_cross_version(dir);
        let recs = if f.exists() {
            match load_records(&f) {
                Ok(v) => Some(v),
                Err(e) => {
                    log(&format!(
                        "警告：解析 {} 失败（{}），跳过布局恢复。",
                        f.display(),
                        e
                    ));
                    None
                }
            }
        } else {
            None
        };
        if cross_version {
            let recs_ref: &[RegRecord] = recs.as_deref().unwrap_or(&[]);
            log("跨版本兼容模式：Win10/Win11 的 CloudStore 二进制格式不同，跳过布局直接覆盖。");
            // 仅恢复 Explorer\Advanced 中跨版本通用的开始菜单设置
            let safe: Vec<RegRecord> = recs_ref
                .iter()
                .filter(|r| r.key_path.eq_ignore_ascii_case(EXPLORER_ADVANCED))
                .cloned()
                .collect();
            if !safe.is_empty() {
                let (ok, fail) = restore_records(&safe, log);
                log(&format!("恢复通用开始菜单设置: 成功 {}，失败 {}", ok, fail));
            }
            let reference = extract_layout_reference(recs_ref);
            let ref_path = dir.join("layout_reference.txt");
            match atomic_write(&ref_path, reference.as_bytes()) {
                Ok(()) => log(&format!("已生成原固定项参考清单: {}", ref_path.display())),
                Err(e) => log(&format!("写入参考清单失败: {}", e)),
            }
            let pins = extract_pin_items(dir, recs_ref);
            let json = build_win11_layout_json(&pins);
            let json_path = dir.join("LayoutModification.json");
            match atomic_write(&json_path, json.as_bytes()) {
                Ok(()) => log(&format!(
                    "已生成 Win11 固定项布局 {}（{} 项）",
                    json_path.display(),
                    pins.len()
                )),
                Err(e) => log(&format!("写入 LayoutModification.json 失败: {}", e)),
            }
            if apply_pins && os_family() == "Win11" {
                log("提示：LayoutModification.json 的 applyOnce 属性自 Win11 24H2 (Build 26100) + KB5062660 起生效；更早版本会忽略该属性，固定项可能在每次登录时被重新应用。");
                log("提示：受管环境也可将上述 JSON 通过 ConfigureStartPins 策略（CSP，Win11 21H2+）部署，效果更稳定。");
                if pins.is_empty() {
                    log("未从备份中识别出可迁移的固定项，跳过自动应用。");
                } else if let Ok(local) = local_app_data() {
                    let target = local.join(SHELL_REL).join("LayoutModification.json");
                    if let Err(e) = fs::create_dir_all(target.parent().unwrap_or(&local)) {
                        log(&format!("自动应用失败，无法创建目标目录: {}", e));
                    } else {
                        refresh_start_host(log);
                        match atomic_write(&target, json.as_bytes()) {
                            Ok(()) => {
                                log(&format!(
                                    "已自动应用 Win11 固定项布局: {}",
                                    target.display()
                                ));
                                if snap_ok {
                                    // 删除 start2.bin 与开始菜单缓存，使宿主重启后重新读取 LayoutModification.json
                                    let start2 = local.join(START_HOST_REL).join("start2.bin");
                                    if start2.is_file() {
                                        if snap_start2_saved {
                                            match fs::remove_file(&start2) {
                                                Ok(()) => log(&format!(
                                                    "已移除旧布局缓存 {}",
                                                    start2.display()
                                                )),
                                                Err(e) => log(&format!(
                                                    "移除旧布局缓存失败 {}: {}",
                                                    start2.display(),
                                                    e
                                                )),
                                            }
                                        } else {
                                            log("快照未成功保留旧 start2.bin，为安全起见跳过移除该文件。");
                                        }
                                    }
                                    // 跨代分支不写回 CloudStore 键，全部旧 start 缓存键都可清理
                                    let n = delete_start_layout_keys(
                                        &std::collections::HashSet::new(),
                                        log,
                                    );
                                    log(&format!("已清理 CloudStore 开始菜单缓存键 {} 个", n));
                                } else {
                                    log("安全快照不可用，跳过清理旧缓存；新固定项将在下次登录时尝试应用。");
                                }
                                refresh_start_host(log);
                            }
                            Err(e) => log(&format!("自动应用布局失败: {}", e)),
                        }
                    }
                }
            } else if apply_pins && os_family() != "Win11" {
                log("自动应用 Win11 固定项布局仅支持 Win11 目标系统，已跳过。");
            }
        } else if let Some(recs) = recs {
            if let Some(b) = read_manifest_build(dir) {
                let cur = os_build();
                if b != cur.to_string() {
                    log(&format!(
                        "提示：备份来自 Build {}，当前为 Build {}；同代不同小版本的布局二进制文件可能不完全兼容，请留意恢复结果。",
                        b, cur
                    ));
                }
            }
            refresh_start_host(log);
            // 先写回备份记录，写回成功后再清理目标机旧键：
            // 避免“旧键已删而备份写不回”导致布局信息丢失
            let (ok, fail) = restore_records(&recs, log);
            restore_fail += fail;
            log(&format!("恢复开始菜单布局: 成功 {}，失败 {}", ok, fail));
            if snap_ok {
                if fail == 0 {
                    // 差集清理：仅删除备份中不存在的顶层 start 键（已写回的键保留），
                    // 避免“写回后按同集合删除”把刚恢复的布局键又删掉
                    let keep = cloudstore_top_keys(&recs);
                    let n = delete_start_layout_keys(&keep, log);
                    log(&format!("已清理目标机旧 CloudStore 布局键 {} 个", n));
                } else {
                    log("布局记录写回存在失败，跳过清理旧布局键，避免布局信息丢失。");
                }
            } else {
                log("安全快照不可用，为保守起见跳过清理旧布局键，直接覆盖。");
            }
            let files = restore_layout_files(dir, log);
            log(&format!("恢复开始菜单布局文件: {} 个", files));
            refresh_start_host(log);
        } else {
            log("备份中未找到 start_menu_layout.txt，跳过。");
        }
    }
    if sel.environment {
        if is_cross_version(dir) {
            log("提示：跨版本恢复环境变量会按备份原样覆盖同名变量（含 PATH），目标机新增的同名变量值将被替换，请核对 environment.txt。");
        }
        let f = dir.join("environment.txt");
        if f.exists() {
            match load_records(&f) {
                Ok(recs) => {
                    warn_path_overwrite(&recs, log);
                    let (ok, fail) = restore_records(&recs, log);
                    restore_fail += fail;
                    log(&format!("恢复环境变量: 成功 {}，失败 {}", ok, fail));
                    broadcast_environment_change();
                }
                Err(e) => log(&format!(
                    "警告：解析 {} 失败（{}），跳过环境变量恢复。",
                    f.display(),
                    e
                )),
            }
        } else {
            log("备份中未找到 environment.txt，跳过。");
        }
    }
    if sel.current_user {
        let src = dir.join("programs_current_user");
        let dst = programs_dir(true)?;
        let (f, e) = copy_tree(&src, &dst, log)?;
        restore_fail += e;
        log(&format!(
            "恢复程序菜单(当前用户): {} 个文件，{} 个失败",
            f, e
        ));
    }
    if sel.all_users {
        let src = dir.join("programs_all_users");
        let dst = programs_dir(false)?;
        let (f, e) = copy_tree(&src, &dst, log)?;
        restore_fail += e;
        log(&format!(
            "恢复程序菜单(所有用户): {} 个文件，{} 个失败",
            f, e
        ));
    }
    if restore_fail > 0 {
        log(&format!(
            "警告：本次恢复共有 {} 个项目失败，请检查上方日志核对结果；必要时先恢复安全快照再重试！",
            restore_fail
        ));
    }
    log("恢复完成。开始菜单布局变更可能需要注销或重启资源管理器后生效。");
    Ok(())
}
