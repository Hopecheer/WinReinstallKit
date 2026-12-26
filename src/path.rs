//! PATH 与环境变量路径验证、无效项清理

use crate::backup::unique_dir;
use crate::ffi::{KEY_ALL_ACCESS, KEY_READ, REG_EXPAND_SZ, REG_SZ};
use crate::registry::{
    collect_env_records, root_hkey, save_records, RegKey, RegRecord, RegValue, ENV_MACHINE,
    ENV_USER,
};
use crate::util::{expand_env, string_to_utf16_bytes, utf16_bytes_to_string};
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Scope {
    User,
    Machine,
}

impl Scope {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Scope::User => "用户",
            Scope::Machine => "系统",
        }
    }
    pub(crate) fn pair(self) -> (&'static str, &'static str) {
        match self {
            Scope::User => ENV_USER,
            Scope::Machine => ENV_MACHINE,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PathEntryKind {
    /// PATH 中的一条路径（可勾选删除）
    PathItem,
    /// 其他环境变量中疑似路径/全路径文件名的值（仅验证，不在此处删除）
    EnvVarPath,
}

#[derive(Clone, Debug)]
pub(crate) struct PathEntry {
    pub(crate) scope: Scope,
    pub(crate) kind: PathEntryKind,
    /// PATH 条目为 "PATH"；环境变量条目的值名为变量名
    pub(crate) name: String,
    pub(crate) raw: String,
    pub(crate) expanded: String,
    pub(crate) exists: bool,
    /// 该条目的来源 PATH 是否成功读取；false 表示占位提示行，不得勾选或删除
    pub(crate) readable: bool,
}

pub(crate) fn read_path_raw(scope: Scope) -> Result<RegValue, String> {
    let (tag, path) = scope.pair();
    let k = RegKey::open(root_hkey(tag)?, path, KEY_READ)?;
    let v = k.value("Path").or_else(|_| k.value("PATH"))?;
    Ok(v)
}

pub(crate) fn clean_raw_item(item: &str) -> String {
    let mut s = item.trim().to_string();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s = s[1..s.len() - 1].trim().to_string();
    }
    s
}

/// 判断 PATH 条目对应路径是否“明确不存在”。
/// 仅当文件系统返回“未找到”时判为不存在；权限不足、网络/IO 等其它错误保守视为存在，
/// 避免把当前无法访问的 PATH 条目误判为无效而删除。
pub(crate) fn path_exists_for_cleanup(expanded: &str) -> bool {
    if expanded.is_empty() {
        return false;
    }
    match fs::metadata(expanded) {
        Ok(_) => true,
        Err(e) => !matches!(e.kind(), std::io::ErrorKind::NotFound),
    }
}

/// 展开结果是否仍含未展开的 `%VAR%` 段（说明引用了未定义的环境变量）。
/// 未定义变量经 ExpandEnvironmentStringsW 后保留原样，文件系统查询必然 NotFound，
/// 但条目在变量被定义后可能有效，不能据此判为“可删的无效项”。
pub(crate) fn contains_unexpanded_var(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'%' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'%' {
                j += 1;
            }
            if j < b.len() && j > i + 1 {
                return true;
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    false
}

/// 删除判定用的存在性检查：展开后仍含未定义变量的条目保守视为存在，不可删；
/// 相对条目（含盘符相对/根相对）的解析基准是各进程运行时的 CWD，本工具无法可靠
/// 判定其存在性，也必须保守视为存在，避免误删其他进程下有效的 PATH 条目
fn cleanup_target_exists(raw: &str, expanded: &str) -> bool {
    if is_relative_path_text(raw) {
        return true;
    }
    !contains_unexpanded_var(expanded) && path_exists_for_cleanup(expanded)
}

/// 条目是否为相对路径文本：不以 `X:\`、UNC（`\\server`）开头即视为相对。
/// `C:tools`（盘符相对）与 `\Tools`（根相对）同样依赖当前目录/当前盘，属相对
fn is_relative_path_text(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
    {
        return false;
    }
    if b.starts_with(b"\\\\") {
        return false;
    }
    true
}

pub(crate) fn scan_paths() -> Result<Vec<PathEntry>, String> {
    let mut out = Vec::new();
    for scope in [Scope::User, Scope::Machine] {
        let val = match read_path_raw(scope) {
            Ok(v) => v,
            Err(e) => {
                // 用户与系统 PATH 读取失败均生成不可删占位行，避免静默遗漏
                out.push(PathEntry {
                    scope,
                    kind: PathEntryKind::PathItem,
                    name: "PATH".to_string(),
                    raw: format!("(读取失败: {})", e),
                    expanded: String::new(),
                    exists: false,
                    readable: false,
                });
                continue;
            }
        };
        let text = utf16_bytes_to_string(&val.data);
        for piece in text.split(';') {
            let raw = clean_raw_item(piece);
            if raw.is_empty() {
                continue;
            }
            let expanded = expand_env(&raw);
            let exists = cleanup_target_exists(&raw, &expanded);
            out.push(PathEntry {
                scope,
                kind: PathEntryKind::PathItem,
                name: "PATH".to_string(),
                raw,
                expanded,
                exists,
                readable: true,
            });
        }
    }
    Ok(out)
}

/// 是否是绝对路径文本：盘符绝对路径（C:\... / C:/...）或 UNC 路径（\\server\share...）
pub(crate) fn is_absolute_path_text(s: &str) -> bool {
    let t = s.trim();
    if t.starts_with("\\\\") {
        return t.len() > 2;
    }
    let b = t.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

/// 形如 `%VAR%` / `%VAR%\sub` 的环境变量前缀路径（用于未定义变量导致未能展开的情况）
pub(crate) fn has_env_prefix_path(s: &str) -> bool {
    let t = s.trim();
    let Some(end) = t.strip_prefix('%').and_then(|rest| rest.find('%')) else {
        return false;
    };
    if end == 0 {
        return false;
    }
    let rest = &t[end + 2..];
    rest.is_empty() || rest.starts_with('\\') || rest.starts_with('/')
}

/// 从环境变量值中提取疑似路径/全路径文件名的候选项。
/// - 分号分隔的多段值（如 PSModulePath）逐段检测；
/// - 仅保留绝对路径、UNC 或 `%VAR%...` 形式，非路径字符串（如 PATHEXT、数字、普通文本）忽略；
/// - 返回 (原始片段, 展开后文本)。
pub(crate) fn detect_path_like_values(value: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for piece in value.split(';') {
        let raw = clean_raw_item(piece);
        if raw.is_empty() {
            continue;
        }
        let expanded = expand_env(&raw);
        if is_absolute_path_text(&expanded)
            || is_absolute_path_text(&raw)
            || has_env_prefix_path(&raw)
        {
            out.push((raw, expanded));
        }
    }
    out
}

/// 从环境变量记录中生成“其他环境变量路径”的验证条目（跳过 PATH 本身）
pub(crate) fn env_path_entries_from_records(records: &[RegRecord]) -> Vec<PathEntry> {
    let mut out = Vec::new();
    for r in records {
        if r.ty != REG_SZ && r.ty != REG_EXPAND_SZ {
            continue;
        }
        // PATH 已由 scan_paths 专门扫描，避免重复
        if r.name.eq_ignore_ascii_case("Path") {
            continue;
        }
        let value = utf16_bytes_to_string(&r.data);
        if value.trim().is_empty() {
            continue;
        }
        let scope = if r.root.eq_ignore_ascii_case("HKLM") {
            Scope::Machine
        } else {
            Scope::User
        };
        for (raw, expanded) in detect_path_like_values(&value) {
            let exists = cleanup_target_exists(&raw, &expanded);
            out.push(PathEntry {
                scope,
                kind: PathEntryKind::EnvVarPath,
                name: r.name.clone(),
                raw,
                expanded,
                exists,
                readable: true,
            });
        }
    }
    out
}

/// 扫描用户与系统环境变量中疑似路径/全路径文件名的值并验证存在性
pub(crate) fn scan_env_paths() -> Result<Vec<PathEntry>, String> {
    let recs = collect_env_records()?;
    Ok(env_path_entries_from_records(&recs))
}

pub(crate) fn create_path_backup_dir(log: &mut dyn FnMut(&str)) -> Result<PathBuf, String> {
    // 自动备份前确保程序当前目录下的 Backups 目录存在
    let _ = crate::gui::ensure_default_backup_dir();
    let mut bases: Vec<PathBuf> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|v| v.to_path_buf()))
    {
        bases.push(dir.join("Backups"));
    }
    match std::env::var("LOCALAPPDATA") {
        Ok(local) => bases.push(PathBuf::from(local).join("WinReinstallKit").join("Backups")),
        Err(_) => skipped.push("LOCALAPPDATA 未定义".to_string()),
    }
    bases.push(std::env::temp_dir().join("WinReinstallKitBackups"));
    let mut last_err = if skipped.is_empty() {
        String::from("无可用备份目录")
    } else {
        format!("无可用备份目录（已跳过: {}）", skipped.join("; "))
    };
    let mut primary_err = String::new();
    for (i, base) in bases.iter().enumerate() {
        match unique_dir(base, "PathCleanup_") {
            Ok(d) => {
                if i > 0 {
                    log(&format!(
                        "警告：程序所在目录不可写（{}），自动备份已回退到易失目录 {}；重装系统前请手动将其复制到程序目录或非系统盘。",
                        if primary_err.is_empty() { "创建失败" } else { primary_err.as_str() },
                        d.display()
                    ));
                }
                return Ok(d);
            }
            Err(e) => {
                if i == 0 {
                    primary_err = e.clone();
                }
                last_err = e;
            }
        }
    }
    Err(last_err)
}

pub(crate) fn remove_path_items(
    scope: Scope,
    targets: &[String],
    log: &mut dyn FnMut(&str),
) -> Result<usize, String> {
    let val = read_path_raw(scope)?;
    let text = utf16_bytes_to_string(&val.data);
    let mut kept: Vec<String> = Vec::new();
    let mut removed = 0usize;
    // 按勾选次数逐一消费目标，避免重复 PATH 条目一次全删导致实际删除数与确认数不一致
    let mut remaining: Vec<String> = targets.iter().map(|t| clean_raw_item(t)).collect();
    for piece in text.split(';') {
        let raw = clean_raw_item(piece);
        if raw.is_empty() {
            continue;
        }
        if let Some(pos) = remaining.iter().position(|t| t.eq_ignore_ascii_case(&raw)) {
            // 扫描后到确认期间路径可能已恢复可用，删除前复核，存在则保留
            let expanded = expand_env(&raw);
            if cleanup_target_exists(&raw, &expanded) {
                log(&format!(
                    "  跳过 [{}] {}（确认期间路径已可用，未删除）",
                    scope.label(),
                    raw
                ));
                kept.push(piece.trim().to_string());
            } else {
                remaining.remove(pos);
                removed += 1;
                log(&format!("  移除 [{}] {}", scope.label(), raw));
            }
        } else {
            kept.push(piece.trim().to_string());
        }
    }
    if removed == 0 {
        return Ok(0);
    }
    if kept.is_empty() {
        return Err("拒绝删除全部 PATH 条目（会导致 PATH 为空）".into());
    }
    // 写回前重读比较：操作期间其他程序对 PATH 的修改（如安装程序追加条目）
    // 若被写回覆盖会造成丢失，发现变化则中止让用户重扫后重试
    let now = read_path_raw(scope)?;
    if now.ty != val.ty || now.data != val.data {
        return Err(format!(
            "[{}] PATH 在本次操作期间被其他程序修改，为避免覆盖已中止；请重新扫描后再试。",
            scope.label()
        ));
    }
    // 写回前自动备份环境变量；优先放 exe 旁的 Backups（跨重装保留），
    // 不可写时回退到 LocalAppData / 临时目录并给出醒目警示
    let backup_dir = create_path_backup_dir(log)?;
    let recs = collect_env_records()?;
    save_records(&backup_dir.join("environment.txt"), &recs)?;
    log(&format!("已自动备份环境变量到: {}", backup_dir.display()));

    let new_value = kept.join(";");
    let ty = if val.ty == REG_SZ {
        REG_SZ
    } else {
        REG_EXPAND_SZ
    };
    let (tag, key_path) = scope.pair();
    let k = RegKey::create(root_hkey(tag)?, key_path, KEY_ALL_ACCESS)?;
    k.set_value("Path", ty, &string_to_utf16_bytes(&new_value, true))?;
    log(&format!(
        "[{}] Path 写回成功，共删除 {} 项",
        scope.label(),
        removed
    ));
    Ok(removed)
}
