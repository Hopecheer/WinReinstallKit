//! Win32 GUI、后台任务框架与程序入口

use std::fs;
use std::path::Path;

use crate::backup::{Selection, do_backup, do_restore};
use crate::ffi::{
    AdjustWindowRectEx, BROWSEINFOW, BS_AUTOCHECKBOX, BS_GROUPBOX, CDDS_ITEMPREPAINT,
    CDDS_PREPAINT, CDRF_DODEFAULT, CDRF_NEWFONT, CDRF_NOTIFYITEMDRAW, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    CreateFontW, CreateMutexW, CreateWindowExW, DEFAULT_CHARSET, DEFAULT_PITCH, DefWindowProcW,
    DeleteObject, DestroyWindow, DispatchMessageW, EM_REPLACESEL, EM_SCROLLCARET, EM_SETLIMITTEXT,
    EM_SETSEL, ERROR_ALREADY_EXISTS, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, EnableWindow,
    GetClientRect, GetDC, GetDeviceCaps, GetDlgItem, GetLastError, GetMessageW, GetModuleHandleW,
    GetProcAddress, GetSystemMetrics, GetWindowTextLengthW, GetWindowTextW, HFONT, HINSTANCE,
    HMENU, HWND, IDYES, INITCOMMONCONTROLSEX, InitCommonControlsEx, IsDialogMessageW, IsWindow,
    LOGPIXELSX, LPARAM, LRESULT, LVCF_FMT, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_PARAM, LVIF_TEXT,
    LVIS_STATEIMAGEMASK, LVITEMW, LVM_DELETEALLITEMS, LVM_GETITEMCOUNT, LVM_GETITEMSTATE,
    LVM_GETITEMW, LVM_INSERTCOLUMNW, LVM_INSERTITEMW, LVM_SETEXTENDEDLISTVIEWSTYLE,
    LVM_SETITEMSTATE, LVM_SETITEMTEXTW, LVS_EX_CHECKBOXES, LVS_EX_FULLROWSELECT, LVS_EX_GRIDLINES,
    LVS_REPORT, LVS_SINGLESEL, LoadCursorW, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING,
    MB_YESNO, MINMAXINFO, MSG, MessageBoxW, MoveWindow, NM_CUSTOMDRAW, NMHDR, NMLVCUSTOMDRAW,
    OUT_TT_PRECIS, POINT, PostMessageW, PostQuitMessage, RECT, RegisterClassExW, ReleaseDC,
    SHBrowseForFolderW, SHGetPathFromIDListW, SS_LEFT, SW_HIDE, SW_SHOW, SWP_NOACTIVATE,
    SWP_NOZORDER, SendMessageW, SetProcessDPIAware, SetWindowPos, ShowWindow, TranslateMessage,
    UpdateWindow, WM_APP_DONE, WM_APP_LOG, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED,
    WM_GETMINMAXINFO, WM_NOTIFY, WM_SETFONT, WM_SETTEXT, WM_SIZE, WNDCLASSEXW, WPARAM, WS_BORDER,
    WS_CHILD, WS_EX_CLIENTEDGE, WS_GROUP, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL, from_wide, wide,
};
use crate::migrate::{
    KNOWN_FOLDERS, known_folder_path, migrate_personal_folders, path_is_same_or_inside,
    recover_pending_migrations, same_volume,
};
use crate::path::{PathEntry, PathEntryKind, Scope, remove_path_items, scan_env_paths, scan_paths};
use crate::slim::{
    SLIM_CHECK_LABELS, SLIM_RULES, SlimItemStat, SlimResult, SlimRuleId, clean_slim, format_bytes,
    scan_slim, scan_slim_summary, system_drive_root,
};
use crate::util::{
    broadcast_environment_change, compatibility_note, computer_name, is_admin, is_cross_version,
    os_family, os_product, os_version, run_as_admin,
};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::null;
use std::ptr::null_mut;

pub(crate) const ID_TAB_MAIN: u16 = 100;
pub(crate) const ID_TAB_PATH: u16 = 101;
pub(crate) const ID_ADMIN: u16 = 102;
pub(crate) const ID_TAB_MIGRATE: u16 = 103;
pub(crate) const ID_TAB_SLIM: u16 = 104;

pub(crate) const ID_BK_LAYOUT: u16 = 110;
pub(crate) const ID_BK_CURRENT: u16 = 111;
pub(crate) const ID_BK_ALL: u16 = 112;
pub(crate) const ID_BK_ENV: u16 = 113;
pub(crate) const ID_BK_ROOT: u16 = 114;
pub(crate) const ID_BK_BROWSE: u16 = 115;
pub(crate) const ID_BK_RUN: u16 = 116;

pub(crate) const ID_RS_LAYOUT: u16 = 120;
pub(crate) const ID_RS_CURRENT: u16 = 121;
pub(crate) const ID_RS_ALL: u16 = 122;
pub(crate) const ID_RS_ENV: u16 = 123;
pub(crate) const ID_RS_DIR: u16 = 124;
pub(crate) const ID_RS_BROWSE: u16 = 125;
pub(crate) const ID_RS_RUN: u16 = 126;
pub(crate) const ID_RS_APPLY_PINS: u16 = 127;

pub(crate) const ID_LOG: u16 = 130;

pub(crate) const ID_PATH_SCAN: u16 = 140;
pub(crate) const ID_PATH_LIST: u16 = 141;
pub(crate) const ID_PATH_CONFIRM: u16 = 142;
pub(crate) const ID_PATH_DELETE: u16 = 143;
pub(crate) const ID_PATH_SELECT_INVALID: u16 = 144;

pub(crate) const ID_MIG_BASE: u16 = 150;
pub(crate) const ID_MIG_BROWSE: u16 = 151;
pub(crate) const ID_MIG_RUN: u16 = 152;
pub(crate) const ID_MIG_CHECK_BASE: u16 = 160;

pub(crate) const ID_SLIM_SCAN: u16 = 170;
pub(crate) const ID_SLIM_RUN: u16 = 171;
pub(crate) const ID_SLIM_CHECK_BASE: u16 = 180;

pub(crate) const WIN_W: i32 = 980;
pub(crate) const WIN_H: i32 = 700;

pub(crate) struct Controls {
    pub(crate) main_panel: Vec<HWND>,
    pub(crate) path_panel: Vec<HWND>,
    pub(crate) migrate_panel: Vec<HWND>,
    pub(crate) slim_panel: Vec<HWND>,
    /// 后台任务期间需要禁用的交互控件
    pub(crate) action_buttons: Vec<HWND>,
    /// 设计基准坐标（WIN_W x WIN_H）下所有控件的原始矩形，供 WM_SIZE 等比重排
    pub(crate) layout_rects: Vec<(HWND, RECT)>,
    pub(crate) bk_root: HWND,
    pub(crate) rs_dir: HWND,
    pub(crate) log: HWND,
    pub(crate) log_group: HWND,
    pub(crate) path_list: HWND,
    pub(crate) path_confirm: HWND,
    pub(crate) migrate_base: HWND,
    pub(crate) migrate_checks: Vec<HWND>,
    pub(crate) migrate_summary: HWND,
    pub(crate) slim_checks: Vec<HWND>,
    pub(crate) slim_summary: HWND,
    #[allow(dead_code)]
    pub(crate) status: HWND,
    pub(crate) compat: HWND,
    pub(crate) rs_apply_pins: HWND,
}

pub(crate) struct AppState {
    pub(crate) ctrls: Controls,
    pub(crate) bk_sel: Selection,
    pub(crate) rs_sel: Selection,
    pub(crate) apply_pins: bool,
    pub(crate) path_entries: Vec<PathEntry>,
    /// 当前标签页：0 = 备份与恢复，1 = PATH/环境变量验证，2 = 个人文件夹迁移，3 = 系统盘安全瘦身
    pub(crate) active_tab: u8,
    /// 最近一次瘦身扫描结果（供清理前展示预估）
    pub(crate) slim_stats: Vec<SlimItemStat>,
    /// 与 slim_stats 对应的规则勾选状态；不一致即视为预估过期，须重新扫描
    pub(crate) slim_stats_selection: Vec<bool>,
    /// 后台任务执行中标志：防止重入并拦截 WM_CLOSE
    pub(crate) busy: bool,
    #[allow(dead_code)]
    pub(crate) admin: bool,
}

// UI 线程状态统一存放于 thread_local（修复 P2-15：2024 edition 下 static mut 取引用为 deny）：
// 后台工作线程仅通过 PostMessageW 与 UI 线程通信，绝不触碰以下状态
thread_local! {
    static APP_STATE: std::cell::RefCell<Option<AppState>> =
        const { std::cell::RefCell::new(None) };
    static MAIN_HWND_CELL: std::cell::Cell<HWND> = const { std::cell::Cell::new(null_mut()) };
    static GUI_FONT_CELL: std::cell::Cell<HFONT> = const { std::cell::Cell::new(null_mut()) };
    /// 忙碌期间收到关闭请求时置位，待当前后台任务完成后由 WM_APP_DONE 安全销毁窗口
    static CLOSE_AFTER_TASK_CELL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// 关闭确认模态框重入守卫：提示框打开期间同步派发的 WM_CLOSE 直接忽略（修复 P2-18）
    static CLOSE_PROMPT_OPEN_CELL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// 清理确认等待后台预估扫描完成（避免 UI 线程同步扫描阻塞窗口）
    static PENDING_CLEAN_CONFIRM_CELL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 独占借用应用状态执行 f；状态未初始化时 f 收到 None
pub(crate) fn with_app<R>(f: impl FnOnce(Option<&mut AppState>) -> R) -> R {
    APP_STATE.with(|s| f(s.borrow_mut().as_mut()))
}

/// 只读借用应用状态执行 f；状态未初始化时 f 收到 None
pub(crate) fn with_app_ref<R>(f: impl FnOnce(Option<&AppState>) -> R) -> R {
    APP_STATE.with(|s| f(s.borrow().as_ref()))
}

/// 初始化/整体替换应用状态（run 初始化与测试装/卸载用）
pub(crate) fn set_app_state(state: AppState) {
    APP_STATE.with(|s| *s.borrow_mut() = Some(state));
}

/// 清空应用状态（仅测试收尾用；非 test 编译不产生 dead_code 警告）
#[cfg(test)]
pub(crate) fn clear_app_state() {
    APP_STATE.with(|s| *s.borrow_mut() = None);
}

pub(crate) fn main_hwnd() -> HWND {
    MAIN_HWND_CELL.get()
}

pub(crate) fn set_main_hwnd(h: HWND) {
    MAIN_HWND_CELL.set(h);
}

pub(crate) fn gui_font() -> HFONT {
    GUI_FONT_CELL.get()
}

pub(crate) fn set_gui_font(f: HFONT) {
    GUI_FONT_CELL.set(f);
}

pub(crate) fn close_after_task() -> bool {
    CLOSE_AFTER_TASK_CELL.get()
}

pub(crate) fn set_close_after_task(v: bool) {
    CLOSE_AFTER_TASK_CELL.set(v);
}

pub(crate) fn close_prompt_open() -> bool {
    CLOSE_PROMPT_OPEN_CELL.get()
}

pub(crate) fn set_close_prompt_open(v: bool) {
    CLOSE_PROMPT_OPEN_CELL.set(v);
}

/// 读取并清除“清理确认待确认”标志
pub(crate) fn take_pending_clean_confirm() -> bool {
    PENDING_CLEAN_CONFIRM_CELL.replace(false)
}

pub(crate) fn set_pending_clean_confirm(v: bool) {
    PENDING_CLEAN_CONFIRM_CELL.set(v);
}

thread_local! {
    /// 仅 UI 线程访问：build_ui 期间登记控件设计基准矩形，供 WM_SIZE 等比重排
    static UI_LAYOUT_RECS: std::cell::RefCell<Vec<(HWND, RECT)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// 启用 Per-Monitor V2 DPI 感知（Win10 1703+），失败则回退到系统 DPI 感知
pub(crate) fn enable_dpi_awareness() {
    unsafe {
        let user32 = GetModuleHandleW(wide("user32.dll").as_ptr());
        if !user32.is_null() {
            let proc = GetProcAddress(
                user32,
                b"SetProcessDpiAwarenessContext\0".as_ptr() as *const i8,
            );
            if !proc.is_null() {
                type FnSetDpiCtx = unsafe extern "system" fn(isize) -> i32;
                let f: FnSetDpiCtx = std::mem::transmute(proc);
                // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = (-4)
                if f(-4) != 0 {
                    return;
                }
            }
        }
        SetProcessDPIAware();
    }
}

/// 获取窗口当前 DPI；优先 GetDpiForWindow（Win10 1607+），回退 GetDeviceCaps
pub(crate) fn window_dpi(hwnd: HWND) -> u32 {
    unsafe {
        let user32 = GetModuleHandleW(wide("user32.dll").as_ptr());
        if !user32.is_null() {
            let proc = GetProcAddress(user32, b"GetDpiForWindow\0".as_ptr() as *const i8);
            if !proc.is_null() {
                type FnGetDpi = unsafe extern "system" fn(HWND) -> u32;
                let f: FnGetDpi = std::mem::transmute(proc);
                let d = f(hwnd);
                if d >= 96 {
                    return d;
                }
            }
        }
        let dc = GetDC(hwnd);
        let dpi = if dc.is_null() {
            96
        } else {
            let v = GetDeviceCaps(dc, LOGPIXELSX) as u32;
            ReleaseDC(hwnd, dc);
            v
        };
        dpi.max(96)
    }
}

/// 由期望客户区尺寸推算窗口外框尺寸（含标题栏和边框），确保设计基准与字体缩放一致
pub(crate) fn window_outer_size(
    client_w: i32,
    client_h: i32,
    style: u32,
    ex_style: u32,
) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    if unsafe { AdjustWindowRectEx(&mut rc, style, 0, ex_style) } == 0 {
        return (client_w, client_h);
    }
    (rc.right - rc.left, rc.bottom - rc.top)
}

pub(crate) fn client_size(hwnd: HWND) -> (i32, i32) {
    unsafe {
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetClientRect(hwnd, &mut rc) == 0 {
            return (WIN_W, WIN_H);
        }
        (rc.right - rc.left, rc.bottom - rc.top)
    }
}

/// 按客户区尺寸对设计基准（WIN_W x WIN_H）等比重排全部控件
pub(crate) fn layout_controls(hwnd: HWND) {
    let (cx, cy) = client_size(hwnd);
    if cx <= 0 || cy <= 0 {
        return;
    }
    let sx = cx as f32 / WIN_W as f32;
    let sy = cy as f32 / WIN_H as f32;
    let rects = match with_app_ref(|a| a.map(|x| x.ctrls.layout_rects.clone())) {
        Some(r) => r,
        None => return,
    };
    for (h, r) in rects {
        let x = (r.left as f32 * sx).round() as i32;
        let y = (r.top as f32 * sy).round() as i32;
        let w = ((r.right - r.left) as f32 * sx).round().max(1.0) as i32;
        let ht = ((r.bottom - r.top) as f32 * sy).round().max(1.0) as i32;
        unsafe { MoveWindow(h, x, y, w, ht, 1) };
    }
}

pub(crate) fn make_control(
    parent: HWND,
    hinst: HINSTANCE,
    class: &str,
    text: &str,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: u16,
) -> HWND {
    let cn = wide(class);
    let tx = wide(text);
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            cn.as_ptr(),
            tx.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            parent,
            id as usize as HMENU,
            hinst,
            null_mut(),
        )
    };
    if !hwnd.is_null() {
        unsafe { SendMessageW(hwnd, WM_SETFONT, gui_font() as usize, 1) };
        UI_LAYOUT_RECS.with(|v| {
            v.borrow_mut().push((
                hwnd,
                RECT {
                    left: x,
                    top: y,
                    right: x + w,
                    bottom: y + h,
                },
            ))
        });
    }
    hwnd
}

pub(crate) fn set_text(hwnd: HWND, s: &str) {
    if !hwnd.is_null() {
        let t = wide(s);
        unsafe { SendMessageW(hwnd, WM_SETTEXT, 0, t.as_ptr() as LPARAM) };
    }
}

pub(crate) fn set_checked(hwnd: HWND, checked: bool) {
    if !hwnd.is_null() {
        unsafe { SendMessageW(hwnd, BM_SETCHECK, checked as usize, 0) };
    }
}

pub(crate) fn get_text(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        let mut buf = vec![0u16; (len as usize) + 1];
        GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        while buf.last() == Some(&0) {
            buf.pop();
        }
        String::from_utf16_lossy(&buf)
    }
}

pub(crate) fn append_log(line: &str) {
    let h = with_app_ref(|a| a.map(|x| x.ctrls.log)).unwrap_or(std::ptr::null_mut());
    if h.is_null() {
        return;
    }
    unsafe {
        let len = GetWindowTextLengthW(h);
        // 仅当日志接近上限时才读取全量并裁剪；常规追加用 EM_REPLACESEL（O(1)），
        // 避免每次全量 Get/SetWindowText 带来的 O(n²) 开销。
        const TRIM_THRESHOLD: i32 = 32_000;
        const MAX_LOG_BYTES: usize = 200_000;
        if len > TRIM_THRESHOLD {
            let mut buf = vec![0u16; (len as usize) + 1];
            GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
            while buf.last() == Some(&0) {
                buf.pop();
            }
            let mut cur = String::from_utf16_lossy(&buf);
            cur.push_str("\r\n");
            cur.push_str(line);
            if cur.len() > MAX_LOG_BYTES {
                let mut cut = cur.len() - MAX_LOG_BYTES;
                while cut < cur.len() && !cur.is_char_boundary(cut) {
                    cut += 1;
                }
                let tail = &cur[cut..];
                let skip = tail.find('\n').map(|p| p + 1).unwrap_or(0);
                let trimmed = format!("...（较早日志已截断）{}", &tail[skip..]);
                let t = wide(&trimmed);
                SendMessageW(h, WM_SETTEXT, 0, t.as_ptr() as LPARAM);
                return;
            }
        }
        let cur_len = GetWindowTextLengthW(h);
        let text = if cur_len == 0 {
            line.to_string()
        } else {
            format!("\r\n{}", line)
        };
        let t = wide(&text);
        let pos = cur_len as usize;
        SendMessageW(h, EM_SETSEL, pos, pos as LPARAM);
        SendMessageW(h, EM_REPLACESEL, 0, t.as_ptr() as LPARAM);
        SendMessageW(h, EM_SCROLLCARET, 0, 0);
    }
}

// ============================================================================
// 后台任务框架：长操作在工作线程执行，仅通过 PostMessageW 与 UI 线程通信
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TaskKind {
    Backup,
    Restore,
    ScanPaths,
    DeletePaths,
    MigrateFolders,
    ScanSlim,
    CleanSlim,
}

pub(crate) enum TaskOutput {
    Backup(PathBuf),
    Restore,
    ScanPaths(Vec<PathEntry>),
    ScanSlim(Vec<SlimItemStat>, Vec<bool>),
    CleanSlim(SlimResult),
    DeletePaths {
        total: usize,
        picked: usize,
        failures: Vec<String>,
    },
    MigrateFolders {
        ok: usize,
        skipped: usize,
    },
}

pub(crate) struct TaskResult {
    pub(crate) kind: TaskKind,
    pub(crate) output: Result<TaskOutput, String>,
}

/// 工作线程投递一行日志；若投递失败则就地释放装箱字符串，避免内存泄漏
pub(crate) fn post_log(hwnd: HWND, line: &str) {
    if unsafe { IsWindow(hwnd) } == 0 {
        return;
    }
    let boxed = Box::into_raw(Box::new(line.to_string())) as *mut c_void as LPARAM;
    if unsafe { PostMessageW(hwnd, WM_APP_LOG, 0, boxed) } == 0 {
        unsafe { drop(Box::from_raw(boxed as *mut c_void as *mut String)) };
    }
}

/// 标记忙碌并禁用交互控件；返回 false 表示已有任务在运行或窗口已销毁
pub(crate) fn begin_task(hwnd: HWND, _kind: TaskKind) -> bool {
    // 完成提示框期间主窗口可能已被关闭（posted WM_CLOSE 触发 DestroyWindow），
    // 此时不得再派生新任务，否则线程会在进程退出时被强杀
    if main_hwnd().is_null() || unsafe { IsWindow(hwnd) } == 0 {
        return false;
    }
    with_app(|app| match app {
        Some(a) => {
            if a.busy {
                false
            } else {
                a.busy = true;
                for &h in &a.ctrls.action_buttons {
                    unsafe { EnableWindow(h, 0) };
                }
                true
            }
        }
        None => false,
    })
}

pub(crate) fn end_task() {
    with_app(|app| {
        if let Some(a) = app {
            a.busy = false;
            for &h in &a.ctrls.action_buttons {
                unsafe { EnableWindow(h, 1) };
            }
        }
    });
}

/// 启动工作线程；任务完成后向主窗口投递 WM_APP_DONE（携带 TaskResult 装箱指针）
pub(crate) fn spawn_task<F>(hwnd: HWND, kind: TaskKind, f: F)
where
    F: FnOnce(&dyn Fn(&str)) -> Result<TaskOutput, String> + Send + 'static,
{
    // 以 usize 传递窗口句柄，保证闭包满足 Send（原始指针不实现 Send）
    let hwnd_bits = hwnd as usize;
    let started = std::thread::Builder::new()
        .name("wrk-worker".into())
        .spawn(move || {
            let hwnd = hwnd_bits as HWND;
            let logger = |line: &str| post_log(hwnd, line);
            // 工作线程 panic 不得导致 WM_APP_DONE 永不到达、UI 永久卡在 busy 状态
            let output = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&logger)))
                .unwrap_or_else(|_| Err("后台任务发生内部异常，已安全中止。".to_string()));
            if unsafe { IsWindow(hwnd) } == 0 {
                return;
            }
            let boxed =
                Box::into_raw(Box::new(TaskResult { kind, output })) as *mut c_void as LPARAM;
            if unsafe { PostMessageW(hwnd, WM_APP_DONE, 0, boxed) } == 0 {
                unsafe { drop(Box::from_raw(boxed as *mut c_void as *mut TaskResult)) };
            }
        });
    if started.is_err() {
        end_task();
        append_log("错误：无法创建后台工作线程。");
    }
}

/// PATH 扫描结果汇总日志
pub(crate) fn path_scan_summary(entries: &[PathEntry]) -> String {
    let path_total = entries
        .iter()
        .filter(|e| e.kind == PathEntryKind::PathItem && e.readable)
        .count();
    let path_invalid = entries
        .iter()
        .filter(|e| e.kind == PathEntryKind::PathItem && e.readable && !e.exists)
        .count();
    let unreadable = entries
        .iter()
        .filter(|e| e.kind == PathEntryKind::PathItem && !e.readable)
        .count();
    let var_total = entries
        .iter()
        .filter(|e| e.kind == PathEntryKind::EnvVarPath)
        .count();
    let var_invalid = entries
        .iter()
        .filter(|e| e.kind == PathEntryKind::EnvVarPath && !e.exists)
        .count();
    format!(
        "扫描完成: PATH {} 项（不存在 {} 项{}）；其他环境变量路径候选 {} 个（不存在 {} 个，仅作验证提示，不在此处删除）。",
        path_total,
        path_invalid,
        if unreadable > 0 {
            format!("，读取失败 {} 项", unreadable)
        } else {
            String::new()
        },
        var_total,
        var_invalid
    )
}

pub(crate) fn msg_box(parent: HWND, text: &str, caption: &str, flags: u32) -> i32 {
    let t = wide(text);
    let c = wide(caption);
    unsafe { MessageBoxW(parent, t.as_ptr(), c.as_ptr(), flags) }
}

pub(crate) fn browse_folder(parent: HWND, title: &str) -> Option<String> {
    let title_w = wide(title);
    let mut display = [0u16; 260];
    let mut bi = BROWSEINFOW {
        hwndOwner: parent,
        pidlRoot: null_mut(),
        pszDisplayName: display.as_mut_ptr(),
        lpszTitle: title_w.as_ptr(),
        ulFlags: 0x0001 | 0x0010 | 0x0040, // BIF_RETURNONLYFSDIRS | BIF_EDITBOX | BIF_NEWDIALOGSTYLE
        lpfn: None,
        lParam: 0,
        iImage: 0,
    };
    unsafe {
        let pidl = SHBrowseForFolderW(&mut bi);
        if pidl.is_null() {
            return None;
        }
        let mut out = [0u16; 1024];
        let ok = SHGetPathFromIDListW(pidl, out.as_mut_ptr());
        CoTaskMemFree(pidl as *mut c_void);
        if ok == 0 {
            return None;
        }
        let len = (0..out.len()).take_while(|&i| out[i] != 0).count();
        Some(from_wide(out.as_ptr(), len))
    }
}

pub(crate) fn default_backup_root() -> String {
    let base = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|v| v.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("Backups").to_string_lossy().into_owned()
}

/// 若备份目录不存在则新建（幂等）；已存在但为文件时报错
pub(crate) fn ensure_backup_dir(dir: &Path) -> Result<(), String> {
    if dir.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dir).map_err(|e| format!("创建备份目录 {} 失败: {}", dir.display(), e))
}

/// 确保程序当前目录下的默认 Backups 目录存在，便于跨重装保存与恢复
pub(crate) fn ensure_default_backup_dir() -> Result<(), String> {
    ensure_backup_dir(&PathBuf::from(default_backup_root()))
}

pub(crate) fn refresh_compat() {
    let (dir_h, pins_h, compat_h) = with_app_ref(|a| match a {
        Some(x) => (x.ctrls.rs_dir, x.ctrls.rs_apply_pins, x.ctrls.compat),
        None => (null_mut(), null_mut(), null_mut()),
    });
    if compat_h.is_null() {
        return;
    }
    let dir = get_text(dir_h);
    let apply_note = if unsafe { SendMessageW(pins_h, BM_GETCHECK, 0, 0) } != 0 {
        " [自动应用固定项]"
    } else {
        ""
    };
    let text = if dir.trim().is_empty() {
        format!(
            "兼容状态：选择备份目录后自动检测（Win10 ↔ Win11 / LTSC）。{}",
            apply_note
        )
    } else if !Path::new(dir.trim()).is_dir() {
        "兼容状态：目录不存在。".to_string()
    } else if let Some(note) = compatibility_note(Path::new(dir.trim())) {
        let first: String = note.lines().next().unwrap_or("").chars().take(36).collect();
        format!("兼容模式：{}（详见日志）{}", first, apply_note)
    } else {
        format!(
            "兼容：与当前系统同代（{}），可完整恢复。{}",
            os_family(),
            apply_note
        )
    };
    set_text(compat_h, &text);
}

/// 读取 ListView 行绑定的 path_entries 数据索引（行号与数据下标不再隐式对齐）
pub(crate) fn path_entry_index_for_row(list: HWND, row: usize) -> Option<usize> {
    unsafe {
        let mut item = LVITEMW {
            mask: LVIF_PARAM,
            iItem: row as i32,
            iSubItem: 0,
            state: 0,
            stateMask: 0,
            pszText: null_mut(),
            cchTextMax: 0,
            iImage: 0,
            lParam: 0,
            iIndent: 0,
            iGroupId: 0,
            cColumns: 0,
            puColumns: null_mut(),
            piColFmt: null_mut(),
            iGroup: 0,
        };
        if SendMessageW(list, LVM_GETITEMW, row, &mut item as *mut LVITEMW as LPARAM) == 0 {
            return None;
        }
        Some(item.lParam as usize)
    }
}

pub(crate) fn refresh_path_list() {
    // 借用作用域最小化：先取出控件句柄与条目快照再释放借用，避免与日志追加重入冲突
    let (h, entries) = with_app_ref(|a| match a {
        Some(x) => (x.ctrls.path_list, x.path_entries.clone()),
        None => (null_mut(), Vec::new()),
    });
    if h.is_null() {
        return;
    }
    unsafe {
        SendMessageW(h, LVM_DELETEALLITEMS, 0, 0);
        let mut insert_failed = 0usize;
        for (i, e) in entries.iter().enumerate() {
            let scope = wide(e.scope.label());
            let name = wide(&e.name);
            let raw = wide(&e.raw);
            let expanded = wide(&e.expanded);
            let status = wide(if !e.readable {
                "读取失败"
            } else if e.exists {
                "存在"
            } else {
                "不存在"
            });
            let texts = [
                scope.as_ptr(),
                name.as_ptr(),
                raw.as_ptr(),
                expanded.as_ptr(),
                status.as_ptr(),
            ];
            let mut item = LVITEMW {
                mask: LVIF_TEXT | LVIF_PARAM,
                iItem: i as i32,
                iSubItem: 0,
                state: 0,
                stateMask: 0,
                pszText: scope.as_ptr() as *mut u16,
                cchTextMax: 0,
                iImage: 0,
                lParam: i as LPARAM,
                iIndent: 0,
                iGroupId: 0,
                cColumns: 0,
                puColumns: null_mut(),
                piColFmt: null_mut(),
                iGroup: 0,
            };
            let row = SendMessageW(h, LVM_INSERTITEMW, 0, &mut item as *mut LVITEMW as LPARAM);
            if row < 0 {
                insert_failed += 1;
                continue;
            }
            for (col, ptr) in texts.iter().enumerate().skip(1) {
                let mut sub = LVITEMW {
                    mask: LVIF_TEXT,
                    iItem: row as i32,
                    iSubItem: col as i32,
                    state: 0,
                    stateMask: 0,
                    pszText: *ptr as *mut u16,
                    cchTextMax: 0,
                    iImage: 0,
                    lParam: 0,
                    iIndent: 0,
                    iGroupId: 0,
                    cColumns: 0,
                    puColumns: null_mut(),
                    piColFmt: null_mut(),
                    iGroup: 0,
                };
                SendMessageW(
                    h,
                    LVM_SETITEMTEXTW,
                    row as usize,
                    &mut sub as *mut LVITEMW as LPARAM,
                );
            }
        }
        if insert_failed > 0 {
            append_log(&format!(
                "警告：PATH 列表有 {} 行插入失败，详情见日志。",
                insert_failed
            ));
        }
    }
}

/// 仅勾选「不存在」的 PATH 行，其余行保持未勾选（供“全选不存在项”按钮及测试调用）
pub(crate) fn select_invalid_paths() {
    let (list, path_entries) =
        match with_app_ref(|a| a.map(|x| (x.ctrls.path_list, x.path_entries.clone()))) {
            Some(v) => v,
            None => return,
        };
    unsafe {
        let count = SendMessageW(list, LVM_GETITEMCOUNT, 0, 0) as usize;
        let mut selected = 0usize;
        for row in 0..count {
            let idx = path_entry_index_for_row(list, row).unwrap_or(row);
            // 状态图像索引：1 = 未勾选，2 = 已勾选；占 state 的高 4 位
            // 仅 PATH 中明确不存在的项可勾选；读取失败行与其他环境变量验证行不可勾选
            let pick = path_entries
                .get(idx)
                .map(|e| e.kind == PathEntryKind::PathItem && e.readable && !e.exists)
                .unwrap_or(false);
            if pick {
                selected += 1;
            }
            let image = if pick { 2u32 } else { 1u32 };
            let mut item = LVITEMW {
                mask: 0,
                iItem: row as i32,
                iSubItem: 0,
                state: image << 12,
                stateMask: LVIS_STATEIMAGEMASK,
                pszText: null_mut(),
                cchTextMax: 0,
                iImage: 0,
                lParam: 0,
                iIndent: 0,
                iGroupId: 0,
                cColumns: 0,
                puColumns: null_mut(),
                piColFmt: null_mut(),
                iGroup: 0,
            };
            SendMessageW(
                list,
                LVM_SETITEMSTATE,
                row,
                &mut item as *mut LVITEMW as LPARAM,
            );
        }
        append_log(&format!(
            "已全选 {} 条不存在的 PATH 项（PATH 中已存在项、读取失败行及其他环境变量验证行已取消勾选）。",
            selected
        ));
    }
}

/// 迁移目标根目录的默认值。
/// 若原个人文件夹位于 C:\\Users\\<用户名>，则默认目标为第一个可用的非系统盘 X:\\Users\\<用户名>；
/// 无法确定用户名时回退到 X:\UserData。用户可在界面中自行修改。
pub(crate) fn default_migrate_base() -> String {
    let user = std::env::var("USERNAME")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| {
            !s.is_empty()
                && !s
                    .chars()
                    .any(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        })
        .or_else(|| {
            // USERNAME 不可用时从 USERPROFILE 末段提取
            std::env::var("USERPROFILE")
                .ok()
                .map(PathBuf::from)
                .and_then(|p| p.file_name()?.to_str().map(|s| s.to_string()))
        });
    let tail = match user {
        Some(u) if !u.is_empty() => format!("\\Users\\{}", u),
        _ => "\\UserData".to_string(),
    };
    for drive in ['D', 'E', 'F', 'G', 'H', 'I', 'J'] {
        let root = format!("{}:\\", drive);
        if Path::new(&root).is_dir() {
            return format!("{}:{}", drive, tail);
        }
    }
    String::new()
}

pub(crate) fn migrate_summary_text(base: &str) -> String {
    let b = base.trim();
    if b.is_empty() {
        "请选择目标根目录（建议非系统盘，例如 D:\\Users\\<用户名>）。".to_string()
    } else {
        format!(
            "目标：{}\\<文件夹名>（共 {} 个已知文件夹，详细路径见操作日志）",
            b.trim_end_matches('\\'),
            KNOWN_FOLDERS.len()
        )
    }
}

pub(crate) fn refresh_migrate_summary() {
    let Some((base_hwnd, summary_hwnd)) =
        with_app_ref(|a| a.map(|x| (x.ctrls.migrate_base, x.ctrls.migrate_summary)))
    else {
        return;
    };
    let base = get_text(base_hwnd);
    let text = migrate_summary_text(&base);
    set_text(summary_hwnd, &text);
}

pub(crate) fn append_known_folder_paths_log() {
    append_log("当前个人文件夹位置：");
    for def in KNOWN_FOLDERS.iter() {
        match known_folder_path(def) {
            Some(p) => append_log(&format!("  {}: {}", def.label, p.display())),
            None => append_log(&format!("  {}: (无法读取)", def.label)),
        }
    }
    append_log("提示：AppData 不建议迁移；OneDrive 托管的文件夹会自动跳过。");
}

pub(crate) fn on_migrate_folders() {
    unsafe {
        let hwnd = main_hwnd();
        let Some((base_text, selected, plan)) = with_app_ref(|a| {
            let app = match a {
                Some(x) => x,
                None => return None,
            };
            let base_text = get_text(app.ctrls.migrate_base);
            let base_trim = base_text.trim().trim_matches('"');
            let mut selected = Vec::with_capacity(KNOWN_FOLDERS.len());
            let mut lines = Vec::new();
            for (i, def) in KNOWN_FOLDERS.iter().enumerate() {
                let h = app
                    .ctrls
                    .migrate_checks
                    .get(i)
                    .copied()
                    .unwrap_or(null_mut());
                let checked = !h.is_null() && SendMessageW(h, BM_GETCHECK, 0, 0) != 0;
                selected.push(checked);
                if checked {
                    let cur = known_folder_path(def)
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "(无法读取)".to_string());
                    let dst = Path::new(base_trim).join(def.dir_name);
                    lines.push(format!("{}：{} -> {}", def.label, cur, dst.display()));
                }
            }
            Some((base_text, selected, lines))
        }) else {
            return;
        };
        if !selected.iter().any(|&b| b) {
            msg_box(
                hwnd,
                "请至少勾选一个要迁移的文件夹。",
                "提示",
                MB_ICONINFORMATION,
            );
            return;
        }
        let base_trim = base_text.trim().trim_matches('"');
        if base_trim.is_empty() || !Path::new(base_trim).is_absolute() {
            msg_box(
                hwnd,
                "请填写绝对路径形式的目标根目录（例如 D:\\Users\\<用户名>）。",
                "提示",
                MB_ICONINFORMATION,
            );
            return;
        }
        let base_path = PathBuf::from(base_trim);
        let sys_root = PathBuf::from(system_drive_root());
        if path_is_same_or_inside(&base_path, &sys_root) || same_volume(&base_path, &sys_root) {
            msg_box(
                hwnd,
                &format!(
                    "目标根目录位于系统盘（{}），无法释放系统盘空间，且跨卷空间预检不会触发。\n请选择非系统盘上的独立目录。",
                    sys_root.display()
                ),
                "提示",
                MB_ICONINFORMATION,
            );
            return;
        }
        let answer = msg_box(
            hwnd,
            &format!(
                "将把以下个人文件夹迁移到目标磁盘：\n\n{}\n\n注意：\n1. 将移动文件并修改当前用户的 Windows 已知文件夹位置；\n2. 操作前请关闭占用这些文件夹的程序并备份重要数据；\n3. AppData 不迁移；OneDrive 托管的文件夹会被自动跳过；\n4. 目标目录已有数据且源目录为空时会直接重新关联（可用于 WIM 重装后恢复）。\n\n确定继续？",
                plan.join("\n")
            ),
            "确认迁移个人文件夹",
            MB_YESNO | MB_ICONWARNING,
        );
        if answer != IDYES {
            return;
        }
        if !begin_task(hwnd, TaskKind::MigrateFolders) {
            return;
        }
        append_log("=== 开始迁移个人文件夹（后台执行）===");
        spawn_task(hwnd, TaskKind::MigrateFolders, move |log| {
            let mut logger = |s: &str| log(s);
            // 工作线程初始化 COM（COINIT_APARTMENTTHREADED = 0x2，STA），
            // 保证 Known Folder API 行为与 UI 线程一致
            let hr = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED);
            let res = migrate_personal_folders(&selected, &base_path, &mut logger);
            if hr >= 0 {
                CoUninitialize();
            }
            match res {
                Ok((ok, skipped)) => Ok(TaskOutput::MigrateFolders { ok, skipped }),
                Err(e) => Err(e),
            }
        });
    }
}

/// 收集瘦身标签当前勾选的规则（长度与 SLIM_RULES 一致）
pub(crate) fn collect_slim_selection() -> Vec<bool> {
    with_app_ref(|a| {
        let app = match a {
            Some(x) => x,
            None => return Vec::new(),
        };
        SLIM_RULES
            .iter()
            .enumerate()
            .map(|(i, _)| {
                let h = app.ctrls.slim_checks.get(i).copied().unwrap_or(null_mut());
                !h.is_null() && unsafe { SendMessageW(h, BM_GETCHECK, 0, 0) != 0 }
            })
            .collect()
    })
}

pub(crate) fn on_scan_slim() {
    let hwnd = main_hwnd();
    let selected = collect_slim_selection();
    if !begin_task(hwnd, TaskKind::ScanSlim) {
        return;
    }
    append_log("开始扫描可清理项（仅统计，不删除）...");
    spawn_task(hwnd, TaskKind::ScanSlim, move |log| {
        let stats = scan_slim(&selected)?;
        for s in &stats {
            if s.note.is_empty() {
                log(&format!(
                    "  {}: 约 {}（{} 个文件）",
                    s.label,
                    format_bytes(s.bytes),
                    s.files
                ));
            } else {
                log(&format!(
                    "  {}: {}（{}）",
                    s.label,
                    s.note,
                    format_bytes(s.bytes)
                ));
            }
        }
        Ok(TaskOutput::ScanSlim(stats, selected))
    });
}

/// 以已经确认对应当前勾选的扫描结果展示清理确认框，确认后启动后台清理
pub(crate) fn confirm_clean_slim_with_stats(hwnd: HWND, selected: &[bool], stats: &[SlimItemStat]) {
    let picked: Vec<usize> = selected
        .iter()
        .enumerate()
        .filter(|(_, v)| **v)
        .map(|(i, _)| i)
        .collect();
    let admin = is_admin();
    let mut lines = Vec::new();
    let mut total_bytes = 0u64;
    let mut skipped_admin = 0usize;
    for &i in &picked {
        let rule = &SLIM_RULES[i];
        let s = stats.iter().find(|s| s.label == rule.label);
        if rule.needs_admin && !admin {
            skipped_admin += 1;
            lines.push(format!("[需管理员，将跳过] {}", rule.label));
            continue;
        }
        match s {
            Some(s) => {
                total_bytes = total_bytes.saturating_add(s.bytes);
                lines.push(format!(
                    "{}: 约 {}（{} 个文件）",
                    rule.label,
                    format_bytes(s.bytes),
                    s.files
                ));
            }
            None => lines.push(format!("{}: （未扫描）", rule.label)),
        }
    }
    let mut body = format!(
        "将清理以下内容，预计释放 {}：\n\n{}\n\n警告：回收站清空与下载文件夹删除不可恢复！\n请确认目标文件不再需要。",
        format_bytes(total_bytes),
        lines.join("\n")
    );
    if skipped_admin > 0 {
        body.push_str(&format!(
            "\n\n当前非管理员身份运行，{} 项系统级规则将被跳过。",
            skipped_admin
        ));
    }
    if picked.iter().any(|&i| {
        matches!(
            SLIM_RULES[i].id,
            SlimRuleId::BrowserCache | SlimRuleId::InetCache | SlimRuleId::ExplorerCache
        )
    }) {
        body.push_str("\n\n建议先关闭浏览器与资源管理器窗口，避免缓存文件被占用或首次重建峰值。");
    }
    if picked
        .iter()
        .any(|&i| SLIM_RULES[i].id == SlimRuleId::UpdateCache)
    {
        body.push_str("\n\n注意：Windows 更新下载缓存为直接删除的非官方流程，可能中断正在进行的更新；推荐改用「设置→系统→存储→清理建议」或 DISM /StartComponentCleanup。");
    }
    let answer = msg_box(hwnd, &body, "确认清理", MB_YESNO | MB_ICONWARNING);
    if answer != IDYES {
        return;
    }
    if !begin_task(hwnd, TaskKind::CleanSlim) {
        return;
    }
    append_log("=== 开始清理（后台执行）===");
    let selected = selected.to_vec();
    spawn_task(hwnd, TaskKind::CleanSlim, move |log| {
        let mut logger = |s: &str| log(s);
        let result = clean_slim(&selected, &mut logger)?;
        Ok(TaskOutput::CleanSlim(result))
    });
}

pub(crate) fn on_clean_slim() {
    let hwnd = main_hwnd();
    let selected = collect_slim_selection();
    if !selected.iter().any(|&b| b) {
        msg_box(
            hwnd,
            "请至少勾选一项要清理的内容。",
            "提示",
            MB_ICONINFORMATION,
        );
        return;
    }
    // 仅当扫描结果与当前勾选严格一致时才复用预估；否则后台重扫，避免 UI 线程同步阻塞与过时预估
    let cached = with_app_ref(|a| {
        a.and_then(|x| {
            if !x.slim_stats.is_empty() && x.slim_stats_selection == selected {
                Some(x.slim_stats.clone())
            } else {
                None
            }
        })
    });
    if let Some(stats) = cached {
        confirm_clean_slim_with_stats(hwnd, &selected, &stats);
        return;
    }
    if !begin_task(hwnd, TaskKind::ScanSlim) {
        return;
    }
    set_pending_clean_confirm(true);
    append_log("清理预估不存在或勾选已变更，正在后台重新扫描后再确认...");
    spawn_task(hwnd, TaskKind::ScanSlim, move |_log| {
        let stats = scan_slim(&selected)?;
        Ok(TaskOutput::ScanSlim(stats, selected))
    });
}

/// 切换标签页并同步各面板与日志区的可见性
pub(crate) fn set_active_tab(tab: u8) {
    let panels = with_app(|a| match a {
        Some(x) => {
            x.active_tab = tab;
            Some((
                x.ctrls.main_panel.clone(),
                x.ctrls.path_panel.clone(),
                x.ctrls.migrate_panel.clone(),
                x.ctrls.slim_panel.clone(),
                x.ctrls.log_group,
                x.ctrls.log,
            ))
        }
        None => None,
    });
    let Some((main_panel, path_panel, migrate_panel, slim_panel, log_group, log)) = panels else {
        return;
    };
    unsafe {
        let show_main = tab == 0;
        let show_path = tab == 1;
        let show_migrate = tab == 2;
        let show_slim = tab == 3;
        for &h in &main_panel {
            ShowWindow(h, if show_main { SW_SHOW } else { SW_HIDE });
        }
        for &h in &path_panel {
            ShowWindow(h, if show_path { SW_SHOW } else { SW_HIDE });
        }
        for &h in &migrate_panel {
            ShowWindow(h, if show_migrate { SW_SHOW } else { SW_HIDE });
        }
        for &h in &slim_panel {
            ShowWindow(h, if show_slim { SW_SHOW } else { SW_HIDE });
        }
        // 日志区在“备份与恢复”“个人文件夹迁移”“系统盘安全瘦身”标签显示；PATH 标签下被列表占用
        for h in [log_group, log] {
            if !h.is_null() {
                ShowWindow(h, if show_path { SW_HIDE } else { SW_SHOW });
            }
        }
    }
}

pub(crate) fn load_paths() {
    let hwnd = main_hwnd();
    if !begin_task(hwnd, TaskKind::ScanPaths) {
        return;
    }
    append_log("开始扫描用户/系统 PATH 及其他环境变量路径 ...");
    spawn_task(hwnd, TaskKind::ScanPaths, |log| {
        let mut entries = match scan_paths() {
            Ok(v) => v,
            Err(e) => {
                log(&format!("扫描 PATH 失败: {}", e));
                Vec::new()
            }
        };
        let env_entries = match scan_env_paths() {
            Ok(v) => v,
            Err(e) => {
                log(&format!("扫描其他环境变量路径失败: {}", e));
                Vec::new()
            }
        };
        entries.extend(env_entries);
        Ok(TaskOutput::ScanPaths(entries))
    });
}

pub(crate) fn on_backup() {
    let hwnd = main_hwnd();
    let Some((root, sel)) =
        with_app_ref(|a| a.map(|x| (get_text(x.ctrls.bk_root), x.bk_sel.clone())))
    else {
        return;
    };
    if !sel.layout && !sel.current_user && !sel.all_users && !sel.environment {
        msg_box(
            hwnd,
            "请至少勾选一项要备份的内容。",
            "提示",
            MB_ICONINFORMATION,
        );
        return;
    }
    if root.trim().is_empty() {
        msg_box(hwnd, "请指定备份根目录。", "提示", MB_ICONINFORMATION);
        return;
    }
    if !begin_task(hwnd, TaskKind::Backup) {
        return;
    }
    append_log("=== 开始备份（后台执行）===");
    spawn_task(hwnd, TaskKind::Backup, move |log| {
        let mut logger = |s: &str| log(s);
        do_backup(Path::new(root.trim()), &sel, &mut logger).map(TaskOutput::Backup)
    });
}

pub(crate) fn on_restore() {
    let hwnd = main_hwnd();
    let Some((dir, sel, apply_pins)) =
        with_app_ref(|a| a.map(|x| (get_text(x.ctrls.rs_dir), x.rs_sel.clone(), x.apply_pins)))
    else {
        return;
    };
    if !sel.layout && !sel.current_user && !sel.all_users && !sel.environment {
        msg_box(
            hwnd,
            "请至少勾选一项要恢复的内容。",
            "提示",
            MB_ICONINFORMATION,
        );
        return;
    }
    if dir.trim().is_empty() || !Path::new(dir.trim()).is_dir() {
        msg_box(hwnd, "请指定有效的备份目录。", "提示", MB_ICONINFORMATION);
        return;
    }
    let mut tip = String::new();
    if !is_admin() && (sel.all_users || sel.environment) {
        tip.push_str("\n\n注意：恢复「所有用户程序菜单」或「系统环境变量」需要管理员权限，当前非管理员身份，部分操作可能失败。");
    }
    if let Some(note) = compatibility_note(Path::new(dir.trim())) {
        tip.push_str("\n\n");
        tip.push_str(&note);
    }
    if apply_pins && sel.layout && os_family() == "Win11" && is_cross_version(Path::new(dir.trim()))
    {
        tip.push_str("\n\n已勾选自动应用：将写入当前用户的 LayoutModification.json；若安全快照成功采集到现有布局，还会移除旧 start2.bin 并清理 CloudStore 缓存，使开始菜单按备份中的固定项重建（旧布局可在 _before_restore_* 目录找回）。");
    }
    let answer = msg_box(
        hwnd,
        &format!(
            "确定从以下目录恢复所选内容？\n{}{}\n\n恢复前会自动生成安全快照；若快照失败，将记录警告并跳过清理目标机旧布局键。",
            dir.trim(),
            tip
        ),
        "确认恢复",
        MB_YESNO | MB_ICONWARNING,
    );
    if answer != IDYES {
        return;
    }
    if !begin_task(hwnd, TaskKind::Restore) {
        return;
    }
    append_log("=== 开始恢复（后台执行）===");
    spawn_task(hwnd, TaskKind::Restore, move |log| {
        let mut logger = |s: &str| log(s);
        do_restore(Path::new(dir.trim()), &sel, apply_pins, &mut logger)
            .map(|()| TaskOutput::Restore)
    });
}

pub(crate) fn on_delete_paths() {
    // 先取出控件句柄与路径快照并释放借用，避免后续 append_log 与借用重叠
    let Some((confirm_hwnd, list)) =
        with_app_ref(|a| a.map(|x| (x.ctrls.path_confirm, x.ctrls.path_list)))
    else {
        return;
    };
    let count = unsafe {
        if SendMessageW(confirm_hwnd, BM_GETCHECK, 0, 0) == 0 {
            msg_box(
                main_hwnd(),
                "请先勾选确认框，再执行删除。",
                "提示",
                MB_ICONINFORMATION,
            );
            return;
        }
        SendMessageW(list, LVM_GETITEMCOUNT, 0, 0) as usize
    };
    let path_entries = match with_app_ref(|a| a.map(|x| x.path_entries.clone())) {
        Some(v) => v,
        None => return,
    };
    unsafe {
        let mut user_targets = Vec::new();
        let mut machine_targets = Vec::new();
        let mut picked = 0usize;
        let mut skipped_non_path = 0usize;
        for i in 0..count {
            let state =
                SendMessageW(list, LVM_GETITEMSTATE, i, LVIS_STATEIMAGEMASK as LPARAM) as u32;
            let checked = (state >> 12) == 2;
            if !checked {
                continue;
            }
            let idx = path_entry_index_for_row(list, i).unwrap_or(i);
            if let Some(entry) = path_entries.get(idx) {
                if entry.kind != PathEntryKind::PathItem {
                    skipped_non_path += 1;
                    continue; // 其他环境变量仅验证，不在此处删除
                }
                if !entry.readable || entry.exists {
                    continue; // 只删除实际存在的 PATH 中不存在的项；读取失败占位行不可删
                }
                if entry.scope == Scope::User {
                    user_targets.push(entry.raw.clone());
                } else {
                    machine_targets.push(entry.raw.clone());
                }
                picked += 1;
            }
        }
        if picked == 0 {
            let text = if skipped_non_path > 0 {
                "选中的其他环境变量条目仅作验证提示，不在此处删除；请只勾选不存在的 PATH 条目。"
            } else {
                "没有选中的无效 PATH 条目。"
            };
            msg_box(main_hwnd(), text, "提示", MB_ICONINFORMATION);
            return;
        }
        let lines: Vec<String> = user_targets
            .iter()
            .map(|s| format!("[用户] {}", s))
            .chain(machine_targets.iter().map(|s| format!("[系统] {}", s)))
            .collect();
        let answer = msg_box(
            main_hwnd(),
            &format!(
                "将从注册表中删除以下 {} 条不存在的 PATH 项？\n\n{}\n\n删除前会自动备份当前环境变量。",
                picked,
                lines.join("\n")
            ),
            "确认删除 PATH",
            MB_YESNO | MB_ICONWARNING,
        );
        if answer != IDYES {
            return;
        }
        if !begin_task(main_hwnd(), TaskKind::DeletePaths) {
            return;
        }
        append_log("=== 开始清理无效 PATH（后台执行）===");
        spawn_task(main_hwnd(), TaskKind::DeletePaths, move |log| {
            let mut total = 0usize;
            let mut failures = Vec::new();
            if !user_targets.is_empty() {
                match remove_path_items(Scope::User, &user_targets, &mut |s: &str| log(s)) {
                    Ok(n) => total += n,
                    Err(e) => {
                        log(&format!("用户 PATH 处理失败: {}", e));
                        failures.push(format!("用户 PATH: {}", e));
                    }
                }
            }
            if !machine_targets.is_empty() {
                match remove_path_items(Scope::Machine, &machine_targets, &mut |s: &str| log(s)) {
                    Ok(n) => total += n,
                    Err(e) => {
                        log(&format!("系统 PATH 处理失败: {}", e));
                        failures.push(format!("系统 PATH: {}", e));
                    }
                }
            }
            broadcast_environment_change();
            Ok(TaskOutput::DeletePaths {
                total,
                picked,
                failures,
            })
        });
    }
}

pub(crate) const EN_CHANGE: u32 = 0x0300;
pub(crate) const BM_GETCHECK: u32 = 0x00F0;
pub(crate) const BM_SETCHECK: u32 = 0x00F1;

/// 处理关闭请求：忙碌时仅置延迟退出标志，由 WM_APP_DONE 在工作线程结束后安全销毁窗口
pub(crate) fn request_close(hwnd: HWND) -> bool {
    let busy = with_app_ref(|a| a.map(|x| x.busy).unwrap_or(false));
    if busy {
        if close_prompt_open() {
            // 确认框已打开：模态循环期间同步派发的 WM_CLOSE 直接忽略，避免嵌套弹框
            return true;
        }
        set_close_prompt_open(true);
        let answer = msg_box(
            hwnd,
            "后台任务正在执行。为避免中断备份或恢复，将在当前任务完成后自动退出。确定等待并退出？",
            "任务进行中",
            MB_YESNO | MB_ICONWARNING,
        );
        set_close_prompt_open(false);
        if answer != IDYES {
            // 用户改选“否”时撤销之前的延迟退出请求，任务完成后不再自动退出
            set_close_after_task(false);
            return false;
        }
        set_close_after_task(true);
        append_log("已收到退出请求，将在当前后台任务完成后安全退出。");
        return true;
    }
    set_close_after_task(false);
    unsafe { DestroyWindow(hwnd) };
    true
}

pub(crate) unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // wnd_proc 是 extern "system" 回调，panic 跨 FFI 会直接终止进程；
    // 所有消息分发均在 catch_unwind 内执行，异常时退回默认处理。
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wnd_proc_inner(hwnd, msg, wparam, lparam)
    })) {
        Ok(r) => r,
        Err(_) => {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                append_log("警告：窗口消息处理发生内部异常，已隔离以避免进程崩溃。");
            }));
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

pub(crate) fn wnd_proc_inner(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // 消息分发集中在 unsafe fn 中：各分支的 FFI 调用无需逐点包 unsafe 块；
    // panic 隔离由 wnd_proc 外层的 catch_unwind 负责
    unsafe { wnd_proc_dispatch(hwnd, msg, wparam, lparam) }
}

/// 集中的消息分发 unsafe 上下文：本函数内允许裸调用 FFI（allow unsafe_op_in_unsafe_fn）。
/// 安全前提与 wnd_proc 相同：句柄来自系统回调，状态经 thread_local 限定在 UI 线程
#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn wnd_proc_dispatch(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_GETMINMAXINFO => {
            // 限制最小跟踪尺寸为设计基准（按当前 DPI 缩放），防止窗口缩小后文字溢出重叠
            let dpi = window_dpi(hwnd);
            let scale = dpi as f32 / 96.0;
            let (ow, oh) = window_outer_size(
                (WIN_W as f32 * scale).round() as i32,
                (WIN_H as f32 * scale).round() as i32,
                0x00CF_0000,
                0,
            );
            let sw = GetSystemMetrics(0);
            let sh = GetSystemMetrics(1);
            let mmi = lparam as *mut MINMAXINFO;
            if !mmi.is_null() {
                (*mmi).ptMinTrackSize = POINT {
                    x: ow.min(sw),
                    y: oh.min(sh),
                };
            }
            0
        }
        WM_SIZE => {
            layout_controls(hwnd);
            0
        }
        WM_DPICHANGED => {
            // Per-Monitor V2：跨 DPI 显示器拖动时按系统建议矩形缩放窗口
            //（触发 WM_SIZE -> layout_controls 等比重排），并按新 DPI 重建字体
            let new_dpi = ((wparam as u32) & 0xFFFF).max(96);
            let rect = lparam as *const RECT;
            if !rect.is_null() {
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    (*rect).left,
                    (*rect).top,
                    (*rect).right - (*rect).left,
                    (*rect).bottom - (*rect).top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
            rebuild_gui_font(new_dpi);
            0
        }
        WM_APP_LOG => {
            if lparam == 0 {
                return 0;
            }
            let line = Box::from_raw(lparam as *mut c_void as *mut String);
            append_log(&line);
            0
        }
        WM_APP_DONE => {
            if lparam == 0 {
                return 0;
            }
            let TaskResult { kind, output } =
                *Box::from_raw(lparam as *mut c_void as *mut TaskResult);
            end_task();
            match kind {
                TaskKind::Backup => match output {
                    Ok(TaskOutput::Backup(dir)) => {
                        let _ = msg_box(
                            hwnd,
                            &format!("备份已完成：\n{}", dir.display()),
                            "完成",
                            MB_ICONINFORMATION,
                        );
                    }
                    Err(e) => {
                        let _ = msg_box(hwnd, &format!("备份失败：\n{}", e), "错误", MB_ICONERROR);
                    }
                    _ => {}
                },
                TaskKind::Restore => match output {
                    Ok(TaskOutput::Restore) => {
                        let _ = msg_box(
                            hwnd,
                            "恢复已完成，详情见操作日志。",
                            "完成",
                            MB_ICONINFORMATION,
                        );
                    }
                    Err(e) => {
                        let _ = msg_box(hwnd, &format!("恢复失败：\n{}", e), "错误", MB_ICONERROR);
                    }
                    _ => {}
                },
                TaskKind::ScanPaths => match output {
                    Ok(TaskOutput::ScanPaths(entries)) => {
                        with_app(|a| {
                            if let Some(app) = a {
                                app.path_entries = entries.clone();
                            }
                        });
                        refresh_path_list();
                        append_log(&path_scan_summary(&entries));
                    }
                    Err(e) => append_log(&format!("扫描失败: {}", e)),
                    _ => {}
                },
                TaskKind::DeletePaths => {
                    let confirm = with_app_ref(|a| a.map(|x| x.ctrls.path_confirm));
                    if let Some(confirm) = confirm {
                        SendMessageW(confirm, BM_SETCHECK, 0, 0);
                    }
                    match output {
                        Ok(TaskOutput::DeletePaths {
                            total,
                            picked,
                            failures,
                        }) => {
                            append_log(&format!(
                                "清理结束，共删除 {} 项。请重启需要读取环境变量的程序。",
                                total
                            ));
                            let detail = if failures.is_empty() {
                                format!(
                                    "已删除 {} 条无效 PATH 项。\n环境变量已自动备份，修改后请重启相关程序或注销生效。",
                                    total
                                )
                            } else {
                                format!(
                                    "已删除 {} / {} 条无效 PATH 项；以下操作失败：\n{}\n\n系统级修改需以管理员身份运行。",
                                    total,
                                    picked,
                                    failures.join("\n")
                                )
                            };
                            let _ = msg_box(hwnd, &detail, "完成", MB_ICONINFORMATION);
                            // 延迟退出时不派生新工作线程，避免向即将销毁的窗口投递消息
                            if !close_after_task() {
                                load_paths();
                            }
                        }
                        Err(e) => {
                            let _ =
                                msg_box(hwnd, &format!("清理失败：\n{}", e), "错误", MB_ICONERROR);
                        }
                        _ => {}
                    }
                }
                TaskKind::ScanSlim => match output {
                    Ok(TaskOutput::ScanSlim(stats, selection)) => {
                        with_app(|a| {
                            if let Some(app) = a {
                                app.slim_stats = stats.clone();
                                app.slim_stats_selection = selection.clone();
                            }
                        });
                        let pending = take_pending_clean_confirm();
                        let summary = scan_slim_summary(&stats);
                        let summary_hwnd = with_app_ref(|a| a.map(|x| x.ctrls.slim_summary));
                        if let Some(summary_hwnd) = summary_hwnd {
                            set_text(summary_hwnd, &summary);
                        }
                        append_log(&summary);
                        if pending && !close_after_task() {
                            confirm_clean_slim_with_stats(hwnd, &selection, &stats);
                        }
                    }
                    Err(e) => {
                        let _ = take_pending_clean_confirm();
                        append_log(&format!("扫描失败: {}", e));
                    }
                    _ => {
                        let _ = take_pending_clean_confirm();
                    }
                },
                TaskKind::CleanSlim => match output {
                    Ok(TaskOutput::CleanSlim(r)) => {
                        // 清理后文件已变化，旧预估立即失效
                        with_app(|a| {
                            if let Some(app) = a {
                                app.slim_stats.clear();
                                app.slim_stats_selection.clear();
                            }
                        });
                        let summary_hwnd =
                            with_app_ref(|a| a.map(|x| x.ctrls.slim_summary)).unwrap_or(null_mut());
                        set_text(summary_hwnd, "清理已完成，请重新扫描以获取最新预估。");
                        append_log(&format!(
                            "清理结束：删除 {} 个文件、{} 个目录，释放 {}；失败 {} 项。",
                            r.files,
                            r.dirs,
                            format_bytes(r.bytes),
                            r.errors
                        ));
                        let _ = msg_box(
                            hwnd,
                            &format!(
                                "清理完成。\n\n已删除文件：{}\n已删除空目录：{}\n释放空间：{}\n失败/被占用跳过：{}\n\n详情见操作日志。",
                                r.files,
                                r.dirs,
                                format_bytes(r.bytes),
                                r.errors
                            ),
                            "完成",
                            MB_ICONINFORMATION,
                        );
                    }
                    Err(e) => {
                        let _ = msg_box(hwnd, &format!("清理失败：\n{}", e), "错误", MB_ICONERROR);
                    }
                    _ => {}
                },
                TaskKind::MigrateFolders => match output {
                    Ok(TaskOutput::MigrateFolders { ok, skipped }) => {
                        append_log(&format!(
                            "个人文件夹迁移处理结束：成功 {} 个，跳过/失败 {} 个。",
                            ok, skipped
                        ));
                        refresh_migrate_summary();
                        append_known_folder_paths_log();
                        let _ = msg_box(
                            hwnd,
                            &format!(
                                "个人文件夹迁移处理结束：成功 {} 个，跳过/失败 {} 个。\n详情见操作日志；建议注销或重启资源管理器。",
                                ok, skipped
                            ),
                            "完成",
                            MB_ICONINFORMATION,
                        );
                    }
                    Err(e) => {
                        let _ = msg_box(hwnd, &format!("迁移失败：\n{}", e), "错误", MB_ICONERROR);
                    }
                    _ => {}
                },
            }
            // 忙碌期间的关闭请求延迟到此处：工作线程已结束，写回与队列清空后才销毁窗口
            if close_after_task() {
                set_close_after_task(false);
                DestroyWindow(hwnd);
            }
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as u16;
            let notify = ((wparam >> 16) & 0xFFFF) as u32;
            if id == ID_RS_DIR && notify == EN_CHANGE {
                refresh_compat();
                return 0;
            }
            if id == ID_MIG_BASE && notify == EN_CHANGE {
                refresh_migrate_summary();
                return 0;
            }
            match id {
                ID_TAB_MAIN | ID_TAB_PATH | ID_TAB_MIGRATE | ID_TAB_SLIM => {
                    let tab = match id {
                        ID_TAB_MAIN => 0,
                        ID_TAB_PATH => 1,
                        ID_TAB_MIGRATE => 2,
                        _ => 3,
                    };
                    set_active_tab(tab);
                    if tab == 1 {
                        load_paths();
                    } else if tab == 2 {
                        refresh_migrate_summary();
                    } else if tab == 3 {
                        // 首次进入瘦身标签时若尚未扫描过则自动扫描一次
                        let need_scan =
                            with_app_ref(|a| a.map(|x| x.slim_stats.is_empty()).unwrap_or(false));
                        if need_scan {
                            on_scan_slim();
                        }
                    }
                }
                ID_ADMIN => {
                    if is_admin() {
                        msg_box(
                            hwnd,
                            "当前进程已具有管理员权限，无需重启。",
                            "提示",
                            MB_ICONINFORMATION,
                        );
                    } else {
                        match run_as_admin() {
                            Ok(()) => {
                                // 新管理员实例已启动，退出当前非管理员实例，
                                // 避免双实例并发操作注册表/迁移日志；
                                // 忙碌时走延迟退出，任务完成后安全关闭
                                request_close(hwnd);
                            }
                            Err(e) => {
                                msg_box(
                                    hwnd,
                                    &format!("无法以管理员身份启动：{}", e),
                                    "错误",
                                    MB_ICONERROR,
                                );
                            }
                        }
                    }
                }
                ID_BK_LAYOUT | ID_BK_CURRENT | ID_BK_ALL | ID_BK_ENV => {
                    // WM_COMMAND: wParam 低 16 位为控件 ID，lParam 才是控件句柄
                    if lparam != 0 {
                        let v = SendMessageW(lparam as HWND, BM_GETCHECK, 0, 0) != 0;
                        with_app(|a| {
                            if let Some(app) = a {
                                match id {
                                    ID_BK_LAYOUT => app.bk_sel.layout = v,
                                    ID_BK_CURRENT => app.bk_sel.current_user = v,
                                    ID_BK_ALL => app.bk_sel.all_users = v,
                                    ID_BK_ENV => app.bk_sel.environment = v,
                                    _ => {}
                                }
                            }
                        });
                    }
                }
                ID_RS_LAYOUT | ID_RS_CURRENT | ID_RS_ALL | ID_RS_ENV => {
                    if lparam != 0 {
                        let v = SendMessageW(lparam as HWND, BM_GETCHECK, 0, 0) != 0;
                        with_app(|a| {
                            if let Some(app) = a {
                                match id {
                                    ID_RS_LAYOUT => app.rs_sel.layout = v,
                                    ID_RS_CURRENT => app.rs_sel.current_user = v,
                                    ID_RS_ALL => app.rs_sel.all_users = v,
                                    ID_RS_ENV => app.rs_sel.environment = v,
                                    _ => {}
                                }
                            }
                        });
                    }
                }
                ID_RS_APPLY_PINS => {
                    if lparam != 0 {
                        let v = SendMessageW(lparam as HWND, BM_GETCHECK, 0, 0) != 0;
                        with_app(|a| {
                            if let Some(app) = a {
                                app.apply_pins = v;
                            }
                        });
                        refresh_compat();
                    }
                }
                ID_BK_BROWSE => {
                    if let Some(p) = browse_folder(hwnd, "选择备份根目录") {
                        if let Some(h) = with_app_ref(|a| a.map(|x| x.ctrls.bk_root)) {
                            set_text(h, &p);
                        }
                    }
                }
                ID_RS_BROWSE => {
                    if let Some(p) = browse_folder(hwnd, "选择已有备份目录") {
                        if let Some(h) = with_app_ref(|a| a.map(|x| x.ctrls.rs_dir)) {
                            set_text(h, &p);
                        }
                        refresh_compat();
                    }
                }
                ID_BK_RUN => on_backup(),
                ID_RS_RUN => on_restore(),
                ID_PATH_SCAN => load_paths(),
                ID_PATH_SELECT_INVALID => select_invalid_paths(),
                ID_PATH_DELETE => on_delete_paths(),
                ID_MIG_BROWSE => {
                    if let Some(p) = browse_folder(hwnd, "选择个人文件夹迁移的目标根目录")
                    {
                        if let Some(h) = with_app_ref(|a| a.map(|x| x.ctrls.migrate_base)) {
                            set_text(h, &p);
                        }
                        refresh_migrate_summary();
                    }
                }
                ID_MIG_RUN => on_migrate_folders(),
                ID_SLIM_SCAN => on_scan_slim(),
                ID_SLIM_RUN => on_clean_slim(),
                _ => {}
            }
            0
        }
        WM_NOTIFY => {
            let nm = lparam as *const NMHDR;
            if !nm.is_null() {
                let hdr = &*nm;
                let is_path_list = with_app_ref(|a| {
                    a.map(|x| hdr.hwndFrom == x.ctrls.path_list)
                        .unwrap_or(false)
                });
                if is_path_list && hdr.code == NM_CUSTOMDRAW {
                    let cd = lparam as *mut NMLVCUSTOMDRAW;
                    if cd.is_null() {
                        return DefWindowProcW(hwnd, msg, wparam, lparam);
                    }
                    match (*cd).dwDrawStage {
                        CDDS_PREPAINT => return CDRF_NOTIFYITEMDRAW as LRESULT,
                        CDDS_ITEMPREPAINT => {
                            let row = (*cd).dwItemSpec;
                            let idx = path_entry_index_for_row(hdr.hwndFrom, row).unwrap_or(row);
                            let invalid = with_app_ref(|a| {
                                a.and_then(|x| x.path_entries.get(idx))
                                    .map(|e| !e.readable || !e.exists)
                                    .unwrap_or(false)
                            });
                            if invalid {
                                // COLORREF = R | G<<8 | B<<16：红字 + 浅红底
                                (*cd).clrText = 0x001E_1EC8; // RGB(200, 30, 30)
                                (*cd).clrTextBk = 0x00EB_EBFF; // RGB(255, 235, 235)
                                return CDRF_NEWFONT as LRESULT;
                            }
                            return CDRF_DODEFAULT as LRESULT;
                        }
                        _ => {}
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            request_close(hwnd);
            0
        }
        WM_DESTROY => {
            let font = gui_font();
            if !font.is_null() {
                DeleteObject(font);
                set_gui_font(null_mut());
            }
            // 清空主窗口句柄：销毁后拒绝在失效窗口上派生新任务（begin_task 校验）
            set_main_hwnd(null_mut());
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 按指定 DPI 创建界面字体（微软雅黑，随 DPI 缩放）
pub(crate) fn make_gui_font(dpi: u32) -> HFONT {
    let font_px = ((15 * dpi + 48) / 96).max(1) as i32;
    let face = wide("Microsoft YaHei");
    unsafe {
        CreateFontW(
            -font_px,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH,
            face.as_ptr(),
        )
    }
}

/// 跨 DPI 显示器移动窗口后重建字体，并广播 WM_SETFONT 到全部子控件（修复 P2-16）
pub(crate) fn rebuild_gui_font(dpi: u32) {
    let font = make_gui_font(dpi.max(96));
    let old = gui_font();
    set_gui_font(font);
    if !old.is_null() {
        unsafe { DeleteObject(old) };
    }
    // layout_rects 登记了全部子控件（含 ListView），逐一广播新字体
    let hosts = with_app_ref(|a| a.map(|x| x.ctrls.layout_rects.clone()).unwrap_or_default());
    for (h, _) in &hosts {
        unsafe { SendMessageW(*h, WM_SETFONT, font as usize, 1) };
    }
}

pub(crate) fn build_ui(hwnd: HWND, hinst: HINSTANCE) -> AppState {
    UI_LAYOUT_RECS.with(|v| v.borrow_mut().clear());
    let dpi = window_dpi(hwnd);
    let font = make_gui_font(dpi);
    set_gui_font(font);

    let mut main_panel: Vec<HWND> = Vec::new();
    let mut path_panel: Vec<HWND> = Vec::new();
    let mut migrate_panel: Vec<HWND> = Vec::new();
    let mut slim_panel: Vec<HWND> = Vec::new();
    let mut add_main = |h: HWND| main_panel.push(h);
    let mut add_path = |h: HWND| path_panel.push(h);
    let mut add_migrate = |h: HWND| migrate_panel.push(h);
    let mut add_slim = |h: HWND| slim_panel.push(h);

    // 顶部导航
    make_control(
        hwnd,
        hinst,
        "BUTTON",
        "备份与恢复",
        0,
        12,
        12,
        120,
        32,
        ID_TAB_MAIN,
    );
    make_control(
        hwnd,
        hinst,
        "BUTTON",
        "PATH 验证",
        0,
        140,
        12,
        120,
        32,
        ID_TAB_PATH,
    );
    make_control(
        hwnd,
        hinst,
        "BUTTON",
        "个人文件夹迁移",
        0,
        272,
        12,
        140,
        32,
        ID_TAB_MIGRATE,
    );
    make_control(
        hwnd,
        hinst,
        "BUTTON",
        "系统盘瘦身",
        0,
        424,
        12,
        140,
        32,
        ID_TAB_SLIM,
    );
    let admin = is_admin();
    make_control(
        hwnd,
        hinst,
        "BUTTON",
        if admin {
            "管理员权限"
        } else {
            "以管理员身份重启"
        },
        if admin { WS_GROUP } else { 0 },
        WIN_W - 180,
        12,
        165,
        32,
        ID_ADMIN,
    );
    let status = make_control(
        hwnd,
        hinst,
        "STATIC",
        if admin {
            "管理员权限"
        } else {
            "普通权限（系统级需提权）"
        },
        SS_LEFT,
        576,
        18,
        210,
        22,
        0,
    );
    // ===== 面板一：备份与恢复 =====
    let grp_bk = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "保存备份",
        BS_GROUPBOX,
        12,
        54,
        466,
        344,
        0,
    );
    let bk_layout = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "开始菜单布局（Win10/Win11 磁贴与固定项）",
        BS_AUTOCHECKBOX,
        28,
        86,
        434,
        24,
        ID_BK_LAYOUT,
    );
    let bk_current = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "程序菜单 - 当前用户",
        BS_AUTOCHECKBOX,
        28,
        114,
        434,
        24,
        ID_BK_CURRENT,
    );
    let bk_all = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "程序菜单 - 所有用户 (ALL USERS)",
        BS_AUTOCHECKBOX,
        28,
        142,
        434,
        24,
        ID_BK_ALL,
    );
    let bk_env = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "环境变量（用户 + 系统）",
        BS_AUTOCHECKBOX,
        28,
        170,
        434,
        24,
        ID_BK_ENV,
    );
    let lb_bk_root = make_control(
        hwnd,
        hinst,
        "STATIC",
        "备份根目录（每次备份自动生成时间戳子目录）：",
        SS_LEFT,
        28,
        202,
        434,
        20,
        0,
    );
    let bk_root = make_control(
        hwnd,
        hinst,
        "EDIT",
        "",
        WS_BORDER | WS_TABSTOP,
        28,
        226,
        354,
        26,
        ID_BK_ROOT,
    );
    let bk_browse = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "浏览...",
        WS_TABSTOP,
        390,
        226,
        72,
        26,
        ID_BK_BROWSE,
    );
    let bk_run = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "保存备份",
        WS_TABSTOP,
        28,
        282,
        140,
        32,
        ID_BK_RUN,
    );
    set_text(bk_root, &default_backup_root());
    // 默认勾选与 AppState.bk_sel 的默认值保持一致，避免界面状态与内部状态不同步
    for h in [bk_layout, bk_current, bk_all, bk_env] {
        set_checked(h, true);
    }
    add_main(grp_bk);
    for h in [
        bk_layout, bk_current, bk_all, bk_env, lb_bk_root, bk_root, bk_browse, bk_run,
    ] {
        add_main(h);
    }

    let grp_rs = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "恢复备份",
        BS_GROUPBOX,
        490,
        54,
        478,
        344,
        0,
    );
    let rs_layout = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "开始菜单布局",
        BS_AUTOCHECKBOX,
        506,
        86,
        446,
        24,
        ID_RS_LAYOUT,
    );
    let rs_current = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "程序菜单 - 当前用户",
        BS_AUTOCHECKBOX,
        506,
        114,
        446,
        24,
        ID_RS_CURRENT,
    );
    let rs_all = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "程序菜单 - 所有用户 (ALL USERS)",
        BS_AUTOCHECKBOX,
        506,
        142,
        446,
        24,
        ID_RS_ALL,
    );
    let rs_env = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "环境变量（用户 + 系统）",
        BS_AUTOCHECKBOX,
        506,
        170,
        446,
        24,
        ID_RS_ENV,
    );
    let lb_rs_dir = make_control(
        hwnd,
        hinst,
        "STATIC",
        "选择备份目录：",
        SS_LEFT,
        506,
        202,
        446,
        20,
        0,
    );
    let rs_dir = make_control(
        hwnd,
        hinst,
        "EDIT",
        "",
        WS_BORDER | WS_TABSTOP,
        506,
        226,
        366,
        26,
        ID_RS_DIR,
    );
    let rs_browse = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "浏览...",
        WS_TABSTOP,
        880,
        226,
        72,
        26,
        ID_RS_BROWSE,
    );
    let rs_tip = make_control(
        hwnd,
        hinst,
        "STATIC",
        "合并覆盖恢复；恢复前自动生成安全快照。",
        SS_LEFT,
        506,
        256,
        446,
        20,
        0,
    );
    let rs_compat = make_control(hwnd, hinst, "STATIC", "", SS_LEFT, 506, 278, 446, 48, 0);
    let rs_apply_pins = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "跨代恢复时应用 Win11 固定项布局",
        BS_AUTOCHECKBOX,
        506,
        330,
        446,
        22,
        ID_RS_APPLY_PINS,
    );
    let rs_run = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "开始恢复",
        WS_TABSTOP,
        506,
        356,
        140,
        32,
        ID_RS_RUN,
    );
    for h in [rs_layout, rs_current, rs_all, rs_env] {
        set_checked(h, true);
    }
    add_main(grp_rs);
    for h in [
        rs_layout,
        rs_current,
        rs_all,
        rs_env,
        lb_rs_dir,
        rs_dir,
        rs_browse,
        rs_tip,
        rs_compat,
        rs_apply_pins,
        rs_run,
    ] {
        add_main(h);
    }

    let grp_log = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "操作日志",
        BS_GROUPBOX,
        12,
        408,
        956,
        268,
        0,
    );
    let log = make_control(
        hwnd,
        hinst,
        "EDIT",
        "",
        WS_BORDER | WS_VSCROLL | ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL,
        28,
        434,
        924,
        228,
        ID_LOG,
    );
    // 解除多行 EDIT 默认 32K 字符上限；注意 0 表示“恢复默认上限”而非“无上限”，
    // 需传最大允许值 0x7FFF_FFFE
    unsafe { SendMessageW(log, EM_SETLIMITTEXT, 0x7FFF_FFFEusize, 0) };
    // 日志区在切换标签时由 set_active_tab 统一控制，不加入 main_panel

    // ===== 面板三：个人文件夹迁移（C 盘 -> 非系统盘） =====
    let grp_mig = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "个人文件夹迁移（将个人文件夹移动到非系统盘并更新当前用户的 Windows 已知文件夹位置）",
        BS_GROUPBOX,
        12,
        54,
        956,
        346,
        0,
    );
    let mig_tip = make_control(
        hwnd,
        hinst,
        "STATIC",
        "把常用个人文件夹移动到非系统盘：实际搬移文件并更新当前用户的 Known Folder 位置；不迁移 AppData。已由 OneDrive 接管的目录自动跳过。",
        SS_LEFT,
        28,
        78,
        924,
        46,
        0,
    );
    let mut migrate_checks: Vec<HWND> = Vec::new();
    for (i, def) in KNOWN_FOLDERS.iter().enumerate() {
        let col = i % 2;
        let row = i / 2;
        let x = if col == 0 { 28 } else { 222 };
        let y = 132 + (row as i32) * 28;
        let h = make_control(
            hwnd,
            hinst,
            "BUTTON",
            def.label,
            BS_AUTOCHECKBOX | WS_TABSTOP,
            x,
            y,
            186,
            24,
            ID_MIG_CHECK_BASE + i as u16,
        );
        // 默认勾选常用的前 8 项（桌面~3D 对象），联系人/收藏夹默认不勾选
        set_checked(h, i < 8);
        migrate_checks.push(h);
    }
    let lb_mig_base = make_control(
        hwnd,
        hinst,
        "STATIC",
        "目标根目录（默认为第一个可用非系统盘的 \\Users\\<用户名>）：",
        SS_LEFT,
        420,
        128,
        532,
        20,
        0,
    );
    let migrate_base = make_control(
        hwnd,
        hinst,
        "EDIT",
        "",
        WS_BORDER | WS_TABSTOP,
        420,
        152,
        432,
        26,
        ID_MIG_BASE,
    );
    let migrate_browse = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "浏览...",
        WS_TABSTOP,
        858,
        152,
        94,
        26,
        ID_MIG_BROWSE,
    );
    let migrate_summary = make_control(hwnd, hinst, "STATIC", "", SS_LEFT, 420, 186, 532, 56, 0);
    let mig_note = make_control(
        hwnd,
        hinst,
        "STATIC",
        "WIM 重装后：目标已有数据且新用户目录为空时直接重新关联；源/目标均非空则跳过。迁移后请注销或重启资源管理器。",
        SS_LEFT,
        420,
        248,
        532,
        52,
        0,
    );
    let migrate_run = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "迁移 / 重新关联",
        WS_TABSTOP,
        420,
        308,
        150,
        34,
        ID_MIG_RUN,
    );
    let default_base = default_migrate_base();
    set_text(migrate_base, &default_base);
    set_text(migrate_summary, &migrate_summary_text(&default_base));
    add_migrate(grp_mig);
    add_migrate(mig_tip);
    for &h in &migrate_checks {
        add_migrate(h);
    }
    for h in [
        lb_mig_base,
        migrate_base,
        migrate_browse,
        migrate_summary,
        mig_note,
        migrate_run,
    ] {
        add_migrate(h);
    }

    // ===== 面板四：系统盘安全瘦身 =====
    let grp_slim = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "系统盘安全瘦身（仅删除临时/缓存等不影响系统稳定的文件，不动系统与程序文件）",
        BS_GROUPBOX,
        12,
        54,
        956,
        346,
        0,
    );
    let slim_tip = make_control(
        hwnd,
        hinst,
        "STATIC",
        "先扫描预览，再确认清理；被占用/受保护文件自动跳过。回收站与下载文件夹删除不可恢复，默认不勾选；Prefetch 默认不勾选（清理后首次启动变慢）。",
        SS_LEFT,
        28,
        78,
        924,
        46,
        0,
    );
    let mut slim_checks: Vec<HWND> = Vec::new();
    for (i, rule) in SLIM_RULES.iter().enumerate() {
        let col = i % 2;
        let row = i / 2;
        let x = if col == 0 { 28 } else { 222 };
        let y = 132 + (row as i32) * 28;
        let h = make_control(
            hwnd,
            hinst,
            "BUTTON",
            SLIM_CHECK_LABELS[i],
            BS_AUTOCHECKBOX | WS_TABSTOP,
            x,
            y,
            186,
            24,
            ID_SLIM_CHECK_BASE + i as u16,
        );
        set_checked(h, rule.default_on);
        slim_checks.push(h);
    }
    let slim_summary = make_control(
        hwnd,
        hinst,
        "STATIC",
        "尚未扫描。",
        SS_LEFT,
        420,
        132,
        532,
        96,
        0,
    );
    let slim_note = make_control(
        hwnd,
        hinst,
        "STATIC",
        "更新缓存直接删除（不停 wuauserv，占用文件自动跳过）；缩略图缓存会自动重建；扫描结果仅供预览，清理时以实际为准。",
        SS_LEFT,
        420,
        236,
        532,
        56,
        0,
    );
    let slim_scan = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "扫描可清理项",
        WS_TABSTOP,
        420,
        302,
        150,
        34,
        ID_SLIM_SCAN,
    );
    let slim_run = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "开始清理",
        WS_TABSTOP,
        586,
        302,
        150,
        34,
        ID_SLIM_RUN,
    );
    add_slim(grp_slim);
    add_slim(slim_tip);
    for &h in &slim_checks {
        add_slim(h);
    }
    for h in [slim_summary, slim_note, slim_scan, slim_run] {
        add_slim(h);
    }

    // ===== 面板二：PATH 与其他环境变量路径验证 =====
    let tip = make_control(
        hwnd,
        hinst,
        "STATIC",
        "扫描用户/系统 PATH 的每一项，并验证其他环境变量中的绝对路径：展开变量后检查是否存在（权限/IO 错误保守视为存在）。不存在的项标红；仅 PATH 中无效项可勾选删除（删除前自动备份并广播变更）。",
        SS_LEFT,
        12,
        56,
        956,
        48,
        0,
    );
    let scan_btn = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "扫描 PATH",
        WS_TABSTOP,
        12,
        112,
        120,
        30,
        ID_PATH_SCAN,
    );
    let hint = make_control(
        hwnd,
        hinst,
        "STATIC",
        "勾选复选框删除无效 PATH 项；其他环境变量路径仅作提示：",
        SS_LEFT,
        146,
        118,
        430,
        22,
        0,
    );
    let select_invalid_btn = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "全选无效 PATH 项",
        WS_TABSTOP,
        690,
        112,
        150,
        30,
        ID_PATH_SELECT_INVALID,
    );

    let cn = wide("SysListView32");
    let list = unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            cn.as_ptr(),
            null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | LVS_REPORT | LVS_SINGLESEL,
            12,
            152,
            956,
            392,
            hwnd,
            ID_PATH_LIST as usize as HMENU,
            hinst,
            null_mut(),
        )
    };
    if !list.is_null() {
        UI_LAYOUT_RECS.with(|v| {
            v.borrow_mut().push((
                list,
                RECT {
                    left: 12,
                    top: 152,
                    right: 12 + 956,
                    bottom: 152 + 392,
                },
            ))
        });
    }
    unsafe {
        SendMessageW(list, WM_SETFONT, gui_font() as usize, 1);
        SendMessageW(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT | LVS_EX_GRIDLINES) as LPARAM,
        );
        let cols = [
            ("来源", 60),
            ("变量 / 条目", 130),
            ("原始值", 300),
            ("展开后路径", 386),
            ("状态", 80),
        ];
        for (i, (name, width)) in cols.iter().enumerate() {
            let t = wide(name);
            let mut col = LVCOLUMNW {
                mask: LVCF_FMT | LVCF_WIDTH | LVCF_TEXT,
                fmt: 0,
                cx: *width,
                pszText: t.as_ptr() as *mut u16,
                cchTextMax: 0,
                iSubItem: i as i32,
                iImage: 0,
                iOrder: 0,
                cxMin: 0,
                cxDefault: 0,
                cxIdeal: 0,
            };
            SendMessageW(
                list,
                LVM_INSERTCOLUMNW,
                i as usize,
                &mut col as *mut LVCOLUMNW as LPARAM,
            );
        }
    }

    let confirm = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "我已确认：仅删除选中的、实际不存在的 PATH 条目（不删除其他环境变量）",
        BS_AUTOCHECKBOX | WS_TABSTOP,
        12,
        556,
        620,
        24,
        ID_PATH_CONFIRM,
    );
    let del_btn = make_control(
        hwnd,
        hinst,
        "BUTTON",
        "删除选中 PATH 项",
        WS_TABSTOP,
        12,
        592,
        150,
        34,
        ID_PATH_DELETE,
    );
    let foot = make_control(
        hwnd,
        hinst,
        "STATIC",
        "说明：PATH 修改只作用于注册表；其他环境变量仅验证不删除；已打开的程序需重启或注销后读取新环境。",
        SS_LEFT,
        176,
        598,
        780,
        36,
        0,
    );
    for h in [
        tip,
        scan_btn,
        hint,
        select_invalid_btn,
        list,
        confirm,
        del_btn,
        foot,
    ] {
        add_path(h);
    }

    // 默认显示面板一；PATH、迁移与瘦身面板初始隐藏
    for &h in path_panel
        .iter()
        .chain(migrate_panel.iter())
        .chain(slim_panel.iter())
    {
        unsafe { ShowWindow(h, SW_HIDE) };
    }

    let layout_rects = UI_LAYOUT_RECS.with(|v| std::mem::take(&mut *v.borrow_mut()));
    let mut action_buttons = vec![
        unsafe { GetDlgItem(hwnd, ID_TAB_MAIN as i32) },
        unsafe { GetDlgItem(hwnd, ID_TAB_PATH as i32) },
        unsafe { GetDlgItem(hwnd, ID_TAB_MIGRATE as i32) },
        unsafe { GetDlgItem(hwnd, ID_TAB_SLIM as i32) },
        unsafe { GetDlgItem(hwnd, ID_ADMIN as i32) },
        bk_browse,
        bk_run,
        rs_browse,
        rs_run,
        scan_btn,
        select_invalid_btn,
        del_btn,
        migrate_browse,
        migrate_run,
        slim_scan,
        slim_run,
    ];
    action_buttons.retain(|&h| !h.is_null());

    AppState {
        ctrls: Controls {
            main_panel,
            path_panel,
            migrate_panel,
            slim_panel,
            action_buttons,
            layout_rects,
            bk_root,
            rs_dir,
            log,
            log_group: grp_log,
            path_list: list,
            path_confirm: confirm,
            migrate_base,
            migrate_checks,
            migrate_summary,
            slim_checks,
            slim_summary,
            status,
            compat: rs_compat,
            rs_apply_pins,
        },
        bk_sel: Selection {
            layout: true,
            current_user: true,
            all_users: true,
            environment: true,
        },
        rs_sel: Selection {
            layout: true,
            current_user: true,
            all_users: true,
            environment: true,
        },
        apply_pins: false,
        path_entries: Vec::new(),
        slim_stats: Vec::new(),
        slim_stats_selection: Vec::new(),
        active_tab: 0,
        busy: false,
        admin,
    }
}

pub(crate) fn run() {
    unsafe {
        enable_dpi_awareness();
        // 单实例保护：两个实例并发执行恢复/清理/迁移会互相覆盖（含迁移事务日志），
        // 命名互斥体已存在则提示后退出；句柄随进程存续，无需 CloseHandle
        let mutex_name = wide("Local\\WinReinstallKit.SingleInstance");
        let mutex = CreateMutexW(null_mut(), 0, mutex_name.as_ptr());
        if !mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            msg_box(
                null_mut(),
                "WinReinstallKit 已经在运行，请使用已打开的窗口。",
                "提示",
                MB_ICONINFORMATION,
            );
            return;
        }
        // 程序启动时确保 exe 旁的 Backups 目录存在；只读目录时静默跳过，
        // 实际备份时由 do_backup / create_path_backup_dir 报错或回退并警示
        let _ = ensure_default_backup_dir();
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: 0x0001 | 0x0008, // ICC_LISTVIEW_CLASSES | ICC_TAB_CLASSES
        };
        InitCommonControlsEx(&icc);
        CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED); // Shell 文件夹对话框与 Known Folder API 要求 STA

        // 检测上次迁移是否中途异常退出，自动恢复已知文件夹指向并回搬数据
        if let Some(report) = recover_pending_migrations() {
            let t = wide(&format!(
                "检测到上次个人文件夹迁移未完成，已尝试自动恢复：\n\n{}",
                report
            ));
            let c = wide("迁移恢复");
            MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), MB_ICONINFORMATION);
        }

        let hinst = GetModuleHandleW(null());
        let cls_name = wide("WinReinstallKitWindowClass");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), 32512usize as *const u16), // IDC_ARROW
            hbrBackground: (15 + 1) as usize as *mut c_void,            // COLOR_BTNFACE + 1
            lpszMenuName: null(),
            lpszClassName: cls_name.as_ptr(),
            hIconSm: null_mut(),
        };
        if RegisterClassExW(&wc) == 0 {
            let t = wide("注册主窗口类失败，程序无法启动。");
            let c = wide("错误");
            MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), MB_ICONERROR);
            CoUninitialize();
            return;
        }

        let sw = GetSystemMetrics(0);
        let sh = GetSystemMetrics(1);
        let dc = GetDC(null_mut());
        let sys_dpi = if dc.is_null() {
            96
        } else {
            let v = GetDeviceCaps(dc, LOGPIXELSX) as u32;
            ReleaseDC(null_mut(), dc);
            v.max(96)
        };
        let init_scale = sys_dpi as f32 / 96.0;
        let (init_w, init_h) = window_outer_size(
            (WIN_W as f32 * init_scale).round() as i32,
            (WIN_H as f32 * init_scale).round() as i32,
            0x00CF_0000,
            0,
        );
        let x = (sw - init_w).max(0) / 2;
        let y = (sh - init_h).max(0) / 2;
        let title = wide("Windows 重装恢复工具包  |  Win10 / Win11");
        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            title.as_ptr(),
            0x00CF_0000, // WS_OVERLAPPEDWINDOW
            x,
            y,
            init_w,
            init_h,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        if hwnd.is_null() {
            let t = wide("创建主窗口失败。");
            let c = wide("错误");
            MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), MB_ICONERROR);
            CoUninitialize();
            return;
        }
        set_main_hwnd(hwnd);
        let dpi = window_dpi(hwnd);
        let scale = dpi as f32 / 96.0;
        let (scaled_w, scaled_h) = window_outer_size(
            (WIN_W as f32 * scale).round() as i32,
            (WIN_H as f32 * scale).round() as i32,
            0x00CF_0000,
            0,
        );
        let sx = (sw - scaled_w).max(0) / 2;
        let sy = (sh - scaled_h).max(0) / 2;
        SetWindowPos(hwnd, null_mut(), sx, sy, scaled_w, scaled_h, SWP_NOZORDER);
        let state = build_ui(hwnd, hinst);
        set_app_state(state);
        layout_controls(hwnd);
        refresh_compat();
        append_log("程序已启动。请选择要保存或恢复的项目。");
        let product = os_product();
        let edition_tag = if product.contains("LTSC") || product.contains("IoT Enterprise") {
            " [IoT Enterprise LTSC 兼容]"
        } else {
            ""
        };
        append_log(&format!(
            "系统: {} ({}){}  |  计算机: {}",
            os_version(),
            os_family(),
            edition_tag,
            computer_name()
        ));
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        let mut msg = MSG {
            hwnd: null_mut(),
            message: 0,
            wParam: 0,
            lParam: 0,
            time: 0,
            pt: POINT { x: 0, y: 0 },
        };
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            // IsDialogMessageW 使 WS_TABSTOP/WS_GROUP 控件的 Tab 与方向键导航生效;
            // 它已消化并派发的消息不得再交给 TranslateMessage/DispatchMessageW
            let h = main_hwnd();
            if h != null_mut() && IsDialogMessageW(h, &mut msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        CoUninitialize();
    }
}
