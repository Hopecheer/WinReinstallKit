//! 通用工具：编码、系统信息、原子写盘与管理员权限

use crate::ffi::{
    from_wide, wide, wide_path_long, CloseHandle, ExpandEnvironmentStringsW, GetComputerNameW,
    GetCurrentProcess, GetTokenInformation, MoveFileExW, OpenProcessToken, RegOpenKeyExW,
    SendMessageTimeoutW, ShellExecuteW, ERROR_SUCCESS, HKEY_LOCAL_MACHINE, HWND_BROADCAST,
    KEY_READ, LPARAM, MOVEFILE_COPY_ALLOWED, MOVEFILE_REPLACE_EXISTING, REG_BINARY,
    SMTO_ABORTIFHUNG, SW_SHOW, WM_SETTINGCHANGE,
};
use crate::registry::{RegKey, RegRecord};
use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::OnceLock;

/// os_build 成功值的进程内缓存（构建号运行期不变，避免重复打开注册表）
static OS_BUILD_CACHE: OnceLock<u32> = OnceLock::new();

pub(crate) fn utf16_bytes_to_string(data: &[u8]) -> String {
    let mut units = Vec::with_capacity(data.len() / 2);
    for pair in data.chunks_exact(2) {
        units.push(u16::from_le_bytes([pair[0], pair[1]]));
    }
    while units.last() == Some(&0) {
        units.pop();
    }
    String::from_utf16_lossy(&units)
}

pub(crate) fn string_to_utf16_bytes(s: &str, nul: bool) -> Vec<u8> {
    let mut units: Vec<u16> = s.encode_utf16().collect();
    if nul {
        units.push(0);
    }
    let mut bytes = Vec::with_capacity(units.len() * 2);
    for u in units {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    bytes
}

pub(crate) fn hex_encode(data: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(data.len() * 2);
    for &b in data {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

pub(crate) fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    if s.len() % 2 != 0 {
        return Err(format!("十六进制数据长度非法: {}", s.len()));
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16).ok_or("非法十六进制字符")?;
        let lo = (pair[1] as char).to_digit(16).ok_or("非法十六进制字符")?;
        out.push(((hi << 4) | lo) as u8);
    }
    Ok(out)
}

pub(crate) fn now_stamp() -> String {
    let local = local_time_parts();
    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        local.0, local.1, local.2, local.3, local.4, local.5
    )
}

pub(crate) fn local_time_parts() -> (i64, u32, u32, u32, u32, u32) {
    // 使用 Win32 GetLocalTime 以避免手写时区换算
    #[repr(C)]
    struct SYSTEMTIME {
        wYear: u16,
        wMonth: u16,
        wDayOfWeek: u16,
        wDay: u16,
        wHour: u16,
        wMinute: u16,
        wSecond: u16,
        wMilliseconds: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(lpSystemTime: *mut SYSTEMTIME);
    }
    let mut st = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    unsafe { GetLocalTime(&mut st) };
    (
        st.wYear as i64,
        st.wMonth as u32,
        st.wDay as u32,
        st.wHour as u32,
        st.wMinute as u32,
        st.wSecond as u32,
    )
}

pub(crate) fn computer_name() -> String {
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    let ok = unsafe { GetComputerNameW(buf.as_mut_ptr(), &mut len) };
    if ok != 0 {
        from_wide(buf.as_ptr(), len as usize)
    } else {
        String::from("未知")
    }
}

pub(crate) fn os_version() -> String {
    let root = wide("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let mut key = std::ptr::null_mut();
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, root.as_ptr(), 0, KEY_READ, &mut key) }
        != ERROR_SUCCESS
    {
        return String::from("Windows");
    }
    let rk = RegKey(key);
    let name = rk
        .value("ProductName")
        .ok()
        .map(|v| utf16_bytes_to_string(&v.data))
        .unwrap_or_else(|| "Windows".into());
    let ver = rk
        .value("DisplayVersion")
        .ok()
        .map(|v| utf16_bytes_to_string(&v.data))
        .unwrap_or_default();
    let build = rk
        .value("CurrentBuild")
        .ok()
        .map(|v| utf16_bytes_to_string(&v.data))
        .unwrap_or_default();
    // 版本号为空时不拼接，避免出现连续空格
    let base = if ver.is_empty() {
        name
    } else {
        format!("{} {}", name, ver)
    };
    if build.is_empty() {
        base
    } else {
        format!("{} (Build {})", base, build)
    }
}

pub(crate) fn os_build() -> u32 {
    // 同进程内系统构建号不变：成功值缓存，避免一次恢复/备份流程中重复打开
    // 注册表多次；失败时不缓存，下次调用会重试
    if let Some(cached) = OS_BUILD_CACHE.get() {
        return *cached;
    }
    let root = wide("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let mut key = std::ptr::null_mut();
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, root.as_ptr(), 0, KEY_READ, &mut key) }
        != ERROR_SUCCESS
    {
        return 0;
    }
    let rk = RegKey(key);
    let build = rk
        .value("CurrentBuild")
        .ok()
        .map(|v| utf16_bytes_to_string(&v.data).parse().unwrap_or(0))
        .unwrap_or(0);
    if build != 0 {
        let _ = OS_BUILD_CACHE.set(build);
    }
    build
}

/// Windows 11（含 IoT Enterprise LTSC）构建号 >= 22000；其余为 Windows 10 代际。
/// 构建号不可读时先用 ProductName 回退判定，仍无法确认则返回 "Unknown"，
/// 使调用方按跨代保守处理（不直接覆盖布局二进制、不自动应用 Win11 固定项），
/// 避免把 Win11 目标机误判为 Win10 而跳过自动应用。
pub(crate) fn os_family() -> &'static str {
    let build = os_build();
    if build >= 22000 {
        return "Win11";
    }
    let product = os_product();
    if product.contains("Windows 11") {
        "Win11"
    } else if product.contains("Windows 10") {
        "Win10"
    } else if build > 0 {
        "Win10"
    } else {
        "Unknown"
    }
}

pub(crate) fn os_product() -> String {
    let root = wide("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let mut key = std::ptr::null_mut();
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, root.as_ptr(), 0, KEY_READ, &mut key) }
        != ERROR_SUCCESS
    {
        return String::new();
    }
    let rk = RegKey(key);
    rk.value("ProductName")
        .ok()
        .map(|v| utf16_bytes_to_string(&v.data))
        .unwrap_or_default()
}

/// 读取备份清单中的 OS_FAMILY / OS_NAME，用于跨版本兼容判定
pub(crate) fn read_manifest_info(dir: &Path) -> Option<(String, String)> {
    let text = fs::read_to_string(dir.join("manifest.txt")).ok()?;
    let mut family = None;
    let mut name = None;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("OS_FAMILY=") {
            family = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("OS_NAME=") {
            name = Some(v.trim().to_string());
        }
    }
    family.map(|f| (f, name.unwrap_or_default()))
}

/// 备份来源的 OS 代际：优先读清单，其次按备份中的布局二进制文件名推断
pub(crate) fn backup_os_family(dir: &Path) -> Option<String> {
    if let Some((family, _)) = read_manifest_info(dir) {
        let f = family.trim();
        if !f.is_empty() {
            return Some(f.to_string());
        }
    }
    let shell = dir.join("shell_layout");
    // start2.bin 从 Win10 1703 起就存在，单独出现不能证明来源是 Win11；
    // 只有 start.bin（仅 Win10 早期版本）可作强信号。无法判定时返回 None，
    // 由 is_cross_version 保守按跨代处理，避免误判后直接覆盖布局二进制
    if shell.join("start2.bin").is_file() {
        return None;
    }
    if shell.join("start.bin").is_file() {
        return Some("Win10".to_string());
    }
    None
}

/// 是否按跨代兼容模式恢复；无法判定来源代际时保守按跨代处理
pub(crate) fn is_cross_version(dir: &Path) -> bool {
    match backup_os_family(dir) {
        Some(f) => f != os_family(),
        None => true,
    }
}

pub(crate) fn read_manifest_build(dir: &Path) -> Option<String> {
    let text = fs::read_to_string(dir.join("manifest.txt")).ok()?;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("OS_BUILD=") {
            let v = v.trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

pub(crate) fn compatibility_note(dir: &Path) -> Option<String> {
    let dst_family = os_family();
    let src_family = match backup_os_family(dir) {
        Some(f) => f,
        None => {
            return Some(format!(
                "无法识别备份的来源系统（缺少 manifest.txt，且没有 start.bin/start2.bin）。\n\
                 为安全起见按「兼容模式」恢复：\n\
                 • 跳过 CloudStore 布局二进制覆盖；\n\
                 • 正常恢复程序菜单（当前用户 / 所有用户）与环境变量；\n\
                 • 仅恢复通用开始菜单设置，并尝试从备份中提取固定项生成 Win11 LayoutModification.json。"
            ));
        }
    };
    if src_family == dst_family {
        return None;
    }
    let src_name = read_manifest_info(dir)
        .map(|(_, n)| n)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "未知版本".to_string());
    Some(format!(
        "备份来源: {} ({})  →  当前系统: {} ({})\n\
         两代系统的开始菜单布局二进制格式不兼容。恢复时将启用「兼容模式」：\n\
         • 跳过 CloudStore 布局直接覆盖，避免 Win11 开始菜单异常；\n\
         • 正常恢复程序菜单（当前用户 / 所有用户）与环境变量；\n\
         • 仅恢复通用开始菜单设置，并从备份中提取固定项生成 Win11 LayoutModification.json（可勾选自动应用）与参考清单。",
        src_name, src_family,
        os_version(),
        dst_family
    ))
}

/// 从旧版布局 blob 中提取可读的路径 / AppID 片段，辅助跨版本手工固定
pub(crate) fn extract_layout_reference(records: &[RegRecord]) -> String {
    let mut found: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut add = |s: String| {
        let t = s.trim().to_string();
        if t.len() < 5 || t.len() > 400 || !seen.insert(t.clone()) {
            return;
        }
        // 过滤纯十六进制噪声
        if t.chars().all(|c| c.is_ascii_hexdigit()) {
            return;
        }
        found.push(t);
    };

    for r in records {
        if r.ty != REG_BINARY {
            continue;
        }
        // UTF-16LE 可打印片段
        let mut cur = String::new();
        for pair in r.data.chunks_exact(2) {
            let u = u16::from_le_bytes([pair[0], pair[1]]);
            // UTF-16LE 可打印片段:C1 控制字符(0x80-0x9F)一并过滤
            let ok = (u >= 0x20 && u < 0x7F)
                || (u >= 0xA0 && u <= 0xFF)
                || (u >= 0x2E80 && u <= 0x9FFF)
                || (u >= 0xFF00);
            if ok {
                cur.push(char::from_u32(u as u32).unwrap_or('?'));
            } else {
                if cur.len() >= 5 {
                    add(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
            }
        }
        if cur.len() >= 5 {
            add(cur);
        }
        // ASCII 可打印片段
        let mut cur = String::new();
        for &b in &r.data {
            if (0x20..0x7F).contains(&b) {
                cur.push(b as char);
            } else {
                if cur.len() >= 6 {
                    add(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
            }
        }
        if cur.len() >= 6 {
            add(cur);
        }
    }
    // 优先展示包含路径或包名的条目
    found.sort_by(|a, b| {
        let score = |s: &str| -> u8 {
            let mut v = 0;
            if s.contains('\\') || s.contains('/') {
                v += 3;
            }
            if s.contains('!') || s.contains('_') {
                v += 2;
            }
            if s.to_ascii_lowercase().contains("start") {
                v += 1;
            }
            v
        };
        score(b).cmp(&score(a)).then_with(|| a.len().cmp(&b.len()))
    });
    let mut out = String::from(
        "跨版本开始菜单布局参考清单\n\
         说明：以下字符串从原系统的开始菜单布局数据中提取，包含原固定项的快捷方式路径或应用标识。\n\
         可在目标系统「开始菜单 → 所有应用」中右键对应程序选择「固定到开始屏幕」。\n\n",
    );
    for (i, s) in found.iter().take(200).enumerate() {
        out.push_str(&format!("{}. {}\n", i + 1, s));
    }
    out
}

pub(crate) fn is_admin() -> bool {
    let mut token = std::ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), 0x0008, &mut token) } == 0 {
        return false;
    }
    let mut elevation: i32 = 0;
    let mut len: u32 = 0;
    let ok = unsafe {
        GetTokenInformation(
            token,
            20, // TokenElevation
            &mut elevation as *mut i32 as *mut c_void,
            std::mem::size_of::<i32>() as u32,
            &mut len,
        )
    };
    unsafe { CloseHandle(token) };
    ok != 0 && elevation != 0
}

pub(crate) fn run_as_admin() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = wide(exe.to_string_lossy().as_ref());
    let verb = wide("runas");
    let rc = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            SW_SHOW,
        )
    };
    if rc as isize > 32 {
        Ok(())
    } else {
        Err(format!("请求管理员权限失败（代码 {}）", rc as isize))
    }
}

pub(crate) fn broadcast_environment_change() {
    let env = wide("Environment");
    let mut result: usize = 0;
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            env.as_ptr() as LPARAM,
            SMTO_ABORTIFHUNG,
            5000,
            &mut result,
        );
    }
}

pub(crate) fn expand_env(s: &str) -> String {
    let src = wide(s);
    // 两次调用之间环境变量可能被其他进程修改，按返回长度有界重试
    for _ in 0..3 {
        let needed = unsafe { ExpandEnvironmentStringsW(src.as_ptr(), null_mut(), 0) };
        if needed == 0 {
            return s.to_string();
        }
        let mut buf = vec![0u16; needed as usize];
        let written = unsafe { ExpandEnvironmentStringsW(src.as_ptr(), buf.as_mut_ptr(), needed) };
        if written == 0 {
            return s.to_string();
        }
        if written > needed {
            continue;
        }
        while buf.last() == Some(&0) {
            buf.pop();
        }
        return String::from_utf16_lossy(&buf);
    }
    s.to_string()
}

pub(crate) const SEP: char = '\u{001F}';
pub(crate) const RECORDS_HEADER: &str = "#WRK-RECORDS-V1";

/// 同目录临时文件 + MoveFileExW 原子替换，避免崩溃或断电留下半截清单/配置
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "tmp".to_string());
    let mut attempt = 0u32;
    loop {
        let tmp = parent.join(format!("{}.tmp{}", name, attempt));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(mut f) => {
                let res = (|| -> Result<(), String> {
                    f.write_all(bytes)
                        .map_err(|e| format!("写入 {} 失败: {}", tmp.display(), e))?;
                    f.sync_all()
                        .map_err(|e| format!("刷新 {} 失败: {}", tmp.display(), e))?;
                    drop(f);
                    let s = wide_path_long(&tmp);
                    let d = wide_path_long(&path);
                    let ok = unsafe {
                        MoveFileExW(
                            s.as_ptr(),
                            d.as_ptr(),
                            MOVEFILE_REPLACE_EXISTING | MOVEFILE_COPY_ALLOWED,
                        )
                    };
                    if ok == 0 {
                        return Err(format!(
                            "替换 {} 失败: {}",
                            path.display(),
                            std::io::Error::last_os_error()
                        ));
                    }
                    Ok(())
                })();
                if res.is_err() {
                    let _ = fs::remove_file(&tmp);
                }
                return res;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && attempt < 100 => {
                attempt += 1;
            }
            Err(e) => {
                return Err(format!("创建临时文件 {} 失败: {}", tmp.display(), e));
            }
        }
    }
}
