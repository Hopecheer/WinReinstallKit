//! Win10 固定项提取与 Win11 LayoutModification.json 跨代转换

use crate::ffi::{REG_BINARY, REG_EXPAND_SZ, REG_SZ};
use crate::migrate::is_reparse_point;
use crate::registry::RegRecord;
use crate::util::utf16_bytes_to_string;
use std::fs;
use std::path::Path;

// ============================================================================
// Win10 固定项 → Win11 LayoutModification.json 转换
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PinItem {
    PackagedAppId(String),
    DesktopAppId(String),
    DesktopAppLink(String),
}

impl PinItem {
    pub(crate) fn to_json_object(&self) -> String {
        match self {
            PinItem::PackagedAppId(v) => format!("{{\"packagedAppId\":{}}}", json_quote(v)),
            PinItem::DesktopAppId(v) => format!("{{\"desktopAppId\":{}}}", json_quote(v)),
            PinItem::DesktopAppLink(v) => format!("{{\"desktopAppLink\":{}}}", json_quote(v)),
        }
    }
}

pub(crate) fn json_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn build_win11_layout_json(pins: &[PinItem]) -> String {
    if pins.is_empty() {
        return String::from("{\n  \"applyOnce\": true,\n  \"pinnedList\": []\n}\n");
    }
    let mut out = String::from("{\n  \"applyOnce\": true,\n  \"pinnedList\": [");
    for (i, p) in pins.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!("\n    {}", p.to_json_object()));
    }
    out.push_str("\n  ]\n}\n");
    out
}

pub(crate) fn push_unique_pins(
    dest: &mut Vec<PinItem>,
    seen: &mut std::collections::HashSet<String>,
    item: PinItem,
) {
    // AUMID 大小写敏感，保持原样去重；快捷方式路径按 Windows 习惯不区分大小写。
    let key = match &item {
        PinItem::PackagedAppId(s) => format!("packaged:{}", s),
        PinItem::DesktopAppId(s) => format!("desktop:{}", s),
        PinItem::DesktopAppLink(s) => format!("link:{}", s.to_ascii_lowercase()),
    };
    if seen.insert(key) {
        dest.push(item);
    }
}

pub(crate) fn parse_xml_attrs(tag: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let bytes = tag.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] as char).is_ascii_whitespace() {
            i += 1;
        }
        let start = i;
        while i < bytes.len()
            && ((bytes[i] as char).is_ascii_alphanumeric()
                || bytes[i] == b'_'
                || bytes[i] == b':'
                || bytes[i] == b'-')
        {
            i += 1;
        }
        if i == start {
            i += 1;
            continue;
        }
        let name = tag[start..i].to_string();
        while i < bytes.len() && (bytes[i] as char).is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && (bytes[i] as char).is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || (bytes[i] != b'"' && bytes[i] != b'\'') {
            continue;
        }
        let quote = bytes[i];
        i += 1;
        let vstart = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        let value = tag[vstart..i].to_string();
        if i < bytes.len() {
            i += 1;
        }
        attrs.push((name, value));
    }
    attrs
}

pub(crate) fn xml_unescape(s: &str) -> String {
    // 先解码数字实体再解码命名实体，避免 "&amp;#65;" 之类的字面文本被双重解码
    decode_xml_numeric_entities(s)
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// 解码 XML 数字实体（&#65; 十进制 / &#x4E2D; 十六进制）。
/// 码点无效（超界、替代区）或格式不符时保留原文，不产出乱码
pub(crate) fn decode_xml_numeric_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'&' && i + 2 < bytes.len() && bytes[i + 1] == b'#' {
            let (radix, start) = match bytes[i + 2] {
                b'x' | b'X' => (16u32, i + 3),
                _ => (10u32, i + 2),
            };
            let is_digit = |c: u8| {
                if radix == 16 {
                    c.is_ascii_hexdigit()
                } else {
                    c.is_ascii_digit()
                }
            };
            let mut end = start;
            while end < bytes.len() && is_digit(bytes[end]) {
                end += 1;
            }
            if end > start && end < bytes.len() && bytes[end] == b';' {
                if let Some(c) = u32::from_str_radix(&s[start..end], radix)
                    .ok()
                    .and_then(char::from_u32)
                {
                    // XML 1.0 合法字符:Tab/LF/CR 及 ≥0x20;其余控制字符不产出,保留原文
                    if c == '\t' || c == '\n' || c == '\r' || c >= '\u{20}' {
                        out.push(c);
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        let ch = s[i..].chars().next().unwrap_or('\u{FFFD}');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// 剥离 XML 注释（<!-- … -->），未闭合注释连同其后内容一并忽略。
/// 避免注释文本中的 <、> 被当作标签解析导致提取错位
fn strip_xml_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    loop {
        match rest.find("<!--") {
            Some(ci) => {
                out.push_str(&rest[..ci]);
                match rest[ci + 4..].find("-->") {
                    Some(ce) => rest = &rest[ci + 4 + ce + 3..],
                    None => return out,
                }
            }
            None => {
                out.push_str(rest);
                return out;
            }
        }
    }
}

/// 从 Win10 LayoutModification.xml 片段中提取固定项（保序去重）
pub(crate) fn extract_xml_pin_items(xml: &str) -> Vec<PinItem> {
    let mut pins = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let xml_clean = strip_xml_comments(xml);
    let mut rest = xml_clean.as_str();
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        let gt = match rest.find('>') {
            Some(v) => v,
            None => break,
        };
        let tag = &rest[..gt];
        rest = &rest[gt + 1..];
        let name_end = tag
            .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
            .unwrap_or(tag.len());
        let tag_name = &tag[..name_end];
        // SecondaryTile 是二级磁贴，其 AppUserModelID 语义与普通固定项不同，
        // 与 JSON 侧跳过 secondaryTile 的策略对齐，避免跨代转换时重复/误提取
        if tag_name.contains("SecondaryTile") {
            continue;
        }
        if !tag_name.contains("Tile") {
            continue;
        }
        for (attr, value) in parse_xml_attrs(tag) {
            let v = xml_unescape(value.trim());
            if v.is_empty() {
                continue;
            }
            let item = match attr.to_ascii_lowercase().as_str() {
                "appusermodelid" => {
                    if v.contains('!') {
                        Some(PinItem::PackagedAppId(v.clone()))
                    } else {
                        Some(PinItem::DesktopAppId(v.clone()))
                    }
                }
                "desktopapplicationid" => Some(PinItem::DesktopAppId(v.clone())),
                "desktopapplicationlinkpath" => Some(PinItem::DesktopAppLink(v.clone())),
                _ => None,
            };
            if let Some(p) = item {
                push_unique_pins(&mut pins, &mut seen, p);
            }
        }
    }
    pins
}

/// 从 LayoutModification.json 的 pinnedList 中提取固定项
pub(crate) fn extract_json_pin_items(json: &str) -> Vec<PinItem> {
    let mut pins = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let b = json.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] != b'"' {
            i += 1;
            continue;
        }
        let ks = i + 1;
        let mut ke = ks;
        while ke < b.len() && b[ke] != b'"' && b[ke] != b'\\' {
            ke += 1;
        }
        if ke >= b.len() || b[ke] != b'"' {
            i += 1;
            continue;
        }
        let key = &json[ks..ke];
        let mut p = ke + 1;
        while p < b.len() && (b[p] as char).is_ascii_whitespace() {
            p += 1;
        }
        if p >= b.len() || b[p] != b':' {
            i = ke + 1;
            continue;
        }
        p += 1;
        while p < b.len() && (b[p] as char).is_ascii_whitespace() {
            p += 1;
        }
        if p < b.len() && b[p] == b'{' && key.eq_ignore_ascii_case("secondaryTile") {
            // 跳过 secondaryTile 嵌套对象，避免把其中 packagedAppId 误当成普通固定项
            let mut depth = 0usize;
            let mut in_str = false;
            let mut esc = false;
            while p < b.len() {
                let c = b[p];
                if in_str {
                    if esc {
                        esc = false;
                    } else if c == b'\\' {
                        esc = true;
                    } else if c == b'"' {
                        in_str = false;
                    }
                } else {
                    match c {
                        b'"' => in_str = true,
                        b'{' => depth += 1,
                        b'}' => {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                p += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                p += 1;
            }
            i = p;
            continue;
        }
        if p >= b.len() || b[p] != b'"' {
            i = ke + 1;
            continue;
        }
        let vs = p + 1;
        let mut ve = vs;
        let mut raw_val: Vec<u8> = Vec::new();
        while ve < b.len() && b[ve] != b'"' {
            if b[ve] == b'\\' && ve + 1 < b.len() {
                let next = b[ve + 1];
                // 支持 \uXXXX（含 BMP 内中文）：代理对（BMP 外字符如 emoji）先合并成完整码点
                if next == b'u' && ve + 6 <= b.len() {
                    let hex = std::str::from_utf8(&b[ve + 2..ve + 6]).unwrap_or("");
                    let parsed = u32::from_str_radix(hex, 16).ok();
                    let mut adv = 6usize;
                    let cp = match parsed {
                        // 高位替代项后跟 \uXXXX 低位替代项时合并为一个码点
                        Some(h) if (0xD800..=0xDBFF).contains(&h) => {
                            if ve + 12 <= b.len() && b[ve + 6] == b'\\' && b[ve + 7] == b'u' {
                                let hex2 = std::str::from_utf8(&b[ve + 8..ve + 12]).unwrap_or("");
                                match u32::from_str_radix(hex2, 16).ok() {
                                    Some(l) if (0xDC00..=0xDFFF).contains(&l) => {
                                        adv = 12;
                                        Some(0x1_0000 + ((h - 0xD800) << 10) + (l - 0xDC00))
                                    }
                                    _ => None,
                                }
                            } else {
                                None
                            }
                        }
                        // 孤立替代项不是合法字符，保留原文交由后续 fallback
                        Some(h) if (0xDC00..=0xDFFF).contains(&h) => None,
                        other => other,
                    };
                    if let Some(cp) = cp.and_then(char::from_u32) {
                        let mut ubuf = [0u8; 4];
                        raw_val.extend_from_slice(cp.encode_utf8(&mut ubuf).as_bytes());
                        ve += adv;
                        continue;
                    }
                }
                // JSON 合法转义:" \\ / b f n r t(\u 由上方分支处理);
                // 未知转义(含孤立代理的 \uXXXX)保留反斜杠与字符,按原文处理
                let mapped = match next {
                    b'"' => Some(b'"'),
                    b'\\' => Some(b'\\'),
                    b'/' => Some(b'/'),
                    b'b' => Some(0x08),
                    b'f' => Some(0x0C),
                    b'n' => Some(b'\n'),
                    b'r' => Some(b'\r'),
                    b't' => Some(b'\t'),
                    _ => None,
                };
                match mapped {
                    Some(c) => raw_val.push(c),
                    None => {
                        raw_val.push(b'\\');
                        raw_val.push(next);
                    }
                }
                ve += 2;
            } else {
                raw_val.push(b[ve]);
                ve += 1;
            }
        }
        let val = String::from_utf8_lossy(&raw_val).into_owned();
        let lk = key.to_ascii_lowercase();
        let item = match lk.as_str() {
            "packagedappid" => Some(PinItem::PackagedAppId(val)),
            "desktopappid" => Some(PinItem::DesktopAppId(val)),
            "desktopapplink" => Some(PinItem::DesktopAppLink(val)),
            _ => None,
        };
        if let Some(pin) = item {
            push_unique_pins(&mut pins, &mut seen, pin);
        }
        i = ve + 1;
    }
    pins
}

/// 二进制中可作为文本路径的 UTF-16 码元（含中文/全角等常见字符）
pub(crate) fn is_text_wide_unit(u: u16) -> bool {
    (0x20..=0x7E).contains(&u)
        || (0x00A0..=0x00FF).contains(&u)
        || (0x2010..=0x2027).contains(&u)
        || (0x2E80..=0x9FFF).contains(&u)
        || (0xFF00..=0xFFEF).contains(&u)
}

/// 将二进制中疑似 AUMID / .lnk 路径的字符串分类为固定项
pub(crate) fn classify_pin_candidate(raw: &str) -> Option<PinItem> {
    let s = raw
        .trim()
        .trim_matches(|c: char| c.is_control() || c == '\u{FFFD}');
    let n = s.chars().count();
    if n < 6 || n > 400 {
        return None;
    }
    // .lnk 路径允许中文等非 ASCII 字符（中文 Windows 的快捷方式名普遍是中文）
    if s.to_ascii_lowercase().ends_with(".lnk") && s.contains('\\') {
        return Some(PinItem::DesktopAppLink(s.to_string()));
    }
    if !s.is_ascii() {
        return None;
    }
    if s.contains('!')
        && !s.contains('\\')
        && !s.contains(' ')
        && (s.contains('.') || s.contains('_') || s.to_ascii_lowercase().ends_with("!app"))
        && s.chars().all(|c| c.is_ascii_graphic())
    {
        return Some(PinItem::PackagedAppId(s.to_string()));
    }
    None
}

pub(crate) fn collect_binary_strings(data: &[u8]) -> Vec<String> {
    // 单个字符串的最大保留长度。超过 400 字符的候选本就会被 classify_pin_candidate 拒绝，
    // 此处提前截断，避免异常二进制数据导致超大字符串。
    const MAX_KEEP: usize = 1024;
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_len = 0usize;
    for pair in data.chunks_exact(2) {
        let u = u16::from_le_bytes([pair[0], pair[1]]);
        if is_text_wide_unit(u) {
            if let Some(c) = char::from_u32(u as u32) {
                if cur_len < MAX_KEEP {
                    cur.push(c);
                }
                cur_len += 1;
                continue;
            }
        }
        if cur_len >= 6 {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.clear();
        }
        cur_len = 0;
    }
    if cur_len >= 6 {
        out.push(cur);
    }
    let mut cur = String::new();
    let mut cur_len = 0usize;
    for &b in data {
        if (0x20..0x7F).contains(&b) {
            if cur_len < MAX_KEEP {
                cur.push(b as char);
            }
            cur_len += 1;
        } else {
            if cur_len >= 6 {
                out.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
            cur_len = 0;
        }
    }
    if cur_len >= 6 {
        out.push(cur);
    }
    out
}

pub(crate) fn collect_pins_from_bytes(
    data: &[u8],
    pins: &mut Vec<PinItem>,
    seen: &mut std::collections::HashSet<String>,
) {
    for s in collect_binary_strings(data) {
        if let Some(p) = classify_pin_candidate(&s) {
            push_unique_pins(pins, seen, p);
        }
    }
}

pub(crate) fn collect_pins_from_dir(
    root: &Path,
    pins: &mut Vec<PinItem>,
    seen: &mut std::collections::HashSet<String>,
) {
    // 显式栈迭代：目录深度不消耗调用栈，与 copy_tree / measure_dir / move_tree_recursive 一致
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(v) => v,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let ft = match entry.file_type() {
                Ok(v) => v,
                Err(_) => continue,
            };
            if ft.is_dir() {
                // junction/符号链接目录不入栈，防止指向祖先时死循环（与 copy_tree 对齐）
                if is_reparse_point(&path) {
                    continue;
                }
                stack.push(path);
            } else if ft.is_file() {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                if size == 0 || size > 64 * 1024 * 1024 {
                    continue;
                }
                if let Ok(data) = fs::read(&path) {
                    collect_pins_from_bytes(&data, pins, seen);
                }
            }
        }
    }
}

/// 读取文本文件，兼容 UTF-8（含/不含 BOM）与 UTF-16 LE/BE
pub(crate) fn read_text_auto(path: &Path) -> Option<String> {
    let data = fs::read(path).ok()?;
    if data.len() >= 2 && data[0] == 0xFF && data[1] == 0xFE {
        let mut units = Vec::with_capacity((data.len() - 2) / 2);
        for pair in data[2..].chunks_exact(2) {
            units.push(u16::from_le_bytes([pair[0], pair[1]]));
        }
        Some(String::from_utf16_lossy(&units))
    } else if data.len() >= 2 && data[0] == 0xFE && data[1] == 0xFF {
        let mut units = Vec::with_capacity((data.len() - 2) / 2);
        for pair in data[2..].chunks_exact(2) {
            units.push(u16::from_be_bytes([pair[0], pair[1]]));
        }
        Some(String::from_utf16_lossy(&units))
    } else {
        let start = if data.len() >= 3 && data[0] == 0xEF && data[1] == 0xBB && data[2] == 0xBF {
            3
        } else {
            0
        };
        Some(String::from_utf8_lossy(&data[start..]).into_owned())
    }
}

/// 从 Win10 备份目录（XML/JSON + 注册表 + start.bin + Caches 缓存库）提取可迁移到 Win11 的固定项
pub(crate) fn extract_pin_items(dir: &Path, records: &[RegRecord]) -> Vec<PinItem> {
    let mut pins = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let shell = dir.join("shell_layout");

    // 1) 优先从 LayoutModification.xml / .json 解析
    if let Some(text) = read_text_auto(&shell.join("LayoutModification.xml")) {
        for p in extract_xml_pin_items(&text) {
            push_unique_pins(&mut pins, &mut seen, p);
        }
    }
    if let Some(text) = read_text_auto(&shell.join("LayoutModification.json")) {
        for p in extract_json_pin_items(&text) {
            push_unique_pins(&mut pins, &mut seen, p);
        }
    }
    // 2) 从注册表记录中的 XML / JSON 文本与二进制 blob 提取
    for r in records {
        if r.ty == REG_SZ || r.ty == REG_EXPAND_SZ {
            let text = utf16_bytes_to_string(&r.data);
            if text.contains("Tile") {
                for p in extract_xml_pin_items(&text) {
                    push_unique_pins(&mut pins, &mut seen, p);
                }
            }
            if text.contains("pinnedList") {
                for p in extract_json_pin_items(&text) {
                    push_unique_pins(&mut pins, &mut seen, p);
                }
            }
        }
        if r.ty == REG_BINARY {
            collect_pins_from_bytes(&r.data, &mut pins, &mut seen);
        }
    }
    // 3) 从 start.bin / start2.bin 补充
    for name in ["start.bin", "start2.bin"] {
        if let Ok(data) = fs::read(shell.join(name)) {
            collect_pins_from_bytes(&data, &mut pins, &mut seen);
        }
    }
    // 4) 从 Win10 的布局缓存库（Caches/*.db）、开始页与 TileDataLayer 数据库提取。
    // 缓存库记录的是 Shell 显示过的全部快捷方式映射而非仅固定项，
    // 仅在前三步未能识别出任何固定项时兑底启用，避免把未固定的项也带入 pinnedList
    if pins.is_empty() {
        for sub in [
            "layout_caches",
            "explorer_start_page",
            "tiledatalayer_database",
        ] {
            let p = dir.join(sub);
            if p.is_dir() {
                collect_pins_from_dir(&p, &mut pins, &mut seen);
            }
        }
    }
    pins
}
