//! 系统盘安全瘦身：规则、扫描与清理

use crate::backup::local_app_data;
use crate::ffi::{
    from_wide, wide, GetWindowsDirectoryW, SHEmptyRecycleBinW, SHQueryRecycleBinW,
    SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHQUERYRBINFO,
};
use crate::migrate::{
    is_reparse_point, known_folder_path, path_is_same_or_inside, path_key, paths_equal,
    KNOWN_FOLDERS,
};
use crate::util::is_admin;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::ptr::null_mut;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SlimRuleId {
    UserTemp,
    WindowsTemp,
    UpdateCache,
    CrashDumps,
    WerReports,
    InetCache,
    D3dCache,
    BrowserCache,
    ExplorerCache,
    Prefetch,
    RecycleBin,
    Downloads,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SlimRule {
    pub(crate) id: SlimRuleId,
    pub(crate) label: &'static str,
    pub(crate) default_on: bool,
    pub(crate) needs_admin: bool,
    pub(crate) min_age_secs: u64,
}

pub(crate) const SLIM_DAY_SECS: u64 = 24 * 60 * 60;

pub(crate) const SLIM_RULES: [SlimRule; 12] = [
    SlimRule {
        id: SlimRuleId::UserTemp,
        label: "用户临时文件（%TEMP%，仅 24 小时前）",
        default_on: true,
        needs_admin: false,
        min_age_secs: SLIM_DAY_SECS,
    },
    SlimRule {
        id: SlimRuleId::WindowsTemp,
        label: "Windows 临时文件（仅 24 小时前）[管理员]",
        default_on: true,
        needs_admin: true,
        min_age_secs: SLIM_DAY_SECS,
    },
    SlimRule {
        id: SlimRuleId::UpdateCache,
        label: "Windows 更新下载缓存（非官方流程，请先用磁盘清理/DISM）[管理员]",
        default_on: false,
        needs_admin: true,
        min_age_secs: 0,
    },
    SlimRule {
        id: SlimRuleId::CrashDumps,
        label: "崩溃转储（CrashDumps）",
        default_on: true,
        needs_admin: false,
        min_age_secs: 0,
    },
    SlimRule {
        id: SlimRuleId::WerReports,
        label: "Windows 错误报告（WER）[管理员]",
        default_on: true,
        needs_admin: true,
        min_age_secs: 0,
    },
    SlimRule {
        id: SlimRuleId::InetCache,
        label: "系统网络缓存（INetCache）",
        default_on: true,
        needs_admin: false,
        min_age_secs: 0,
    },
    SlimRule {
        id: SlimRuleId::D3dCache,
        label: "DirectX 着色器缓存（D3DSCache）",
        default_on: true,
        needs_admin: false,
        min_age_secs: 0,
    },
    SlimRule {
        id: SlimRuleId::BrowserCache,
        label: "Edge / Chrome 浏览器缓存",
        default_on: true,
        needs_admin: false,
        min_age_secs: 0,
    },
    SlimRule {
        id: SlimRuleId::ExplorerCache,
        label: "资源管理器缩略图/图标缓存",
        default_on: false,
        needs_admin: false,
        min_age_secs: 0,
    },
    SlimRule {
        id: SlimRuleId::Prefetch,
        label: "系统预取文件（Prefetch）[管理员]",
        default_on: false,
        needs_admin: true,
        min_age_secs: 0,
    },
    SlimRule {
        id: SlimRuleId::RecycleBin,
        label: "清空回收站（不可恢复）",
        default_on: false,
        needs_admin: false,
        min_age_secs: 0,
    },
    SlimRule {
        id: SlimRuleId::Downloads,
        label: "下载文件夹内容（不可恢复）",
        default_on: false,
        needs_admin: false,
        min_age_secs: 0,
    },
];

/// 复选框显示用短标签（与 SLIM_RULES 一一对应），避免长文案在同一行内溢出遮挡邻列；
/// 日志与扫描摘要仍使用 SLIM_RULES 中的完整描述。
pub(crate) const SLIM_CHECK_LABELS: [&str; 12] = [
    "临时文件 (%TEMP%)",
    "系统临时文件 [管理员]",
    "更新缓存(非官方)",
    "崩溃转储",
    "错误报告 [管理员]",
    "系统网络缓存",
    "着色器缓存",
    "浏览器缓存",
    "缩略图/图标缓存",
    "预取文件 [管理员]",
    "清空回收站",
    "下载文件夹",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlimFilter {
    All,
    NamePrefix(&'static [&'static str]),
}

impl SlimFilter {
    pub(crate) fn matches(self, name: &str) -> bool {
        match self {
            SlimFilter::All => true,
            SlimFilter::NamePrefix(prefixes) => {
                let lower = name.to_ascii_lowercase();
                prefixes.iter().any(|p| lower.starts_with(p))
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SlimTarget {
    pub(crate) path: PathBuf,
    pub(crate) filter: SlimFilter,
    /// 来源规则：入口白名单校验据此区分系统受保护子树内的明确授权路径
    pub(crate) rule: SlimRuleId,
}

#[derive(Clone, Debug)]
pub(crate) struct SlimItemStat {
    pub(crate) label: &'static str,
    pub(crate) files: u64,
    pub(crate) bytes: u64,
    pub(crate) note: String,
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct SlimResult {
    pub(crate) files: u64,
    pub(crate) dirs: u64,
    pub(crate) bytes: u64,
    pub(crate) errors: u64,
}

impl SlimResult {
    pub(crate) fn merge(&mut self, other: &SlimResult) {
        self.files = self.files.saturating_add(other.files);
        self.dirs = self.dirs.saturating_add(other.dirs);
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.errors = self.errors.saturating_add(other.errors);
    }
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

pub(crate) fn windows_dir() -> PathBuf {
    let mut buf = vec![0u16; 520];
    let n = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n > 0 && n < buf.len() {
        PathBuf::from(from_wide(buf.as_ptr(), n))
    } else if let Ok(s) = std::env::var("SystemRoot") {
        PathBuf::from(s)
    } else {
        PathBuf::from(r"C:\Windows")
    }
}

/// 系统盘根路径（如 `C:\`），从 Windows 目录推导，避免依赖可被改写的环境变量
pub(crate) fn system_drive_root() -> String {
    let wd = windows_dir().to_string_lossy().into_owned();
    let b = wd.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        format!("{}\\", &wd[..2])
    } else if let Ok(sd) = std::env::var("SystemDrive") {
        let s = sd.trim_end_matches('\\');
        if !s.is_empty() {
            format!("{}\\", s)
        } else {
            "C:\\".to_string()
        }
    } else {
        "C:\\".to_string()
    }
}

pub(crate) fn program_data_dir() -> PathBuf {
    match std::env::var_os("ProgramData") {
        Some(v) if Path::new(&v).is_absolute() => PathBuf::from(v),
        _ => PathBuf::from(format!("{}ProgramData", system_drive_root())),
    }
}

pub(crate) fn user_temp_dir() -> Option<PathBuf> {
    std::env::var_os("TEMP")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            local_app_data()
                .ok()
                .filter(|p| p.is_absolute())
                .map(|p| p.join("Temp"))
        })
}

pub(crate) fn downloads_dir() -> Option<PathBuf> {
    let def = KNOWN_FOLDERS
        .iter()
        .find(|d| d.dir_name.eq_ignore_ascii_case("Downloads"))?;
    known_folder_path(def)
}

pub(crate) fn browser_cache_targets(local: &Path, rule: SlimRuleId) -> Vec<SlimTarget> {
    const CACHE_DIRS: [&str; 5] = [
        "Cache",
        "Code Cache",
        "GPUCache",
        "GrShaderCache",
        "ShaderCache",
    ];
    let mut out = Vec::new();
    let bases = [
        local.join("Microsoft").join("Edge").join("User Data"),
        local.join("Google").join("Chrome").join("User Data"),
    ];
    for base in bases {
        let Ok(entries) = fs::read_dir(&base) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if !meta.is_dir() || is_reparse_point(&p) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if CACHE_DIRS.iter().any(|n| name.eq_ignore_ascii_case(n)) {
                out.push(SlimTarget {
                    path: p,
                    filter: SlimFilter::All,
                    rule,
                });
                continue;
            }
            let Ok(subs) = fs::read_dir(&p) else {
                continue;
            };
            for sub in subs.flatten() {
                let sn = sub.file_name().to_string_lossy().into_owned();
                if !CACHE_DIRS.iter().any(|n| sn.eq_ignore_ascii_case(n)) {
                    continue;
                }
                let sp = sub.path();
                if fs::symlink_metadata(&sp)
                    .map(|m| m.is_dir())
                    .unwrap_or(false)
                    && !is_reparse_point(&sp)
                {
                    out.push(SlimTarget {
                        path: sp,
                        filter: SlimFilter::All,
                        rule,
                    });
                }
            }
        }
    }
    out
}

pub(crate) fn slim_rule_targets(id: SlimRuleId) -> Vec<SlimTarget> {
    let local = local_app_data().ok().filter(|p| p.is_absolute());
    let mut out = Vec::new();
    let push = |out: &mut Vec<SlimTarget>, path: PathBuf, filter: SlimFilter| {
        out.push(SlimTarget {
            path,
            filter,
            rule: id,
        });
    };
    match id {
        SlimRuleId::UserTemp => {
            if let Some(p) = user_temp_dir() {
                push(&mut out, p, SlimFilter::All);
            }
        }
        SlimRuleId::WindowsTemp => push(&mut out, windows_dir().join("Temp"), SlimFilter::All),
        SlimRuleId::UpdateCache => push(
            &mut out,
            windows_dir().join("SoftwareDistribution").join("Download"),
            SlimFilter::All,
        ),
        SlimRuleId::CrashDumps => {
            if let Some(l) = &local {
                push(&mut out, l.join("CrashDumps"), SlimFilter::All);
            }
        }
        SlimRuleId::WerReports => {
            let wer = program_data_dir()
                .join("Microsoft")
                .join("Windows")
                .join("WER");
            push(&mut out, wer.join("ReportQueue"), SlimFilter::All);
            push(&mut out, wer.join("ReportArchive"), SlimFilter::All);
        }
        SlimRuleId::InetCache => {
            if let Some(l) = &local {
                push(
                    &mut out,
                    l.join("Microsoft").join("Windows").join("INetCache"),
                    SlimFilter::All,
                );
            }
        }
        SlimRuleId::D3dCache => {
            if let Some(l) = &local {
                push(&mut out, l.join("D3DSCache"), SlimFilter::All);
            }
        }
        SlimRuleId::BrowserCache => {
            if let Some(l) = &local {
                out.extend(browser_cache_targets(l, id));
            }
        }
        SlimRuleId::ExplorerCache => {
            if let Some(l) = &local {
                push(
                    &mut out,
                    l.join("Microsoft").join("Windows").join("Explorer"),
                    SlimFilter::NamePrefix(&["thumbcache_", "iconcache_"]),
                );
            }
        }
        SlimRuleId::Prefetch => push(&mut out, windows_dir().join("Prefetch"), SlimFilter::All),
        SlimRuleId::RecycleBin | SlimRuleId::Downloads => {}
    }
    out
}

/// 拒绝把盘符根、系统目录、Program Files、ProgramData、用户配置根目录本身作为清理目标
pub(crate) fn slim_path_is_protected(path: &Path) -> bool {
    let key = path_key(path);
    if key.len() <= 3 && key.as_bytes().get(1) == Some(&b':') {
        return true;
    }
    if path_is_same_or_inside(path, &windows_dir()) {
        return true;
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramData"] {
        if let Some(v) = std::env::var_os(var) {
            let p = PathBuf::from(v);
            if p.is_absolute() && path_is_same_or_inside(path, &p) {
                return true;
            }
        }
    }
    if let Some(v) = std::env::var_os("USERPROFILE") {
        let p = PathBuf::from(v);
        if p.is_absolute() && paths_equal(path, &p) {
            return true;
        }
    }
    false
}

/// 下载文件夹内容为用户数据，删除前额外确认其不会与其它已知文件夹重叠
pub(crate) fn slim_downloads_target_is_safe(path: &Path) -> bool {
    if slim_path_is_protected(path) {
        return false;
    }
    for def in KNOWN_FOLDERS.iter() {
        if def.dir_name.eq_ignore_ascii_case("Downloads") {
            continue;
        }
        if let Some(other) = known_folder_path(def) {
            if path_is_same_or_inside(path, &other) || path_is_same_or_inside(&other, path) {
                return false;
            }
        }
    }
    true
}

/// 通用入口校验：联合保护路径判定，封堵环境变量劫持导致的误删
pub(crate) fn slim_root_is_allowed(root: &Path) -> bool {
    let key = path_key(root);
    if key.is_empty() || key == "\\" {
        return false;
    }
    if key.len() <= 3 && key.as_bytes().get(1) == Some(&b':') {
        return false; // 盘符根
    }
    if let Some(v) = std::env::var_os("USERPROFILE") {
        let p = PathBuf::from(v);
        if p.is_absolute() && paths_equal(root, &p) {
            return false;
        }
    }
    !slim_path_is_protected(root)
}

/// 系统受保护子树内仅精确放行这些官方缓存/临时目录，防止规则被环境变量或注册表改写后误伤系统目录
pub(crate) fn slim_system_whitelist(target: &SlimTarget) -> bool {
    let p = &target.path;
    match target.rule {
        SlimRuleId::WindowsTemp => paths_equal(p, &windows_dir().join("Temp")),
        SlimRuleId::UpdateCache => paths_equal(
            p,
            &windows_dir().join("SoftwareDistribution").join("Download"),
        ),
        SlimRuleId::Prefetch => paths_equal(p, &windows_dir().join("Prefetch")),
        SlimRuleId::WerReports => {
            let wer = program_data_dir()
                .join("Microsoft")
                .join("Windows")
                .join("WER");
            paths_equal(p, &wer.join("ReportQueue")) || paths_equal(p, &wer.join("ReportArchive"))
        }
        _ => false,
    }
}

/// 扫描/清理统一入口校验：保护路径 + 规则白名单 + 个人数据 Known Folder 排除 + %TEMP% 白名单
pub(crate) fn slim_target_is_allowed(target: &SlimTarget) -> bool {
    let p = &target.path;
    if !slim_system_whitelist(target) && !slim_root_is_allowed(p) {
        return false;
    }
    if is_reparse_point(p) {
        return false;
    }
    if target.rule == SlimRuleId::Downloads {
        return slim_downloads_target_is_safe(p);
    }
    // 任何规则均不得覆盖桌面/文档/下载/图片等用户个人文件夹
    for def in KNOWN_FOLDERS.iter() {
        if let Some(kf) = known_folder_path(def) {
            if path_is_same_or_inside(p, &kf) || path_is_same_or_inside(&kf, p) {
                return false;
            }
        }
    }
    // %TEMP% 劫持防护：仅允许位于 %LOCALAPPDATA%\Temp 及其子目录内
    if target.rule == SlimRuleId::UserTemp {
        let Ok(local) = local_app_data() else {
            return false;
        };
        if !path_is_same_or_inside(p, &local.join("Temp")) {
            return false;
        }
    }
    true
}

pub(crate) fn slim_file_is_eligible(
    name: &str,
    filter: SlimFilter,
    min_age_secs: u64,
    now: std::time::SystemTime,
    meta: &fs::Metadata,
) -> bool {
    if !filter.matches(name) {
        return false;
    }
    if min_age_secs > 0 {
        let Ok(modified) = meta.modified() else {
            return false;
        };
        match now.duration_since(modified) {
            Ok(age) if age.as_secs() >= min_age_secs => {}
            _ => return false,
        }
    }
    true
}

pub(crate) fn scan_slim_target(
    target: &SlimTarget,
    min_age_secs: u64,
    now: std::time::SystemTime,
) -> (u64, u64, u64) {
    let mut files = 0u64;
    let mut bytes = 0u64;
    let mut errors = 0u64;
    if !slim_target_is_allowed(target) {
        return (0, 0, 0);
    }
    let Ok(root_meta) = fs::symlink_metadata(&target.path) else {
        return (0, 0, 0);
    };
    if !root_meta.is_dir() {
        return (0, 0, 0);
    }
    let recursive = target.filter == SlimFilter::All;
    let mut stack = vec![target.path.clone()];
    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => {
                errors = errors.saturating_add(1);
                continue;
            }
        };
        for entry in entries {
            let Ok(entry) = entry else {
                errors = errors.saturating_add(1);
                continue;
            };
            let p = entry.path();
            if is_reparse_point(&p) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.is_dir() {
                if recursive {
                    stack.push(p);
                }
            } else if meta.is_file() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if slim_file_is_eligible(&name, target.filter, min_age_secs, now, &meta) {
                    files = files.saturating_add(1);
                    bytes = bytes.saturating_add(meta.len());
                }
            }
        }
    }
    (files, bytes, errors)
}

pub(crate) fn remove_file_force(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            if let Ok(meta) = fs::symlink_metadata(path) {
                let mut perm = meta.permissions();
                if perm.readonly() {
                    perm.set_readonly(false);
                    let _ = fs::set_permissions(path, perm);
                }
            }
            fs::remove_file(path)
        }
        Err(e) => Err(e),
    }
}

pub(crate) fn clean_slim_target(
    target: &SlimTarget,
    min_age_secs: u64,
    now: std::time::SystemTime,
    result: &mut SlimResult,
    log: &mut dyn FnMut(&str),
) {
    if !slim_target_is_allowed(target) {
        return;
    }
    let Ok(root_meta) = fs::symlink_metadata(&target.path) else {
        return;
    };
    if !root_meta.is_dir() {
        return;
    }
    let recursive = target.filter == SlimFilter::All;
    // 后序显式栈：先入子目录、再处理本目录；边遍历边删除，避免全量路径 Vec 的堆峰值。
    // 栈在堆上分配，调用栈深度与目录层级无关。
    let mut stack = vec![(target.path.clone(), false)];
    while let Some((dir, children_done)) = stack.pop() {
        if children_done {
            if recursive && !paths_equal(&dir, &target.path) && !is_reparse_point(&dir) {
                if fs::remove_dir(&dir).is_ok() {
                    result.dirs = result.dirs.saturating_add(1);
                }
            }
            continue;
        }
        stack.push((dir.clone(), true));
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) => {
                result.errors = result.errors.saturating_add(1);
                if result.errors <= 20 {
                    log(&format!("  无法读取目录 {}: {}", dir.display(), e));
                }
                continue;
            }
        };
        for entry in entries {
            let Ok(entry) = entry else {
                result.errors = result.errors.saturating_add(1);
                continue;
            };
            let p = entry.path();
            if is_reparse_point(&p) {
                continue; // 不进入、不删除重解析点
            }
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.is_dir() {
                if recursive {
                    stack.push((p, false));
                }
            } else if meta.is_file() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !slim_file_is_eligible(&name, target.filter, min_age_secs, now, &meta) {
                    continue;
                }
                // TOCTOU 二次校验：删除前复核重解析点、类型与年龄，防止窗口期内被替换
                if is_reparse_point(&p) {
                    continue;
                }
                let Ok(fresh) = fs::symlink_metadata(&p) else {
                    continue;
                };
                if !fresh.is_file()
                    || !slim_file_is_eligible(&name, target.filter, min_age_secs, now, &fresh)
                {
                    continue;
                }
                let size = fresh.len();
                match remove_file_force(&p) {
                    Ok(()) => {
                        result.files = result.files.saturating_add(1);
                        result.bytes = result.bytes.saturating_add(size);
                    }
                    Err(e) => {
                        result.errors = result.errors.saturating_add(1);
                        if result.errors <= 20 {
                            log(&format!("  删除失败（可能被占用）{}: {}", p.display(), e));
                        }
                    }
                }
            }
        }
    }
}

pub(crate) fn recycle_bin_info(root: &str) -> Result<(u64, u64), String> {
    let w = wide(root);
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    let hr = unsafe { SHQueryRecycleBinW(w.as_ptr(), &mut info) };
    if hr < 0 {
        return Err(format!("无法读取回收站信息（HRESULT 0x{:08X}）", hr as u32));
    }
    Ok((info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64))
}

pub(crate) fn empty_recycle_bin(root: &str) -> Result<(), String> {
    let w = wide(root);
    let hr = unsafe {
        SHEmptyRecycleBinW(
            null_mut(),
            w.as_ptr(),
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        )
    };
    if hr >= 0 {
        Ok(())
    } else {
        Err(format!("清空回收站失败（HRESULT 0x{:08X}）", hr as u32))
    }
}

pub(crate) fn scan_slim(selected: &[bool]) -> Result<Vec<SlimItemStat>, String> {
    if selected.len() != SLIM_RULES.len() {
        return Err("清理项目选择数量与规则表不一致。".into());
    }
    if !selected.iter().any(|&b| b) {
        return Err("请至少勾选一个要清理的项目。".into());
    }
    let admin = is_admin();
    let now = std::time::SystemTime::now();
    let mut out = Vec::new();
    for (idx, rule) in SLIM_RULES.iter().enumerate() {
        if !selected[idx] {
            continue;
        }
        let mut stat = SlimItemStat {
            label: rule.label,
            files: 0,
            bytes: 0,
            note: String::new(),
        };
        if rule.needs_admin && !admin {
            stat.note = "需管理员权限，跳过".into();
            out.push(stat);
            continue;
        }
        match rule.id {
            SlimRuleId::RecycleBin => match recycle_bin_info(&system_drive_root()) {
                Ok((bytes, items)) => {
                    stat.bytes = bytes;
                    stat.files = items;
                    if items == 0 && bytes == 0 {
                        stat.note = "无（已为空）".into();
                    }
                }
                Err(e) => stat.note = e,
            },
            SlimRuleId::Downloads => match downloads_dir() {
                Some(p) if slim_downloads_target_is_safe(&p) => {
                    let target = SlimTarget {
                        path: p,
                        filter: SlimFilter::All,
                        rule: SlimRuleId::Downloads,
                    };
                    let (f, b, e) = scan_slim_target(&target, 0, now);
                    stat.files = f;
                    stat.bytes = b;
                    if f == 0 && b == 0 {
                        stat.note = if e > 0 {
                            "无法访问".into()
                        } else {
                            "无（已为空）".into()
                        };
                    } else if e > 0 {
                        stat.note = "部分目录无法访问".into();
                    }
                }
                Some(p) => stat.note = format!("路径位于受保护位置，已跳过: {}", p.display()),
                None => stat.note = "无法读取下载文件夹位置".into(),
            },
            _ => {
                let targets = slim_rule_targets(rule.id);
                let mut errors = 0u64;
                for t in &targets {
                    let (f, b, e) = scan_slim_target(t, rule.min_age_secs, now);
                    stat.files = stat.files.saturating_add(f);
                    stat.bytes = stat.bytes.saturating_add(b);
                    errors = errors.saturating_add(e);
                }
                if targets.is_empty() {
                    stat.note = "无法定位目录".into();
                } else if stat.files == 0 && stat.bytes == 0 {
                    stat.note = if errors > 0 {
                        "无法访问或无匹配文件".into()
                    } else {
                        "无（不存在或已为空）".into()
                    };
                } else if errors > 0 {
                    stat.note = format!("部分目录无法访问（{} 处）", errors);
                }
            }
        }
        if rule.id == SlimRuleId::UpdateCache {
            if !stat.note.is_empty() {
                stat.note.push_str("；");
            }
            stat.note
                .push_str("非官方流程，建议先用磁盘清理/DISM /StartComponentCleanup");
        }
        out.push(stat);
    }
    Ok(out)
}

pub(crate) fn scan_slim_summary(stats: &[SlimItemStat]) -> String {
    let total_bytes = stats
        .iter()
        .fold(0u64, |acc, s| acc.saturating_add(s.bytes));
    let total_files = stats
        .iter()
        .fold(0u64, |acc, s| acc.saturating_add(s.files));
    let detail: Vec<String> = stats
        .iter()
        .filter(|s| s.bytes > 0 || s.files > 0)
        .map(|s| format!("{} {}", s.label, format_bytes(s.bytes)))
        .collect();
    // 控件高度有限：摘要最多列 3 项，其余引导至操作日志，避免长文本溢出遮挡下方按钮
    let detail_text = if detail.is_empty() {
        "所选项目没有可清理内容。".to_string()
    } else {
        let shown = detail.len().min(3);
        let rest = detail.len() - shown;
        let joined = detail[..shown].join("；");
        if rest > 0 {
            format!("分布：{}；等 {} 项，详见日志。", joined, rest)
        } else {
            format!("分布：{}", joined)
        }
    };
    format!(
        "扫描结果：预计可释放 {}（{} 个文件）。\r\n{}",
        format_bytes(total_bytes),
        total_files,
        detail_text
    )
}

pub(crate) fn clean_slim(
    selected: &[bool],
    log: &mut dyn FnMut(&str),
) -> Result<SlimResult, String> {
    if selected.len() != SLIM_RULES.len() {
        return Err("清理项目选择数量与规则表不一致。".into());
    }
    if !selected.iter().any(|&b| b) {
        return Err("请至少勾选一个要清理的项目。".into());
    }
    let admin = is_admin();
    let now = std::time::SystemTime::now();
    let mut total = SlimResult::default();
    for (idx, rule) in SLIM_RULES.iter().enumerate() {
        if !selected[idx] {
            continue;
        }
        log(&format!("[{}] 开始清理...", rule.label));
        if rule.id == SlimRuleId::UpdateCache {
            log("  警告：直接删除 SoftwareDistribution\\Download 属非官方流程，可能中断正在进行的 Windows 更新；建议改用「设置→系统→存储→清理建议」或 DISM /StartComponentCleanup。");
        }
        if rule.needs_admin && !admin {
            log("  需管理员权限，已跳过（可使用顶部“以管理员身份重启”）。");
            continue;
        }
        match rule.id {
            SlimRuleId::RecycleBin => {
                let root = system_drive_root();
                // 统计失败时不谎报“释放 0 B”，而是明确注明
                let (before, stat_ok) = match recycle_bin_info(&root) {
                    Ok(v) => (v, true),
                    Err(_) => ((0, 0), false),
                };
                match empty_recycle_bin(&root) {
                    Ok(()) => {
                        if stat_ok {
                            total.files = total.files.saturating_add(before.1);
                            total.bytes = total.bytes.saturating_add(before.0);
                            log(&format!(
                                "  已清空回收站（{}）：释放 {}（{} 项）。",
                                root,
                                format_bytes(before.0),
                                before.1
                            ));
                        } else {
                            log(&format!(
                                "  已清空回收站（{}）；用量统计失败，无法计入释放量。",
                                root
                            ));
                        }
                    }
                    Err(e) => {
                        total.errors = total.errors.saturating_add(1);
                        log(&format!("  清空回收站失败: {}", e));
                    }
                }
            }
            SlimRuleId::Downloads => match downloads_dir() {
                Some(p) if slim_downloads_target_is_safe(&p) => {
                    let mut sub = SlimResult::default();
                    let target = SlimTarget {
                        path: p.clone(),
                        filter: SlimFilter::All,
                        rule: SlimRuleId::Downloads,
                    };
                    clean_slim_target(&target, 0, now, &mut sub, log);
                    log(&format!(
                        "  下载文件夹（{}）：删除 {} 个文件，释放 {}，失败 {} 项。",
                        p.display(),
                        sub.files,
                        format_bytes(sub.bytes),
                        sub.errors
                    ));
                    total.merge(&sub);
                }
                Some(p) => log(&format!(
                    "  下载文件夹路径位于受保护位置或与其它已知文件夹重叠，跳过: {}",
                    p.display()
                )),
                None => log("  无法读取下载文件夹位置，跳过。"),
            },
            _ => {
                let targets = slim_rule_targets(rule.id);
                if targets.is_empty() {
                    log("  无法定位目录，跳过。");
                    continue;
                }
                let mut sub = SlimResult::default();
                for t in &targets {
                    clean_slim_target(t, rule.min_age_secs, now, &mut sub, log);
                }
                log(&format!(
                    "  删除 {} 个文件、{} 个空目录，释放 {}，失败 {} 项。",
                    sub.files,
                    sub.dirs,
                    format_bytes(sub.bytes),
                    sub.errors
                ));
                total.merge(&sub);
            }
        }
    }
    log(&format!(
        "系统盘安全瘦身完成：删除 {} 个文件、{} 个空目录，释放 {}，失败/跳过 {} 项（被占用或无权限的文件已跳过）。",
        total.files,
        total.dirs,
        format_bytes(total.bytes),
        total.errors
    ));
    Ok(total)
}
