//! 注册表封装、记录文件与布局/环境变量采集

use crate::ffi::{
    from_wide, wide, win_error, RegCloseKey, RegCreateKeyExW, RegEnumKeyExW, RegEnumValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS,
    ERROR_SUCCESS, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, KEY_READ,
};
use crate::util::{atomic_write, hex_decode, hex_encode, RECORDS_HEADER, SEP};
use std::fs;
use std::path::Path;
use std::ptr::null;
use std::ptr::null_mut;

// ============================================================================
// 注册表封装
// ============================================================================

pub(crate) struct RegKey(pub(crate) HKEY);

impl Drop for RegKey {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { RegCloseKey(self.0) };
        }
    }
}

#[derive(Clone)]
pub(crate) struct RegValue {
    pub(crate) name: String,
    pub(crate) ty: u32,
    pub(crate) data: Vec<u8>,
}

impl RegKey {
    pub(crate) fn open(root: HKEY, sub: &str, access: u32) -> Result<Self, String> {
        let mut h = std::ptr::null_mut();
        let path = wide(sub);
        let rc = unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, access, &mut h) };
        if rc != ERROR_SUCCESS {
            return Err(win_error(rc));
        }
        Ok(RegKey(h))
    }

    pub(crate) fn create(root: HKEY, sub: &str, access: u32) -> Result<Self, String> {
        let mut h = std::ptr::null_mut();
        let path = wide(sub);
        let rc = unsafe {
            RegCreateKeyExW(
                root,
                path.as_ptr(),
                0,
                null(),
                0,
                access,
                null(),
                &mut h,
                null_mut(),
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(win_error(rc));
        }
        Ok(RegKey(h))
    }

    pub(crate) fn sub_keys(&self) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        let mut idx = 0u32;
        loop {
            // 子键名上限 16383 字符，固定栈缓冲会在长名称处 ERROR_MORE_DATA
            let mut name = vec![0u16; 256];
            let mut got = false;
            for _ in 0..8 {
                let mut len = name.len() as u32;
                let rc = unsafe {
                    RegEnumKeyExW(
                        self.0,
                        idx,
                        name.as_mut_ptr(),
                        &mut len,
                        null_mut(),
                        null_mut(),
                        null_mut(),
                        null_mut(),
                    )
                };
                if rc == ERROR_NO_MORE_ITEMS {
                    return Ok(out);
                }
                if rc == ERROR_SUCCESS {
                    out.push(from_wide(name.as_ptr(), len as usize));
                    got = true;
                    break;
                }
                if rc != ERROR_MORE_DATA {
                    return Err(win_error(rc));
                }
                let need = (len as usize)
                    .saturating_add(1)
                    .max(name.len().saturating_mul(2))
                    .min(16384);
                if need <= name.len() {
                    return Err(win_error(rc));
                }
                name = vec![0u16; need];
            }
            // 与 values() 相同：SUCCESS 路径回到外层继续枚举下一个子键；
            // 只有 8 次扩容重试全部耗尽才报错
            if !got {
                return Err(format!("枚举注册表子键 {} 失败：缓冲扩容超限", idx));
            }
            idx += 1;
        }
    }

    pub(crate) fn values(&self) -> Result<Vec<RegValue>, String> {
        let mut out = Vec::new();
        let mut idx = 0u32;
        loop {
            let mut name = vec![0u16; 256];
            let mut data = vec![0u8; 256];
            let mut ty = 0u32;
            let mut got = false;
            for _ in 0..8 {
                let mut name_len = name.len() as u32;
                let mut cb = data.len() as u32;
                let rc = unsafe {
                    RegEnumValueW(
                        self.0,
                        idx,
                        name.as_mut_ptr(),
                        &mut name_len,
                        null_mut(),
                        &mut ty,
                        data.as_mut_ptr(),
                        &mut cb,
                    )
                };
                if rc == ERROR_NO_MORE_ITEMS {
                    return Ok(out);
                }
                if rc == ERROR_SUCCESS {
                    data.truncate((cb as usize).min(data.len()));
                    out.push(RegValue {
                        name: from_wide(name.as_ptr(), name_len as usize),
                        ty,
                        data,
                    });
                    got = true;
                    break;
                }
                if rc != ERROR_MORE_DATA {
                    return Err(win_error(rc));
                }
                // 名称与数据分别按 API 返回的需求长度或倍增策略扩容，处理后有界重试
                let need_name = (name_len as usize)
                    .saturating_add(1)
                    .max(name.len().saturating_mul(2))
                    .min(16384);
                let need_data = (cb as usize)
                    .saturating_add(16)
                    .max(data.len().saturating_mul(2))
                    .min(64 * 1024 * 1024);
                if need_name <= name.len() && need_data <= data.len() {
                    return Err(win_error(rc));
                }
                if need_name > name.len() {
                    name = vec![0u16; need_name];
                }
                if need_data > data.len() {
                    data = vec![0u8; need_data];
                }
            }
            if !got {
                return Err(format!("枚举注册表值 {} 失败：缓冲扩容超限", idx));
            }
            idx += 1;
        }
    }

    pub(crate) fn value(&self, name: &str) -> Result<RegValue, String> {
        let key = wide(name);
        let mut ty = 0u32;
        let mut len = 0u32;
        let rc = unsafe {
            RegQueryValueExW(
                self.0,
                key.as_ptr(),
                null_mut(),
                &mut ty,
                null_mut(),
                &mut len,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(win_error(rc));
        }
        let mut data = vec![0u8; (len as usize).saturating_add(16).max(16)];
        for _ in 0..8 {
            let mut cb = data.len() as u32;
            let rc = unsafe {
                RegQueryValueExW(
                    self.0,
                    key.as_ptr(),
                    null_mut(),
                    &mut ty,
                    data.as_mut_ptr(),
                    &mut cb,
                )
            };
            if rc == ERROR_SUCCESS {
                data.truncate((cb as usize).min(data.len()));
                return Ok(RegValue {
                    name: name.to_string(),
                    ty,
                    data,
                });
            }
            if rc != ERROR_MORE_DATA {
                return Err(win_error(rc));
            }
            let need = (cb as usize)
                .saturating_add(16)
                .max(data.len().saturating_mul(2))
                .min(64 * 1024 * 1024);
            if need <= data.len() {
                return Err(win_error(rc));
            }
            data = vec![0u8; need];
        }
        Err(format!("读取注册表值 {} 失败：缓冲扩容超限", name))
    }

    pub(crate) fn set_value(&self, name: &str, ty: u32, data: &[u8]) -> Result<(), String> {
        // RegSetValueExW 的 cbData 为 u32；超限时报错而非静默截断写入
        if data.len() > u32::MAX as usize {
            return Err(format!(
                "注册表值 {} 数据长度超过 4 GiB 上限，拒绝写入",
                name
            ));
        }
        let key = wide(name);
        let rc = unsafe {
            RegSetValueExW(
                self.0,
                key.as_ptr(),
                0,
                ty,
                data.as_ptr(),
                data.len() as u32,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(win_error(rc));
        }
        Ok(())
    }
}

pub(crate) fn root_hkey(tag: &str) -> Result<HKEY, String> {
    match tag {
        "HKCU" => Ok(HKEY_CURRENT_USER),
        "HKLM" => Ok(HKEY_LOCAL_MACHINE),
        other => Err(format!("未知注册表根键: {}", other)),
    }
}

/// 转义字段中的分隔符、反斜杠与换行，避免合法注册表名称破坏记录文件结构
pub(crate) fn encode_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            SEP => out.push_str("\\x1f"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            _ => out.push(c),
        }
    }
    out
}

pub(crate) fn decode_field(s: &str) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some('x') => {
                let rest: String = chars.by_ref().take(2).collect();
                if rest != "1f" {
                    return Err(format!("未知转义序列 \\x{}", rest));
                }
                out.push(SEP);
            }
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some(other) => return Err(format!("未知转义序列 \\{}", other)),
            None => return Err("字段末尾存在孤立反斜杠".to_string()),
        }
    }
    Ok(out)
}

#[derive(Clone, Debug)]
pub(crate) struct RegRecord {
    pub(crate) root: String,
    pub(crate) key_path: String,
    pub(crate) name: String,
    pub(crate) ty: u32,
    pub(crate) data: Vec<u8>,
}

pub(crate) fn save_records(path: &Path, records: &[RegRecord]) -> Result<(), String> {
    let mut text = String::from(RECORDS_HEADER);
    text.push('\n');
    for r in records {
        text.push_str(&format!(
            "{}{}{}{}{}{}{}{}{}\n",
            encode_field(&r.root),
            SEP,
            encode_field(&r.key_path),
            SEP,
            encode_field(&r.name),
            SEP,
            r.ty,
            SEP,
            hex_encode(&r.data)
        ));
    }
    atomic_write(path, text.as_bytes())
}

/// 按未转义的 SEP 分割 V1 记录字段，跳过 `\x1f`、`\\` 等转义序列
pub(crate) fn split_record_fields(line: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            continue;
        }
        if c == SEP {
            parts.push(&line[start..i]);
            start = i + c.len_utf8();
        }
    }
    parts.push(&line[start..]);
    parts
}

pub(crate) fn load_records(path: &Path) -> Result<Vec<RegRecord>, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("读取 {} 失败: {}", path.display(), e))?;
    // 按行校验头并容忍 CRLF：save 用 \n 写头，但文件被文本编辑器另存为 CRLF 后
    // 仍应可加载，不能因换行差异报“缺少 V1 记录头”而让整个备份无法恢复
    let mut lines = text.lines();
    let header = lines.next().unwrap_or("");
    if header.trim_end() != RECORDS_HEADER {
        return Err(format!(
            "{} 缺少 V1 记录头 {}",
            path.display(),
            RECORDS_HEADER
        ));
    }
    let mut out = Vec::new();
    for (i, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        // 头占第 1 行，body 第 i 个非空段对应文件第 i + 2 行
        let line_no = i + 2;
        let parts = split_record_fields(line);
        if parts.len() != 5 {
            return Err(format!("{} 第 {} 行格式错误", path.display(), line_no));
        }
        let root = decode_field(parts[0])
            .map_err(|e| format!("{} 第 {} 行根键字段错误: {}", path.display(), line_no, e))?;
        let key_path = decode_field(parts[1])
            .map_err(|e| format!("{} 第 {} 行键路径字段错误: {}", path.display(), line_no, e))?;
        let name = decode_field(parts[2])
            .map_err(|e| format!("{} 第 {} 行值名字段错误: {}", path.display(), line_no, e))?;
        let ty: u32 = parts[3]
            .parse()
            .map_err(|_| format!("{} 第 {} 行类型字段错误", path.display(), line_no))?;
        let data = hex_decode(parts[4])
            .map_err(|e| format!("{} 第 {} 行数据错误: {}", path.display(), line_no, e))?;
        out.push(RegRecord {
            root,
            key_path,
            name,
            ty,
            data,
        });
    }
    Ok(out)
}

pub(crate) fn restore_records(records: &[RegRecord], log: &mut dyn FnMut(&str)) -> (usize, usize) {
    let mut ok = 0;
    let mut fail = 0;
    for r in records {
        let root = match root_hkey(&r.root) {
            Ok(v) => v,
            Err(e) => {
                fail += 1;
                log(&format!(
                    "  未知根键 [{}]\\{} \\{}: {}",
                    r.root, r.key_path, r.name, e
                ));
                continue;
            }
        };
        let res = RegKey::create(root, &r.key_path, KEY_ALL_ACCESS)
            .and_then(|k| k.set_value(&r.name, r.ty, &r.data));
        match res {
            Ok(()) => ok += 1,
            Err(e) => {
                fail += 1;
                log(&format!(
                    "  写入失败 [{}]\\{} \\{}: {}",
                    r.root, r.key_path, r.name, e
                ));
            }
        }
    }
    (ok, fail)
}

pub(crate) const ENV_USER: (&str, &str) = ("HKCU", "Environment");
pub(crate) const ENV_MACHINE: (&str, &str) = (
    "HKLM",
    "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment",
);
pub(crate) const CLOUDSTORE: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\CloudStore\\Store\\Cache\\DefaultAccount";
pub(crate) const EXPLORER_ADVANCED: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced";

pub(crate) fn collect_layout_records(log: &mut dyn FnMut(&str)) -> Result<Vec<RegRecord>, String> {
    let mut records = Vec::new();
    let mut failed = 0usize;
    if let Ok(root) = RegKey::open(HKEY_CURRENT_USER, CLOUDSTORE, KEY_READ) {
        // 覆盖 $start.* 以及 $windows.data.unifiedtile.startglobalproperties$* 等布局相关键
        let tops = match root.sub_keys() {
            Ok(v) => v,
            Err(e) => {
                log(&format!(
                    "警告：枚举 CloudStore 顶层子键失败（{}），布局记录可能不完整。",
                    e
                ));
                Vec::new()
            }
        };
        for top in tops {
            if !top.to_ascii_lowercase().contains("start") {
                continue;
            }
            // 导出 $start.* 键本身及其所有下级子键的全部值
            let mut stack = vec![format!("{}\\{}", CLOUDSTORE, top)];
            while let Some(path) = stack.pop() {
                match RegKey::open(HKEY_CURRENT_USER, &path, KEY_READ) {
                    Ok(k) => {
                        let vals = match k.values() {
                            Ok(v) => v,
                            Err(e) => {
                                failed += 1;
                                log(&format!("警告：读取布局键 {} 的值失败（{}）。", path, e));
                                Vec::new()
                            }
                        };
                        for v in vals {
                            records.push(RegRecord {
                                root: "HKCU".into(),
                                key_path: path.clone(),
                                name: v.name,
                                ty: v.ty,
                                data: v.data,
                            });
                        }
                        match k.sub_keys() {
                            Ok(subs) => {
                                for sub in subs {
                                    stack.push(format!("{}\\{}", path, sub));
                                }
                            }
                            Err(e) => {
                                failed += 1;
                                log(&format!("警告：枚举布局键 {} 的子键失败（{}）。", path, e));
                            }
                        }
                    }
                    Err(e) => {
                        failed += 1;
                        log(&format!("警告：打开布局键 {} 失败（{}）。", path, e));
                    }
                }
            }
        }
    } else {
        log("警告：打开 CloudStore 根键失败，未能采集开始菜单布局注册表记录（新装系统此键可能尚未创建，属正常现象，可忽略）。");
    }
    // 与开始菜单相关的 Explorer\Advanced 设置
    if let Ok(adv) = RegKey::open(HKEY_CURRENT_USER, EXPLORER_ADVANCED, KEY_READ) {
        match adv.values() {
            Ok(vals) => {
                for v in vals {
                    if v.name.to_ascii_lowercase().starts_with("start_")
                        || v.name.eq_ignore_ascii_case("TaskbarAl")
                    {
                        records.push(RegRecord {
                            root: "HKCU".into(),
                            key_path: EXPLORER_ADVANCED.into(),
                            name: v.name,
                            ty: v.ty,
                            data: v.data,
                        });
                    }
                }
            }
            Err(e) => {
                log(&format!(
                    "警告：读取 {} 失败（{}），相关设置可能未备份。",
                    EXPLORER_ADVANCED, e
                ));
            }
        }
    }
    if failed > 0 {
        log(&format!(
            "警告：共 {} 个布局键读取失败，备份的开始菜单布局记录可能不完整。",
            failed
        ));
    }
    Ok(records)
}

pub(crate) fn collect_env_records() -> Result<Vec<RegRecord>, String> {
    let mut records = Vec::new();
    for &(root_tag, path) in &[ENV_USER, ENV_MACHINE] {
        let root = root_hkey(root_tag)?;
        // 与 values() 的失败语义保持一致：任一环境键不可读时整体报错，
        // 避免静默丢失半份环境变量备份
        let k =
            RegKey::open(root, path, KEY_READ).map_err(|e| format!("打开 {} 失败: {}", path, e))?;
        for v in k.values()? {
            records.push(RegRecord {
                root: root_tag.into(),
                key_path: path.into(),
                name: v.name,
                ty: v.ty,
                data: v.data,
            });
        }
    }
    Ok(records)
}
