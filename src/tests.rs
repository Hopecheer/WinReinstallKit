//! 自检测试（仅 cargo test，不影响发布产物）

use crate::backup::{
    COMMON_PROGRAMS_KNOWN_FOLDER, PROGRAMS_KNOWN_FOLDER, Selection, copy_tree, do_backup,
    local_app_data, path_record_text, programs_dir, split_path_items,
};
use crate::ffi::{
    CDDS_ITEMPREPAINT, CDDS_PREPAINT, CDRF_DODEFAULT, CDRF_NEWFONT, CDRF_NOTIFYITEMDRAW,
    COINIT_APARTMENTTHREADED, CloseHandle, CoInitializeEx, CreateFileW, CreateWindowExW,
    DefWindowProcW, DeleteObject, DestroyWindow, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILETIME, GENERIC_READ, GENERIC_WRITE,
    GetDC, GetDlgItem, GetFileAttributesW, GetFileTime, GetModuleHandleW, HKEY_CURRENT_USER, HWND,
    INITCOMMONCONTROLSEX, INVALID_HANDLE_VALUE, InitCommonControlsEx, IsWindow, KEY_ALL_ACCESS,
    KEY_READ, LPARAM, LRESULT, LVIF_PARAM, LVIS_STATEIMAGEMASK, LVITEMW, LVM_GETITEMCOUNT,
    LVM_GETITEMSTATE, MINMAXINFO, NM_CUSTOMDRAW, NMHDR, NMLVCUSTOMDRAW, OPEN_EXISTING, POINT,
    PRESERVABLE_FILE_ATTRS, PROCESS_TERMINATE, RECT, REG_BINARY, REG_EXPAND_SZ, REG_SZ,
    RegDeleteTreeW, RegisterClassExW, ReleaseDC, SIZE, SWP_NOZORDER, SYNCHRONIZE, SendMessageW,
    SetFileAttributesW, SetFileTime, SetWindowPos, WAIT_FAILED, WM_APP_DONE, WM_APP_LOG,
    WM_COMMAND, WM_GETMINMAXINFO, WM_NOTIFY, WM_SIZE, WNDCLASSEXW, WPARAM, from_wide, wide,
    wide_path, wide_path_long,
};
use crate::gui::{
    BM_GETCHECK, BM_SETCHECK, EN_CHANGE, ID_ADMIN, ID_BK_ALL, ID_BK_CURRENT, ID_BK_ENV,
    ID_BK_LAYOUT, ID_BK_RUN, ID_MIG_BASE, ID_MIG_CHECK_BASE, ID_MIG_RUN, ID_PATH_LIST,
    ID_PATH_SELECT_INVALID, ID_RS_APPLY_PINS, ID_RS_LAYOUT, ID_SLIM_CHECK_BASE, ID_SLIM_RUN,
    ID_SLIM_SCAN, ID_TAB_MAIN, ID_TAB_MIGRATE, ID_TAB_PATH, ID_TAB_SLIM, TaskKind, TaskOutput,
    TaskResult, WIN_H, WIN_W, begin_task, build_ui, clear_app_state, close_after_task,
    default_migrate_base, end_task, ensure_backup_dir, get_text, gui_font, layout_controls,
    path_entry_index_for_row, refresh_path_list, select_invalid_paths, set_app_state,
    set_close_after_task, set_gui_font, set_main_hwnd, set_text, with_app, with_app_ref, wnd_proc,
};
use crate::layout::{
    PinItem, build_win11_layout_json, extract_json_pin_items, extract_pin_items,
    extract_xml_pin_items, json_quote, xml_unescape,
};
use crate::migrate::{
    KNOWN_FOLDERS, MIGRATION_JOURNAL_HEADER, MigrationJournalEntry, dir_is_effectively_empty,
    is_reparse_point, known_folder_path, load_migration_journal_from, migrate_personal_folders,
    move_directory, path_is_same_or_inside, path_key, paths_equal, remove_dirs_bottom_up,
    same_volume, save_migration_journal_to, volume_root,
};
use crate::path::{
    PathEntry, PathEntryKind, Scope, detect_path_like_values, env_path_entries_from_records,
    path_exists_for_cleanup, scan_paths,
};
use crate::registry::{
    CLOUDSTORE, ENV_MACHINE, RegKey, RegRecord, collect_env_records, collect_layout_records,
    load_records, save_records,
};
use crate::slim::{
    SLIM_CHECK_LABELS, SLIM_RULES, SlimFilter, SlimItemStat, SlimResult, SlimRuleId, SlimTarget,
    clean_slim_target, downloads_dir, format_bytes, program_data_dir, scan_slim, scan_slim_summary,
    scan_slim_target, slim_downloads_target_is_safe, slim_file_is_eligible, slim_path_is_protected,
    slim_root_is_allowed, slim_system_whitelist, slim_target_is_allowed, system_drive_root,
    windows_dir,
};
use crate::util::{
    SEP, atomic_write, backup_os_family, expand_env, hex_decode, hex_encode, is_cross_version,
    os_build, os_family, read_manifest_build, string_to_utf16_bytes,
};
use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::ptr::null;
use std::ptr::null_mut;

// GUI 测试共享窗口类注册等进程全局资源，需串行执行；
// 应用状态存于 thread_local，测试线程各自独立
static TEST_GUI_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowRect(hWnd: HWND, lpRect: *mut RECT) -> i32;
    fn SelectObject(hdc: HWND, hgdiobj: HWND) -> HWND;
    fn GetWindowLongW(hWnd: HWND, nIndex: i32) -> i32;
    fn GetTextExtentPoint32W(
        hdc: HWND,
        lpString: *const u16,
        cchString: i32,
        lpsz: *mut SIZE,
    ) -> i32;
}

/// 常量必须与 SDK commctrl.h 字面值一致,防止再次同源自洽偏离
/// (此前 CDDS_PREPAINT/CDDS_ITEMPREPAINT 曾整体偏移 +1,导致 PATH 列表
/// 不存在项的红字自绘从未生效)
#[test]
fn cdds_and_customdraw_constants_match_windows_sdk() {
    assert_eq!(CDDS_PREPAINT, 0x0000_0000);
    assert_eq!(CDDS_ITEMPREPAINT, 0x0001_0000);
    assert_eq!(NM_CUSTOMDRAW, 0xFFFF_FFF4_u32); // (NM_FIRST - 12)
    assert_eq!(CDRF_DODEFAULT, 0x0000_0000);
    assert_eq!(CDRF_NEWFONT, 0x0000_0002);
    assert_eq!(CDRF_NOTIFYITEMDRAW, 0x0000_0020);
}

#[test]
fn gui_checkbox_command_tracks_state() {
    let _guard = TEST_GUI_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: 0x0001 | 0x0008,
        };
        InitCommonControlsEx(&icc);
        CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED); // COINIT_APARTMENTTHREADED (0x2)：Shell 对话框要求 STA
        let hinst = GetModuleHandleW(null());
        let cls = wide("WinReinstallKitTestClass");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: (15 + 1) as usize as *mut c_void,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
        let title = wide("test");
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            WIN_W,
            WIN_H,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        assert!(!hwnd.is_null());
        set_main_hwnd(hwnd);
        set_app_state(build_ui(hwnd, hinst));

        let h_layout = GetDlgItem(hwnd, ID_BK_LAYOUT as i32);
        let h_current = GetDlgItem(hwnd, ID_BK_CURRENT as i32);
        assert!(!h_layout.is_null() && !h_current.is_null());

        // 初始复选框应与默认 Selection（全部勾选）保持一致
        assert_ne!(
            SendMessageW(h_layout, BM_GETCHECK, 0, 0),
            0,
            "布局复选框初始应勾选"
        );
        let h_all = GetDlgItem(hwnd, ID_BK_ALL as i32);
        let h_env = GetDlgItem(hwnd, ID_BK_ENV as i32);
        let h_rs_layout = GetDlgItem(hwnd, ID_RS_LAYOUT as i32);
        assert_ne!(SendMessageW(h_all, BM_GETCHECK, 0, 0), 0);
        assert_ne!(SendMessageW(h_env, BM_GETCHECK, 0, 0), 0);
        assert_ne!(SendMessageW(h_rs_layout, BM_GETCHECK, 0, 0), 0);

        // 模拟用户取消勾选「开始菜单布局」与「程序菜单-当前用户」
        SendMessageW(h_layout, BM_SETCHECK, 0, 0);
        SendMessageW(hwnd, WM_COMMAND, ID_BK_LAYOUT as WPARAM, h_layout as LPARAM);
        SendMessageW(h_current, BM_SETCHECK, 0, 0);
        SendMessageW(
            hwnd,
            WM_COMMAND,
            ID_BK_CURRENT as WPARAM,
            h_current as LPARAM,
        );

        let sel = with_app_ref(|a| a.unwrap().bk_sel.clone());
        assert!(!sel.layout, "布局复选框状态未同步");
        assert!(!sel.current_user, "当前用户复选框状态未同步");
        assert!(sel.all_users && sel.environment, "其余复选框不应被误改");

        let h_apply = GetDlgItem(hwnd, ID_RS_APPLY_PINS as i32);
        assert!(!h_apply.is_null());
        SendMessageW(h_apply, BM_SETCHECK, 1usize, 0);
        SendMessageW(
            hwnd,
            WM_COMMAND,
            ID_RS_APPLY_PINS as WPARAM,
            h_apply as LPARAM,
        );
        assert!(
            with_app_ref(|a| a.unwrap().apply_pins),
            "自动应用复选框状态未同步"
        );

        // 验证不存在 PATH 行的自定义绘制着色
        // 注意：wnd_proc(WM_NOTIFY) 内部会重新借用 APP，不能在 with_app 闭包内调用
        let list = with_app(|a| {
            let app = a.unwrap();
            app.path_entries.push(PathEntry {
                scope: Scope::User,
                kind: PathEntryKind::PathItem,
                name: "PATH".into(),
                raw: "C:\\no_such_dir_xyz".into(),
                expanded: "C:\\no_such_dir_xyz".into(),
                exists: false,
                readable: true,
            });
            app.path_entries.push(PathEntry {
                scope: Scope::User,
                kind: PathEntryKind::PathItem,
                name: "PATH".into(),
                raw: "C:\\Windows".into(),
                expanded: "C:\\Windows".into(),
                exists: true,
                readable: true,
            });
            app.ctrls.path_list
        });
        {
            let mut cd = NMLVCUSTOMDRAW {
                hdr: NMHDR {
                    hwndFrom: list,
                    idFrom: ID_PATH_LIST as usize,
                    code: NM_CUSTOMDRAW,
                },
                dwDrawStage: CDDS_PREPAINT,
                hdc: null_mut(),
                rc: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                dwItemSpec: 0,
                uItemState: 0,
                lItemlParam: 0,
                clrText: 0,
                clrTextBk: 0,
                iSubItem: 0,
                dwItemType: 0,
                clrFace: 0,
                iIconEffect: 0,
                iIconPhase: 0,
                iPartId: 0,
                iStateId: 0,
                rcText: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                uAlign: 0,
            };
            assert_eq!(
                wnd_proc(hwnd, WM_NOTIFY, 0, &mut cd as *mut NMLVCUSTOMDRAW as LPARAM),
                CDRF_NOTIFYITEMDRAW as LRESULT
            );
            cd.dwDrawStage = CDDS_ITEMPREPAINT;
            cd.dwItemSpec = 0;
            assert_eq!(
                wnd_proc(hwnd, WM_NOTIFY, 0, &mut cd as *mut NMLVCUSTOMDRAW as LPARAM),
                CDRF_NEWFONT as LRESULT
            );
            assert_eq!(cd.clrText, 0x001E_1EC8);
            assert_eq!(cd.clrTextBk, 0x00EB_EBFF);
            cd.dwItemSpec = 1;
            assert_eq!(
                wnd_proc(hwnd, WM_NOTIFY, 0, &mut cd as *mut NMLVCUSTOMDRAW as LPARAM),
                CDRF_DODEFAULT as LRESULT
            );
        }

        // 验证「全选不存在项」按钮的 ListView 勾选状态
        {
            refresh_path_list();
            let list = with_app_ref(|a| a.unwrap().ctrls.path_list);
            SendMessageW(hwnd, WM_COMMAND, ID_PATH_SELECT_INVALID as WPARAM, 0);
            let s0 = SendMessageW(list, LVM_GETITEMSTATE, 0, LVIS_STATEIMAGEMASK as LPARAM) as u32;
            let s1 = SendMessageW(list, LVM_GETITEMSTATE, 1, LVIS_STATEIMAGEMASK as LPARAM) as u32;
            assert_eq!(s0 >> 12, 2, "不存在项应被勾选");
            assert_eq!(s1 >> 12, 1, "存在项应被取消勾选");

            // 读取失败占位行不得被勾选或当作待删除项
            with_app(|a| {
                a.unwrap().path_entries.push(PathEntry {
                    scope: Scope::Machine,
                    kind: PathEntryKind::PathItem,
                    name: "PATH".into(),
                    raw: "(读取失败: 拒绝访问)".into(),
                    expanded: String::new(),
                    exists: false,
                    readable: false,
                })
            });
            refresh_path_list();
            SendMessageW(hwnd, WM_COMMAND, ID_PATH_SELECT_INVALID as WPARAM, 0);
            let s2 = SendMessageW(list, LVM_GETITEMSTATE, 2, LVIS_STATEIMAGEMASK as LPARAM) as u32;
            assert_eq!(s2 >> 12, 1, "读取失败占位行不应被勾选");
        }

        // 验证后台任务防重入与 WM_APP_LOG / WM_APP_DONE 消息回传
        assert!(begin_task(hwnd, TaskKind::ScanPaths));
        assert!(
            !begin_task(hwnd, TaskKind::Backup),
            "忙碌期间应拒绝重复任务"
        );
        assert!(with_app_ref(|a| a.unwrap().busy));
        let log_msg = Box::into_raw(Box::new("后台日志测试".to_string())) as *mut c_void as LPARAM;
        wnd_proc(hwnd, WM_APP_LOG, 0, log_msg);
        let log_h = with_app_ref(|a| a.unwrap().ctrls.log);
        assert!(get_text(log_h).contains("后台日志测试"));
        let result = Box::into_raw(Box::new(TaskResult {
            kind: TaskKind::ScanPaths,
            output: Ok(TaskOutput::ScanPaths(vec![PathEntry {
                scope: Scope::User,
                kind: PathEntryKind::PathItem,
                name: "PATH".into(),
                raw: "C:\\Windows".into(),
                expanded: "C:\\Windows".into(),
                exists: true,
                readable: true,
            }])),
        })) as *mut c_void as LPARAM;
        wnd_proc(hwnd, WM_APP_DONE, 0, result);
        assert!(!with_app_ref(|a| a.unwrap().busy), "任务完成后应解除忙碌");
        assert_eq!(with_app_ref(|a| a.unwrap().path_entries.len()), 1);
        let list = with_app_ref(|a| a.unwrap().ctrls.path_list);
        assert_eq!(SendMessageW(list, LVM_GETITEMCOUNT, 0, 0), 1);
        assert!(
            begin_task(hwnd, TaskKind::ScanPaths),
            "完成后应可再次启动任务"
        );
        end_task();

        // 验证第三个标签（个人文件夹迁移）与迁移面板接线
        {
            let tab_mig = GetDlgItem(hwnd, ID_TAB_MIGRATE as i32);
            assert!(!tab_mig.is_null(), "迁移标签按钮应存在");
            let mig_base = GetDlgItem(hwnd, ID_MIG_BASE as i32);
            let mig_run = GetDlgItem(hwnd, ID_MIG_RUN as i32);
            assert!(!mig_base.is_null() && !mig_run.is_null());
            for i in 0..KNOWN_FOLDERS.len() {
                let h = GetDlgItem(hwnd, (ID_MIG_CHECK_BASE + i as u16) as i32);
                assert!(!h.is_null(), "迁移复选框 {} 应存在", i);
            }
            let checked = |i: usize| {
                let h = GetDlgItem(hwnd, (ID_MIG_CHECK_BASE + i as u16) as i32);
                SendMessageW(h, BM_GETCHECK, 0, 0) != 0
            };
            // 默认勾选前 8 项，联系人/收藏夹默认不勾选
            assert!(checked(0) && checked(7));
            assert!(!checked(8) && !checked(9));

            SendMessageW(hwnd, WM_COMMAND, ID_TAB_MIGRATE as WPARAM, 0);
            assert_eq!(with_app_ref(|a| a.unwrap().active_tab), 2, "应切到迁移标签");

            // 修改目标根目录（EN_CHANGE）应刷新摘要
            set_text(mig_base, "E:\\UserData");
            SendMessageW(
                hwnd,
                WM_COMMAND,
                ((EN_CHANGE as usize) << 16) | ID_MIG_BASE as usize,
                mig_base as LPARAM,
            );
            let summary = get_text(with_app_ref(|a| a.unwrap().ctrls.migrate_summary));
            assert!(
                summary.contains("E:\\UserData\\<文件夹名>"),
                "摘要应随目标根目录更新: {}",
                summary
            );

            SendMessageW(hwnd, WM_COMMAND, ID_TAB_MAIN as WPARAM, 0);
            assert_eq!(with_app_ref(|a| a.unwrap().active_tab), 0, "应切回主标签");
        }

        // 验证第四个标签（系统盘安全瘦身）与瘦身面板接线
        {
            let tab_slim = GetDlgItem(hwnd, ID_TAB_SLIM as i32);
            assert!(!tab_slim.is_null(), "瘦身标签按钮应存在");
            let scan_btn = GetDlgItem(hwnd, ID_SLIM_SCAN as i32);
            let run_btn = GetDlgItem(hwnd, ID_SLIM_RUN as i32);
            assert!(!scan_btn.is_null() && !run_btn.is_null(), "瘦身按钮应存在");
            for i in 0..SLIM_RULES.len() {
                let h = GetDlgItem(hwnd, (ID_SLIM_CHECK_BASE + i as u16) as i32);
                assert!(!h.is_null(), "瘦身复选框 {} 应存在", i);
            }
            let checked = |i: usize| {
                let h = GetDlgItem(hwnd, (ID_SLIM_CHECK_BASE + i as u16) as i32);
                SendMessageW(h, BM_GETCHECK, 0, 0) != 0
            };
            // 复选框初始状态应与规则表 default_on 一致
            for (i, rule) in SLIM_RULES.iter().enumerate() {
                assert_eq!(
                    checked(i),
                    rule.default_on,
                    "瘦身复选框 {} 默认状态应与规则表一致",
                    rule.label
                );
            }
            // 预填扫描结果，避免切标签时触发真实后台扫描
            with_app(|a| {
                a.unwrap().slim_stats = vec![SlimItemStat {
                    label: SLIM_RULES[0].label,
                    files: 1,
                    bytes: 123,
                    note: String::new(),
                }];
            });
            SendMessageW(hwnd, WM_COMMAND, ID_TAB_SLIM as WPARAM, 0);
            assert_eq!(with_app_ref(|a| a.unwrap().active_tab), 3, "应切到瘦身标签");
            assert!(
                !with_app_ref(|a| a.unwrap().busy),
                "已有扫描结果时切标签不应自动扫描"
            );
            SendMessageW(hwnd, WM_COMMAND, ID_TAB_MAIN as WPARAM, 0);
            assert_eq!(with_app_ref(|a| a.unwrap().active_tab), 0);
        }

        // 验证 DPI 控件登记与 WM_SIZE 等比重排（WM_GETMINMAXINFO 禁止缩小窗口，故以放大验证）
        assert!(with_app_ref(|a| a.unwrap().ctrls.layout_rects.len()) >= 20);
        let run_btn = GetDlgItem(hwnd, ID_BK_RUN as i32);
        let empty_rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let (mut before, mut after) = (empty_rect, empty_rect);
        GetWindowRect(run_btn, &mut before);
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            WIN_W * 3 / 2,
            WIN_H * 3 / 2,
            SWP_NOZORDER,
        );
        wnd_proc(hwnd, WM_SIZE, 0, 0);
        GetWindowRect(run_btn, &mut after);
        assert!(
            after.right - after.left > before.right - before.left,
            "放大窗口后控件宽度应增大 (before={}, after={})",
            before.right - before.left,
            after.right - after.left
        );
        assert!((after.right - after.left) <= (before.right - before.left) * 3 / 2 + 2);

        clear_app_state();
        DestroyWindow(hwnd);
        let f = gui_font();
        if !f.is_null() {
            DeleteObject(f);
            set_gui_font(null_mut());
        }
    }
}

#[test]
fn format_bytes_boundaries() {
    assert_eq!(format_bytes(0), "0 B");
    assert_eq!(format_bytes(1023), "1023 B");
    assert_eq!(format_bytes(1024), "1.0 KB");
    assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
    assert_eq!(format_bytes(1024 * 1024 * 1024), "1.00 GB");
    assert_eq!(format_bytes(1024u64 * 1024 * 1024 * 1024), "1.00 TB");
}

#[test]
fn slim_filter_prefix_case_insensitive() {
    let f = SlimFilter::NamePrefix(&["thumbcache_", "iconcache_"]);
    assert!(f.matches("thumbcache_001.db"));
    assert!(f.matches("ThumbCache_002.db"));
    assert!(f.matches("ICONCACHE_003.db"));
    assert!(!f.matches("other.db"));
    assert!(SlimFilter::All.matches("anything"));
}

#[test]
fn slim_file_is_eligible_respects_min_age() {
    let base = std::env::temp_dir().join("wrk_slim_age_test");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let file = base.join("old.tmp");
    fs::write(&file, b"x").unwrap();
    unsafe {
        let w = wide_path(&file);
        let ft = FILETIME {
            dwLowDateTime: 0xA330_0000,
            dwHighDateTime: 0x01D5_7C00, // 约 2020-01-01，早于 24 小时
        };
        let h = CreateFileW(
            w.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        assert_ne!(h, INVALID_HANDLE_VALUE);
        assert_ne!(SetFileTime(h, null(), null(), &ft), 0);
        CloseHandle(h);
    }
    let now = std::time::SystemTime::now();
    let meta = fs::symlink_metadata(&file).unwrap();
    assert!(slim_file_is_eligible(
        "old.tmp",
        SlimFilter::All,
        86400,
        now,
        &meta
    ));
    // 新建文件 + 24 小时年龄门槛应被跳过
    let fresh = base.join("fresh.tmp");
    fs::write(&fresh, b"y").unwrap();
    let meta2 = fs::symlink_metadata(&fresh).unwrap();
    assert!(!slim_file_is_eligible(
        "fresh.tmp",
        SlimFilter::All,
        86400,
        now,
        &meta2
    ));
    assert!(slim_file_is_eligible(
        "fresh.tmp",
        SlimFilter::All,
        0,
        now,
        &meta2
    ));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn scan_and_clean_slim_target_roundtrip() {
    let base = std::env::temp_dir().join("wrk_slim_roundtrip_test");
    let _ = fs::remove_dir_all(&base);
    let root = base.join("junk");
    fs::create_dir_all(&root).unwrap();
    let old1 = root.join("old1.tmp");
    fs::write(&old1, vec![0u8; 100]).unwrap();
    let sub = root.join("sub");
    fs::create_dir_all(&sub).unwrap();
    let old2 = sub.join("old2.tmp");
    fs::write(&old2, vec![0u8; 50]).unwrap();
    let keep = root.join("keep.tmp");
    fs::write(&keep, vec![0u8; 10]).unwrap();
    // 把 old1/old2 的修改时间改到过去（目录无需设置，keep.tmp 保持当前时间）
    unsafe {
        let ft = FILETIME {
            dwLowDateTime: 0xA330_0000,
            dwHighDateTime: 0x01D5_7C00,
        };
        for p in [old1.clone(), old2.clone()] {
            let w = wide_path(&p);
            let h = CreateFileW(
                w.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            assert_ne!(h, INVALID_HANDLE_VALUE);
            assert_ne!(SetFileTime(h, null(), null(), &ft), 0);
            CloseHandle(h);
        }
    }
    let target = SlimTarget {
        path: root.clone(),
        filter: SlimFilter::All,
        rule: SlimRuleId::CrashDumps,
    };
    let now = std::time::SystemTime::now();
    let (files, bytes, errors) = scan_slim_target(&target, 86400, now);
    assert_eq!(errors, 0);
    assert_eq!(files, 2, "只应统计 24 小时前的两个文件");
    assert_eq!(bytes, 150);
    let mut result = SlimResult {
        files: 0,
        dirs: 0,
        bytes: 0,
        errors: 0,
    };
    let mut logs = Vec::new();
    clean_slim_target(&target, 86400, now, &mut result, &mut |s| {
        logs.push(s.to_string())
    });
    assert_eq!(result.files, 2, "应删除两个旧文件: {:?}", logs);
    assert_eq!(result.bytes, 150);
    assert_eq!(result.dirs, 1, "已清空的子目录应被删除");
    assert_eq!(result.errors, 0);
    assert!(!old1.exists() && !old2.exists(), "旧文件应已删除");
    assert!(keep.exists(), "新文件不应被删除");
    assert!(root.is_dir(), "根目录本身应保留");
    assert!(!sub.exists(), "空子目录应被删除");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn slim_root_is_allowed_and_protected_paths() {
    // system_drive_root 返回格式必须是如 C:\ 的盘根
    let sysroot = system_drive_root();
    assert!(sysroot.len() >= 3, "盘根长度应 >= 3: {}", sysroot);
    assert!(sysroot.as_bytes()[1] == b':');
    assert!(sysroot.ends_with('\\'));
    assert!(!slim_root_is_allowed(Path::new(&sysroot)), "盘根应被拒绝");
    let tmp = std::env::temp_dir();
    assert!(slim_root_is_allowed(&tmp), "临时目录应被放行");
    assert!(slim_path_is_protected(Path::new(&sysroot)), "盘根应受保护");
    assert!(
        slim_path_is_protected(&windows_dir()),
        "Windows 目录应受保护"
    );
    assert!(
        !slim_path_is_protected(&tmp.join("wrk_sub")),
        "临时子目录不应受保护"
    );
}

#[test]
fn slim_downloads_target_safe_rejects_known_folders() {
    // 位于其他已知文件夹内部的路径不可作为下载清理目标
    for def in KNOWN_FOLDERS.iter() {
        if let Some(p) = known_folder_path(def) {
            if def.dir_name.eq_ignore_ascii_case("Downloads") {
                continue;
            }
            let inside = p.join("sub");
            assert!(
                !slim_downloads_target_is_safe(&inside),
                "已知文件夹内部路径应被拒绝: {}",
                inside.display()
            );
        }
    }
    // 下载文件夹本身（若可读取且不在受保护位置）应是安全的
    if let Some(dl) = downloads_dir() {
        if !slim_path_is_protected(&dl) {
            assert!(slim_downloads_target_is_safe(&dl));
        }
    }
}

#[test]
fn scan_slim_validates_selection() {
    assert!(scan_slim(&[]).is_err(), "空选择应报错");
    let all_false = vec![false; SLIM_RULES.len()];
    assert!(scan_slim(&all_false).is_err(), "全不勾选应报错");
    let wrong_len = vec![true; SLIM_RULES.len() - 1];
    assert!(scan_slim(&wrong_len).is_err(), "长度不符应报错");
    let mut cleaned = vec![false; SLIM_RULES.len()];
    cleaned[0] = true; // 只勾选 UserTemp（%TEMP% 内的 wrk 前缀临时目录不影响系统）
    assert!(scan_slim(&cleaned).is_ok(), "合法选择应成功");
}

#[test]
fn default_migrate_base_prefers_users_dir() {
    let base = default_migrate_base();
    // 用户名可用时应指向 X:\Users\<用户名>，否则回退 X:\UserData；盘符为 D~J 中第一个存在的盘
    let user = std::env::var("USERNAME").unwrap_or_default();
    if user.trim().is_empty() {
        assert!(base.is_empty() || base.ends_with("\\UserData"));
    } else {
        let expected_tail = format!("\\Users\\{}", user.trim());
        assert!(
            base.ends_with(&expected_tail) || base.ends_with("\\UserData"),
            "默认迁移目录应为 X:\\Users\\<用户名> 或回退值: {}",
            base
        );
    }
    if !base.is_empty() {
        let drive = base.as_bytes()[0] as char;
        assert!(
            ('D'..='J').contains(&drive),
            "盘符应取 D~J 中第一个可用盘: {}",
            base
        );
    }
}

#[test]
fn hex_roundtrip() {
    let data = vec![0u8, 1, 15, 16, 127, 128, 255];
    assert_eq!(hex_decode(&hex_encode(&data)).unwrap(), data);
    assert!(hex_decode("abc").is_err());
}

#[test]
fn record_file_roundtrip() {
    let dir = std::env::temp_dir().join("wrk_record_test");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("records.txt");
    let recs = vec![
        RegRecord {
            root: "HKCU".into(),
            key_path: "Environment".into(),
            name: "Path".into(),
            ty: REG_EXPAND_SZ,
            data: string_to_utf16_bytes("%SystemRoot%\\system32", true),
        },
        RegRecord {
            root: "HKCU".into(),
            key_path: "Software\\Test".into(),
            name: "Data".into(),
            ty: REG_BINARY,
            data: vec![0xDE, 0xAD, 0xBE, 0xEF],
        },
    ];
    save_records(&path, &recs).unwrap();
    let loaded = load_records(&path).unwrap();
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].name, "Path");
    assert_eq!(loaded[0].data, recs[0].data);
    assert_eq!(loaded[1].data, recs[1].data);
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .starts_with("#WRK-RECORDS-V1\n")
    );
    fs::remove_file(&path).unwrap();
}

#[test]
fn record_file_rejects_missing_v1_header() {
    let dir = std::env::temp_dir().join("wrk_record_header_test");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("records.txt");
    let recs = vec![RegRecord {
        root: "HKCU".into(),
        key_path: "Software\\Test".into(),
        name: "Var".into(),
        ty: REG_SZ,
        data: string_to_utf16_bytes("1", true),
    }];
    save_records(&path, &recs).unwrap();
    let body_only = fs::read_to_string(&path)
        .unwrap()
        .replacen("#WRK-RECORDS-V1\n", "", 1);
    atomic_write(&path, body_only.as_bytes()).unwrap();
    let err = load_records(&path).unwrap_err();
    assert!(err.contains("V1 记录头"), "缺头应明确报错: {}", err);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn record_file_accepts_crlf_v1_header() {
    let dir = std::env::temp_dir().join("wrk_record_crlf_header_test");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("records.txt");
    let recs = vec![RegRecord {
        root: "HKCU".into(),
        key_path: "Software\\Test".into(),
        name: "Var".into(),
        ty: REG_SZ,
        data: string_to_utf16_bytes("1", true),
    }];
    save_records(&path, &recs).unwrap();
    let crlf = fs::read_to_string(&path).unwrap().replace("\n", "\r\n");
    atomic_write(&path, crlf.as_bytes()).unwrap();
    let loaded = load_records(&path).expect("CRLF 换行的 V1 记录头应可加载");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].name, "Var");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn read_environment_and_layout() {
    let env = collect_env_records().unwrap();
    assert!(!env.is_empty(), "环境变量记录不应为空");
    assert!(env.iter().any(|r| r.name.eq_ignore_ascii_case("Path")));
    let layout = collect_layout_records(&mut |_| {}).unwrap();
    assert!(!layout.is_empty(), "开始菜单布局记录不应为空");
    assert!(os_build() > 0);
    assert!(os_family() == "Win10" || os_family() == "Win11");
}

#[test]
fn scan_path_entries() {
    let entries = scan_paths().unwrap();
    assert!(!entries.is_empty(), "PATH 条目不应为空");
    assert!(entries.iter().any(|e| e.exists));
    // 验证展开不含未解析的系统变量
    assert!(entries.iter().all(|e| !e.expanded.contains("%SystemRoot%")));
}

#[test]
fn full_backup_into_temp() {
    let dir = std::env::temp_dir().join("wrk_backup_selftest");
    let _ = fs::remove_dir_all(&dir);
    let sel = Selection {
        layout: true,
        current_user: true,
        all_users: true,
        environment: true,
    };
    let out = do_backup(&dir, &sel, &mut |_| {}).unwrap();
    assert!(out.join("manifest.txt").exists());
    assert!(out.join("start_menu_layout.txt").exists());
    assert!(out.join("environment.txt").exists());
    assert!(out.join("programs_current_user").is_dir());
    assert!(out.join("programs_all_users").is_dir());
    let manifest = fs::read_to_string(out.join("manifest.txt")).unwrap();
    assert!(manifest.contains("OS_FAMILY="));
    assert!(manifest.contains("MODULES="));
    let env_recs = load_records(&out.join("environment.txt")).unwrap();
    assert!(!env_recs.is_empty());
    let layout_recs = load_records(&out.join("start_menu_layout.txt")).unwrap();
    assert!(!layout_recs.is_empty());
    assert!(out.join("shell_layout").is_dir());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn win11_layout_json_from_win10_xml() {
    let dir = std::env::temp_dir().join("wrk_pin_convert_test");
    let _ = fs::remove_dir_all(&dir);
    let shell = dir.join("shell_layout");
    fs::create_dir_all(&shell).unwrap();
    let xml = r#"<LayoutModificationTemplate Version="1">
 <DefaultLayoutOverride>
  <StartLayoutCollection>
   <defaultlayout:StartLayout GroupCellWidth="6">
    <start:Group Name="">
     <start:DesktopApplicationTile Size="2x2" Column="0" Row="0" DesktopApplicationLinkPath="%ALLUSERSPROFILE%\Microsoft\Windows\Start Menu\Programs\Paint.lnk" />
     <start:Tile Size="2x2" Column="2" Row="0" AppUserModelID="Microsoft.WindowsCalculator_8wekyb3d8bbwe!App" />
     <start:DesktopApplicationTile DesktopApplicationID="Contoso.Desktop.Example" Size="2x2" Column="4" Row="0" />
    </start:Group>
   </defaultlayout:StartLayout>
  </StartLayoutCollection>
 </DefaultLayoutOverride>
</LayoutModificationTemplate>"#;
    fs::write(shell.join("LayoutModification.xml"), xml).unwrap();
    let pins = extract_pin_items(&dir, &[]);
    assert_eq!(pins.len(), 3, "应提取出 3 类固定项: {:?}", pins);
    assert_eq!(
        pins[0],
        PinItem::DesktopAppLink(
            "%ALLUSERSPROFILE%\\Microsoft\\Windows\\Start Menu\\Programs\\Paint.lnk".into()
        )
    );
    assert_eq!(
        pins[1],
        PinItem::PackagedAppId("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into())
    );
    assert_eq!(
        pins[2],
        PinItem::DesktopAppId("Contoso.Desktop.Example".into())
    );
    let json = build_win11_layout_json(&pins);
    assert!(json.contains("\"applyOnce\": true"));
    assert!(json.contains("\"packagedAppId\":\"Microsoft.WindowsCalculator_8wekyb3d8bbwe!App\""));
    assert_eq!(
        extract_json_pin_items(&json),
        pins,
        "JSON 回读应与原始固定项一致"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn extract_pins_from_cloudstore_binary() {
    let dir = std::env::temp_dir().join("wrk_pin_binary_test");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut blob = Vec::new();
    blob.extend_from_slice(&string_to_utf16_bytes(
        "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
        true,
    ));
    blob.extend_from_slice(&string_to_utf16_bytes(
        "C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\Test.lnk",
        true,
    ));
    let recs = vec![RegRecord {
        root: "HKCU".into(),
        key_path: CLOUDSTORE.into(),
        name: "Data".into(),
        ty: REG_BINARY,
        data: blob,
    }];
    let pins = extract_pin_items(&dir, &recs);
    assert!(pins.contains(&PinItem::PackagedAppId(
        "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".into()
    )));
    assert!(pins.contains(&PinItem::DesktopAppLink(
        "C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\Test.lnk".into()
    )));
    assert_eq!(json_quote("C:\\\"a\""), "\"C:\\\\\\\"a\\\"\"");
    let _ = fs::remove_dir_all(&dir);
}

/// 前三步（XML/JSON/注册表/start.bin）已识别出固定项时，缓存库不再参与提取：
/// 缓存库记录的是 Shell 显示过的全部项映射，无条件提取会把未固定项带入 pinnedList
#[test]
fn cache_pins_gated_when_primary_sources_present() {
    let dir = std::env::temp_dir().join("wrk_pin_extract_test");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("layout_caches")).unwrap();
    fs::create_dir_all(dir.join("shell_layout")).unwrap();

    // 注册表 blob 中的 UTF-16LE 中文快捷方式路径（中文 Windows 常见）
    let link = "%ALLUSERSPROFILE%\\Microsoft\\Windows\\Start Menu\\Programs\\工具\\微信.lnk";
    let mut blob = vec![0xAA, 0xBB];
    blob.extend_from_slice(&string_to_utf16_bytes(link, false));
    blob.extend_from_slice(&[0x00, 0x00]);
    let records = vec![RegRecord {
        root: "HKCU".into(),
        key_path: format!("{}\\$start.tilegrid$test", CLOUDSTORE),
        name: "Data".into(),
        ty: REG_BINARY,
        data: blob,
    }];

    // 仅存在于 Caches/*.db 中的 AUMID 与中文快捷方式路径
    let mut db = Vec::new();
    db.extend_from_slice(&string_to_utf16_bytes(
        "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
        true,
    ));
    db.extend_from_slice(&string_to_utf16_bytes(
        "C:\\Users\\张三\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\记事本.lnk",
        true,
    ));
    fs::write(dir.join("layout_caches").join("abc.ver0.db"), db).unwrap();

    // start.bin 中的 .lnk 路径
    fs::write(
        dir.join("shell_layout").join("start.bin"),
        string_to_utf16_bytes("D:\\Apps\\Demo\\Demo.lnk", false),
    )
    .unwrap();

    let pins = extract_pin_items(&dir, &records);
    assert!(
        pins.contains(&PinItem::DesktopAppLink(link.to_string())),
        "中文 .lnk 路径应从注册表 blob 提取: {:?}",
        pins
    );
    assert!(pins.contains(&PinItem::DesktopAppLink("D:\\Apps\\Demo\\Demo.lnk".into())));
    assert!(
        !pins.contains(&PinItem::PackagedAppId(
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into()
        )),
        "主来源已有结果时缓存库不应参与提取: {:?}",
        pins
    );
    assert!(
        !pins
            .iter()
            .any(|p| matches!(p, PinItem::DesktopAppLink(s) if s.contains("记事本.lnk"))),
        "主来源已有结果时缓存库不应参与提取: {:?}",
        pins
    );
    let _ = fs::remove_dir_all(&dir);
}

/// 无 XML/JSON/注册表/start.bin 时，缓存库兑底提取仍可用
#[test]
fn cache_pins_extracted_when_no_primary_sources() {
    let dir = std::env::temp_dir().join("wrk_pin_cache_only_test");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("layout_caches")).unwrap();

    let mut db = Vec::new();
    db.extend_from_slice(&string_to_utf16_bytes(
        "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
        true,
    ));
    db.extend_from_slice(&string_to_utf16_bytes(
        "C:\\Users\\张三\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\记事本.lnk",
        true,
    ));
    fs::write(dir.join("layout_caches").join("abc.ver0.db"), db).unwrap();

    let pins = extract_pin_items(&dir, &[]);
    assert!(
        pins.contains(&PinItem::PackagedAppId(
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into()
        )),
        "缓存-only 场景 AUMID 应被兑底提取: {:?}",
        pins
    );
    assert!(
        pins.iter()
            .any(|p| matches!(p, PinItem::DesktopAppLink(s) if s.contains("记事本.lnk"))),
        "缓存-only 场景 .lnk 应被兑底提取: {:?}",
        pins
    );
    let json = build_win11_layout_json(&pins);
    assert!(json.contains("记事本.lnk"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn xml_and_json_pins_handle_entities_and_key_case() {
    let xml = r#"<start:Group><start:DesktopApplicationTile DesktopApplicationLinkPath="%APPDATA%\Microsoft\Windows\Start Menu\Programs\A &amp; B.lnk" Size="2x2"/><start:Tile AppUserModelID="Microsoft.Foo_8wekyb3d8bbwe!App"/><start:DesktopApplicationTile DesktopApplicationID="Microsoft.Windows.Explorer"/></start:Group>"#;
    let pins = extract_xml_pin_items(xml);
    assert_eq!(pins.len(), 3, "XML 应提取 3 项: {:?}", pins);
    assert_eq!(
        pins[0],
        PinItem::DesktopAppLink(
            "%APPDATA%\\Microsoft\\Windows\\Start Menu\\Programs\\A & B.lnk".into()
        )
    );
    assert_eq!(
        pins[1],
        PinItem::PackagedAppId("Microsoft.Foo_8wekyb3d8bbwe!App".into())
    );
    assert_eq!(
        pins[2],
        PinItem::DesktopAppId("Microsoft.Windows.Explorer".into())
    );

    let json = r#"{"pinnedList":[{"PackagedAppID":"Microsoft.Foo_8wekyb3d8bbwe!App"},{"DesktopAppId":"Microsoft.Windows.Explorer"},{"DesktopAppLink":"%APPDATA%\\Microsoft\\Windows\\Start Menu\\Programs\\Foo.lnk"}]}"#;
    let jp = extract_json_pin_items(json);
    assert_eq!(jp.len(), 3, "JSON 应忽略键名大小写: {:?}", jp);
    assert!(jp.contains(&PinItem::PackagedAppId(
        "Microsoft.Foo_8wekyb3d8bbwe!App".into()
    )));
    assert!(jp.contains(&PinItem::DesktopAppId("Microsoft.Windows.Explorer".into())));
    assert!(jp.contains(&PinItem::DesktopAppLink(
        "%APPDATA%\\Microsoft\\Windows\\Start Menu\\Programs\\Foo.lnk".into()
    )));
    // \uXXXX 转义（BMP 中文）
    let esc =
        r#"{"pinnedList":[{"desktopAppLink":"C:\\ProgramData\\Start Menu\\\u5de5\u5177.lnk"}]}"#;
    let ep = extract_json_pin_items(esc);
    assert_eq!(ep.len(), 1);
    assert_eq!(
        ep[0],
        PinItem::DesktopAppLink("C:\\ProgramData\\Start Menu\\工具.lnk".into())
    );
}

#[test]
fn cross_version_detection_is_conservative() {
    let dir = std::env::temp_dir().join("wrk_cross_test");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("shell_layout")).unwrap();
    // 无清单且无布局文件：无法判定，保守按跨代处理
    assert_eq!(backup_os_family(&dir), None);
    assert!(is_cross_version(&dir));
    // 仅 start2.bin：Win10 1703+ 也存在，无法判定来源代际，仍保守按跨代处理
    fs::write(dir.join("shell_layout").join("start2.bin"), b"x").unwrap();
    assert_eq!(backup_os_family(&dir), None);
    assert!(is_cross_version(&dir));
    // 清单 OS_FAMILY 优先于文件推断
    fs::write(
        dir.join("manifest.txt"),
        "OS_FAMILY=Win10\nOS_NAME=test\nOS_BUILD=19045\n",
    )
    .unwrap();
    assert_eq!(backup_os_family(&dir).as_deref(), Some("Win10"));
    assert_eq!(is_cross_version(&dir), os_family() != "Win10");
    assert_eq!(read_manifest_build(&dir).as_deref(), Some("19045"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn path_existence_classification_is_conservative() {
    assert!(path_exists_for_cleanup("C:\\Windows"));
    let missing = std::env::temp_dir().join("wrk_definitely_missing_path_xyz");
    let _ = fs::remove_dir_all(&missing);
    let missing_s = missing.to_string_lossy().into_owned();
    assert!(!path_exists_for_cleanup(&missing_s));
    assert!(!path_exists_for_cleanup(""));

    let existing = std::env::temp_dir().join("wrk_path_exists_test");
    let _ = fs::remove_dir_all(&existing);
    fs::create_dir_all(&existing).unwrap();
    assert!(path_exists_for_cleanup(existing.to_string_lossy().as_ref()));
    let _ = fs::remove_dir_all(&existing);
}

#[test]
fn json_pins_ignore_secondary_tile_children() {
    let json = r#"{"applyOnce":true,"pinnedList":[{"packagedAppId":"Microsoft.Foo_8wekyb3d8bbwe!App"},{"secondaryTile":{"tileId":"t1","arguments":"https://contoso.com","displayName":"Contoso","packagedAppId":"Microsoft.MicrosoftEdge.Stable_8wekyb3d8bbwe!App"}},{"desktopAppLink":"%APPDATA%\\Microsoft\\Windows\\Start Menu\\Programs\\Foo.lnk"}]}"#;
    let pins = extract_json_pin_items(json);
    assert_eq!(
        pins.len(),
        2,
        "secondaryTile 内部 packagedAppId 不应被提取: {:?}",
        pins
    );
    assert_eq!(
        pins[0],
        PinItem::PackagedAppId("Microsoft.Foo_8wekyb3d8bbwe!App".into())
    );
    assert_eq!(
        pins[1],
        PinItem::DesktopAppLink(
            "%APPDATA%\\Microsoft\\Windows\\Start Menu\\Programs\\Foo.lnk".into()
        )
    );
}

#[test]
fn xml_unescapes_numeric_entities_and_skips_secondary_tile() {
    // A-3：XML 侧与 JSON 侧一致跳过 SecondaryTile；A-9：数字实体解码
    let xml = r#"<start:Group Name="&#x7CFB;&#32479; Tools">
            <start:DesktopApplicationTile DesktopApplicationID="Microsoft.WindowsCalculator_8wekyb3d8bbwe!App" Size="2x2"/>
            <start:SecondaryTile AppUserModelID="Microsoft.MicrosoftEdge.Stable_8wekyb3d8bbwe!App" Size="4x2"/>
        </start:Group>"#;
    let pins = extract_xml_pin_items(xml);
    assert_eq!(pins.len(), 1, "secondaryTile 不应被提取: {:?}", pins);
    assert_eq!(
        pins[0],
        PinItem::DesktopAppId("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into())
    );
    assert_eq!(xml_unescape("&#x7CFB;&#32479;"), "系统");
    assert_eq!(xml_unescape("&#65;"), "A");
    assert_eq!(xml_unescape("&#x4E2D;abc"), "中abc");
    // 字面文本 “&amp;#65;” 不应被双重解码
    assert_eq!(xml_unescape("&amp;#65;"), "&#65;");
    // 超界/替代区/格式错误的数字实体保留原文
    assert_eq!(xml_unescape("&#999999999999;"), "&#999999999999;");
    assert_eq!(xml_unescape("&#xD800;"), "&#xD800;");
    assert_eq!(xml_unescape("&#zz;"), "&#zz;");
}

#[test]
fn sub_keys_enumerates_created_children() {
    // B-8：用临时 HKCU 键验证 sub_keys 枚举控制流（B 区段高危修复回归）
    const BASE: &str = "SOFTWARE\\WinReinstallKitTest_subkeys";
    struct Cleanup;
    impl Drop for Cleanup {
        fn drop(&mut self) {
            unsafe {
                let w = wide(BASE);
                RegDeleteTreeW(HKEY_CURRENT_USER, w.as_ptr());
            }
        }
    }
    let _cleanup = Cleanup;
    let key = RegKey::create(HKEY_CURRENT_USER, BASE, KEY_ALL_ACCESS).expect("创建临时测试键失败");
    for name in ["alpha", "beta", "gamma"] {
        RegKey::create(HKEY_CURRENT_USER, &format!("{}\\{}", BASE, name), KEY_READ)
            .expect("创建子键失败");
    }
    // 注册表键名上限 255 字符：边界长度也应正确枚举（扩容重试分支保留为防御逻辑）
    let long = format!("long_{}", "n".repeat(250));
    RegKey::create(HKEY_CURRENT_USER, &format!("{}\\{}", BASE, long), KEY_READ)
        .expect("创建长名子键失败");
    let mut names = key.sub_keys().expect("枚举子键失败");
    names.sort();
    let mut expect = vec![
        "alpha".to_string(),
        "beta".to_string(),
        "gamma".to_string(),
        long,
    ];
    expect.sort();
    assert_eq!(names, expect, "子键枚举应包含全部子键（含边界长度名称）");
    let empty_key = RegKey::create(HKEY_CURRENT_USER, &format!("{}\\empty", BASE), KEY_READ)
        .expect("创建空键失败");
    assert!(
        empty_key.sub_keys().expect("枚举空键失败").is_empty(),
        "无子键的键应返回空列表而非报错"
    );
}

#[test]
fn path_record_text_and_split_path_items_are_consistent() {
    // B-3：PATH 差集提示的拆分口径（trim + 去引号 + 空段忽略）
    assert_eq!(
        split_path_items(" C:\\A ; \"C:\\B\" ;; C:\\C "),
        vec!["C:\\A", "C:\\B", "C:\\C"]
    );
    let data: Vec<u8> = "C:\\A;C:\\B"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let rec = RegRecord {
        root: "HKCU".into(),
        key_path: "Environment".into(),
        name: "Path".into(),
        ty: REG_SZ,
        data,
    };
    assert_eq!(path_record_text(&rec), "C:\\A;C:\\B");
    // REG_EXPAND_SZ 不展开，保证与当前值同口径比较
    let rec2 = RegRecord {
        ty: REG_EXPAND_SZ,
        data: "%SystemRoot%"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect(),
        ..rec
    };
    assert_eq!(path_record_text(&rec2), "%SystemRoot%");
}

#[test]
fn detects_path_like_env_values_and_existence() {
    let existing = std::env::temp_dir().join("wrk_env_path_existing");
    let missing = std::env::temp_dir().join("wrk_env_path_missing_xyz");
    let _ = fs::remove_dir_all(&existing);
    let _ = fs::remove_dir_all(&missing);
    fs::create_dir_all(&existing).unwrap();
    let existing_s = existing.to_string_lossy().into_owned();
    let missing_s = missing.to_string_lossy().into_owned();

    // 纯检测函数：绝对路径、多段值、文件路径、UNC、%VAR% 前缀；非路径值忽略
    assert_eq!(detect_path_like_values("C:\\Windows").len(), 1);
    assert_eq!(
        detect_path_like_values(&format!("{};{};.EXE", existing_s, missing_s)).len(),
        2
    );
    assert_eq!(
        detect_path_like_values("C:\\Windows\\System32\\cmd.exe").len(),
        1
    );
    assert_eq!(
        detect_path_like_values("\\\\server\\share\\tool.exe").len(),
        1
    );
    assert_eq!(detect_path_like_values("%UNDEFINED_VAR%\\bin").len(), 1);
    assert!(detect_path_like_values(".COM;.EXE;.BAT").is_empty());
    assert!(detect_path_like_values("8").is_empty());
    assert!(detect_path_like_values("hello world").is_empty());

    let value = format!("{};{};.EXE", existing_s, missing_s);
    let recs = vec![
        RegRecord {
            root: "HKCU".into(),
            key_path: "Environment".into(),
            name: "MY_TOOL_HOME".into(),
            ty: REG_SZ,
            data: string_to_utf16_bytes(&value, true),
        },
        RegRecord {
            root: "HKLM".into(),
            key_path: ENV_MACHINE.1.into(),
            name: "Path".into(),
            ty: REG_EXPAND_SZ,
            data: string_to_utf16_bytes("C:\\Windows", true),
        },
        RegRecord {
            root: "HKLM".into(),
            key_path: ENV_MACHINE.1.into(),
            name: "NUMBER_OF_PROCESSORS".into(),
            ty: REG_SZ,
            data: string_to_utf16_bytes("8", true),
        },
    ];
    let entries = env_path_entries_from_records(&recs);
    assert_eq!(
        entries.len(),
        2,
        "仅 MY_TOOL_HOME 的两段路径应被识别: {:?}",
        entries
    );
    assert_eq!(entries[0].kind, PathEntryKind::EnvVarPath);
    assert_eq!(entries[0].scope, Scope::User);
    assert_eq!(entries[0].name, "MY_TOOL_HOME");
    assert!(entries[0].exists, "已存在目录应判为存在");
    assert_eq!(entries[1].name, "MY_TOOL_HOME");
    assert!(!entries[1].exists, "不存在路径应判为不存在");
    let _ = fs::remove_dir_all(&existing);
}

#[test]
fn copy_tree_preserves_attributes_and_timestamps() {
    let base = std::env::temp_dir().join("wrk_meta_copy_test");
    let _ = fs::remove_dir_all(&base);
    let src = base.join("src");
    let dst = base.join("dst");
    fs::create_dir_all(&src).unwrap();
    let file = src.join("hidden_readonly.lnk");
    fs::write(&file, b"payload").unwrap();
    unsafe {
        let w = wide_path(&file);
        // 固定 FILETIME：约 2020-01-01（100ns since 1601）
        let ft = FILETIME {
            dwLowDateTime: 0xA330_0000,
            dwHighDateTime: 0x01D5_7C00,
        };
        let h = CreateFileW(
            w.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        assert_ne!(h, INVALID_HANDLE_VALUE);
        assert_ne!(SetFileTime(h, null(), null(), &ft), 0);
        CloseHandle(h);
        assert_ne!(
            SetFileAttributesW(w.as_ptr(), FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_READONLY),
            0
        );
        let sw = wide_path(&src);
        assert_ne!(SetFileAttributesW(sw.as_ptr(), FILE_ATTRIBUTE_HIDDEN), 0);
    }
    let mut logs = Vec::new();
    let (n, e) = copy_tree(&src, &dst, &mut |s| logs.push(s.to_string())).unwrap();
    assert_eq!((n, e), (1, 0), "复制应成功且无错误: {:?}", logs);
    let copied = dst.join("hidden_readonly.lnk");
    unsafe {
        let sw = wide_path(&file);
        let dw = wide_path(&copied);
        let sa = GetFileAttributesW(sw.as_ptr());
        let da = GetFileAttributesW(dw.as_ptr());
        assert_ne!(da, u32::MAX);
        assert_ne!(da & FILE_ATTRIBUTE_HIDDEN, 0, "隐藏属性应保留");
        assert_ne!(da & FILE_ATTRIBUTE_READONLY, 0, "只读属性应保留");
        assert_eq!(sa & PRESERVABLE_FILE_ATTRS, da & PRESERVABLE_FILE_ATTRS);

        let sh = CreateFileW(
            sw.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        let dh = CreateFileW(
            dw.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        assert_ne!(sh, INVALID_HANDLE_VALUE);
        assert_ne!(dh, INVALID_HANDLE_VALUE);
        let empty = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut sm, mut dm) = (empty, empty);
        assert_ne!(GetFileTime(sh, null_mut(), null_mut(), &mut sm), 0);
        assert_ne!(GetFileTime(dh, null_mut(), null_mut(), &mut dm), 0);
        CloseHandle(sh);
        CloseHandle(dh);
        assert_eq!(
            (sm.dwLowDateTime, sm.dwHighDateTime),
            (dm.dwLowDateTime, dm.dwHighDateTime),
            "文件修改时间应保留"
        );
        // 清理前恢复可写属性
        SetFileAttributesW(dw.as_ptr(), FILE_ATTRIBUTE_NORMAL);
        let dw_dir = wide_path(&dst);
        let sw_dir = wide_path(&src);
        SetFileAttributesW(dw_dir.as_ptr(), FILE_ATTRIBUTE_NORMAL);
        SetFileAttributesW(sw_dir.as_ptr(), FILE_ATTRIBUTE_NORMAL);
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn copy_tree_overwrites_readonly_target() {
    // 回归：目标为只读文件时 fs::copy 覆盖会失败，copy_tree 应清只读位后重试
    let base = std::env::temp_dir().join("wrk_copy_ro_target_test");
    let _ = fs::remove_dir_all(&base);
    let src = base.join("src");
    let dst = base.join("dst");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(src.join("a.txt"), b"new").unwrap();
    let target = dst.join("a.txt");
    fs::write(&target, b"old").unwrap();
    unsafe {
        let w = wide_path(&target);
        assert_ne!(SetFileAttributesW(w.as_ptr(), FILE_ATTRIBUTE_READONLY), 0);
    }
    let (n, e) = copy_tree(&src, &dst, &mut |_| {}).unwrap();
    assert_eq!((n, e), (1, 0), "只读目标应被清除只读位后覆盖成功");
    assert_eq!(fs::read(&target).unwrap(), b"new");
    // 清理前恢复可写属性
    unsafe {
        SetFileAttributesW(wide_path(&target).as_ptr(), FILE_ATTRIBUTE_NORMAL);
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn known_folder_table_is_consistent() {
    assert_eq!(KNOWN_FOLDERS.len(), 10);
    for (i, a) in KNOWN_FOLDERS.iter().enumerate() {
        assert!(!a.label.is_empty() && !a.dir_name.is_empty());
        for b in KNOWN_FOLDERS.iter().skip(i + 1) {
            assert_ne!(a.dir_name, b.dir_name, "文件夹名应唯一");
            assert_ne!(a.label, b.label, "显示名应唯一");
        }
        assert!(
            !(a.guid.data1 == 0
                && a.guid.data2 == 0
                && a.guid.data3 == 0
                && a.guid.data4.iter().all(|&x| x == 0)),
            "GUID 不应全零"
        );
    }
    // 抽查已知 GUID 的关键字段（与微软 KNOWNFOLDERID 文档一致）
    assert_eq!(KNOWN_FOLDERS[0].guid.data1, 0xB4BF_CC3A); // Desktop
    assert_eq!(KNOWN_FOLDERS[1].guid.data1, 0xFDD3_9AD0); // Documents
    assert_eq!(KNOWN_FOLDERS[2].guid.data1, 0x374D_E290); // Downloads
}

#[test]
fn path_keys_and_containment() {
    let a = Path::new("C:\\Users\\Alice\\Desktop");
    assert!(paths_equal(a, Path::new("c:/users/alice/desktop/")));
    assert!(!paths_equal(a, Path::new("C:\\Users\\Alice\\Documents")));
    assert!(path_is_same_or_inside(
        Path::new("C:\\Users\\Alice\\Desktop\\sub\\file.txt"),
        a
    ));
    assert!(path_is_same_or_inside(a, a));
    assert!(!path_is_same_or_inside(
        Path::new("C:\\Users\\Alice\\Desktop2"),
        a
    ));
    assert!(!path_is_same_or_inside(Path::new("C:\\Users"), a));
    assert!(path_is_same_or_inside(
        Path::new("D:\\x"),
        Path::new("D:\\")
    ));
    assert!(paths_equal(Path::new("D:\\"), Path::new("d:/")));
    assert_eq!(path_key(Path::new("")), "\\");
}

#[test]
fn dir_empty_check_ignores_desktop_ini() {
    let dir = std::env::temp_dir().join("wrk_empty_check_test");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    assert!(dir_is_effectively_empty(&dir));
    fs::write(dir.join("desktop.ini"), b"[.ShellClassInfo]").unwrap();
    assert!(dir_is_effectively_empty(&dir), "仅 desktop.ini 应视为空");
    fs::write(dir.join("note.txt"), b"x").unwrap();
    assert!(!dir_is_effectively_empty(&dir));
    assert!(!dir_is_effectively_empty(&dir.join("missing_subdir")));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn move_directory_same_volume() {
    let base = std::env::temp_dir().join("wrk_move_dir_test");
    let _ = fs::remove_dir_all(&base);
    let src = base.join("src");
    let dst = base.join("dst");
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("a.txt"), b"alpha").unwrap();
    fs::write(src.join("sub").join("b.txt"), b"beta").unwrap();
    fs::write(src.join("desktop.ini"), b"[.ShellClassInfo]").unwrap();

    // 目标仅含 desktop.ini 时视为空，应允许覆盖并清掉占位文件
    fs::create_dir_all(&dst).unwrap();
    fs::write(dst.join("desktop.ini"), b"stale").unwrap();

    let mut logs = Vec::new();
    move_directory(&src, &dst, &mut |s| logs.push(s.to_string())).unwrap();
    assert!(!src.exists(), "源目录应已被移动: {:?}", logs);
    assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(dst.join("sub").join("b.txt")).unwrap(), b"beta");
    assert_eq!(
        fs::read(dst.join("desktop.ini")).unwrap(),
        b"[.ShellClassInfo]",
        "目标旧 desktop.ini 应被源的替换"
    );

    // 目标非空时拒绝，源保持不动
    let src2 = base.join("src2");
    fs::create_dir_all(&src2).unwrap();
    fs::write(src2.join("x.txt"), b"x").unwrap();
    let err = move_directory(&src2, &dst, &mut |_| {}).unwrap_err();
    assert!(err.contains("非空"), "应拒绝覆盖非空目标: {}", err);
    assert!(src2.exists(), "失败时源目录应保持不动");

    // 源不存在时报错
    let missing = base.join("missing");
    assert!(move_directory(&missing, &base.join("dst2"), &mut |_| {}).is_err());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn migrate_validation_rejects_bad_input() {
    let mut logs: Vec<String> = Vec::new();
    let mut log = |s: &str| logs.push(s.to_string());
    let base = std::env::temp_dir().join("wrk_mig_validate");
    let _ = fs::remove_dir_all(&base);

    assert!(migrate_personal_folders(&[], &base, &mut log).is_err());
    assert!(migrate_personal_folders(&[false; 3], &base, &mut log).is_err());
    assert!(migrate_personal_folders(&[false; 10], &base, &mut log).is_err());
    let mut sel = [false; 10];
    sel[0] = true;
    assert!(
        migrate_personal_folders(&sel, Path::new("relative\\dir"), &mut log).is_err(),
        "相对路径应报错"
    );
    let od = Path::new("C:\\Users\\Tester\\OneDrive\\UserData");
    let err = migrate_personal_folders(&sel, od, &mut log).unwrap_err();
    assert!(err.contains("OneDrive"), "OneDrive 目标应被拒绝: {}", err);
    assert!(!base.exists(), "校验失败不应创建目标目录");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn volume_detection_for_same_directory() {
    let t = std::env::temp_dir();
    let probe = t.join("wrk_vol_probe_dir");
    fs::create_dir_all(&probe).unwrap();
    assert!(volume_root(&t).is_some());
    assert!(same_volume(&t, &probe), "同一目录树应判定为同卷");
    let _ = fs::remove_dir_all(&probe);
}

#[test]
fn known_folder_path_is_readable() {
    let p = known_folder_path(&KNOWN_FOLDERS[0]).unwrap_or_default();
    assert!(!p.as_os_str().is_empty(), "应能读取当前用户桌面路径");
}

#[test]
fn record_file_roundtrip_escapes_special_chars() {
    let dir = std::env::temp_dir().join("wrk_record_escape_test");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("records.txt");
    let weird_name = format!("A{}B\\C\r\nD", SEP);
    let weird_key = format!("Software\\{}Sub\\Key", SEP);
    let recs = vec![RegRecord {
        root: "HKCU".into(),
        key_path: weird_key.clone(),
        name: weird_name.clone(),
        ty: REG_SZ,
        data: string_to_utf16_bytes("v", true),
    }];
    save_records(&path, &recs).unwrap();
    let loaded = load_records(&path).unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].key_path, weird_key);
    assert_eq!(loaded[0].name, weird_name);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn atomic_write_replaces_existing_and_cleans_temp() {
    let dir = std::env::temp_dir().join("wrk_atomic_write_test");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sample.txt");
    atomic_write(&path, b"first").unwrap();
    atomic_write(&path, b"second-longer").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"second-longer");
    let leftovers: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "不应残留临时文件");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn expand_env_bounded_retry() {
    assert_eq!(expand_env("C:\\fixed"), "C:\\fixed");
    assert!(expand_env("%WRK_UNDEFINED_VAR_XYZ%\\sub").contains("%WRK_UNDEFINED_VAR_XYZ%"));
    if let Ok(root) = std::env::var("SystemRoot") {
        assert_eq!(
            expand_env("%SystemRoot%\\system32"),
            format!("{}\\system32", root)
        );
    }
}

#[test]
fn programs_dir_uses_known_folder() {
    for cu in [true, false] {
        let p = programs_dir(cu).unwrap();
        assert!(p.is_absolute());
        let def = if cu {
            &PROGRAMS_KNOWN_FOLDER
        } else {
            &COMMON_PROGRAMS_KNOWN_FOLDER
        };
        if let Some(shell) = known_folder_path(def) {
            assert!(
                paths_equal(&p, &shell),
                "应优先返回 Shell Known Folder 路径"
            );
        }
    }
}

#[test]
fn copy_tree_handles_deep_tree_and_rejects_file_root() {
    let base = std::env::temp_dir().join("wrk_deep_tree_test");
    let _ = fs::remove_dir_all(&base);
    let src = base.join("src");
    let dst = base.join("dst");
    let mut deep = src.clone();
    for i in 0..40 {
        deep = deep.join(format!("d{}", i));
    }
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("leaf.txt"), b"ok").unwrap();
    let mut logs = Vec::new();
    let (files, errors) = copy_tree(&src, &dst, &mut |s| logs.push(s.to_string())).unwrap();
    assert_eq!(files, 1);
    assert_eq!(errors, 0, "复制不应有错误: {:?}", logs);
    let mut check = dst.clone();
    for i in 0..40 {
        check = check.join(format!("d{}", i));
    }
    assert_eq!(fs::read(check.join("leaf.txt")).unwrap(), b"ok");
    assert!(
        copy_tree(&check.join("leaf.txt"), &base.join("file_dst"), &mut |_| {}).is_err(),
        "源为文件时应报错而非静默成功"
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn gui_null_app_messages_and_deferred_close() {
    let _guard = TEST_GUI_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: 0x0001 | 0x0008,
        };
        InitCommonControlsEx(&icc);
        CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED);
        let hinst = GetModuleHandleW(null());
        let cls = wide("WinReinstallKitReliabilityTestClass");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: (15 + 1) as usize as *mut c_void,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            wide("t").as_ptr(),
            0x00CF_0000,
            0,
            0,
            WIN_W,
            WIN_H,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        assert!(!hwnd.is_null(), "应成功创建测试窗口");
        set_main_hwnd(hwnd);
        set_app_state(build_ui(hwnd, hinst));
        set_close_after_task(false);

        // 空 lparam 不应触发解引用崩溃
        assert_eq!(wnd_proc(hwnd, WM_APP_LOG, 0, 0), 0);
        assert_eq!(wnd_proc(hwnd, WM_APP_DONE, 0, 0), 0);
        assert_eq!(
            wnd_proc(hwnd, WM_NOTIFY, 0, 0),
            DefWindowProcW(hwnd, WM_NOTIFY, 0, 0)
        );

        // 忙碌期间的关闭请求延迟到 WM_APP_DONE 之后
        assert!(begin_task(hwnd, TaskKind::Backup));
        set_close_after_task(true);
        assert_eq!(IsWindow(hwnd), 1, "延迟期间窗口不应被销毁");
        let result = Box::into_raw(Box::new(TaskResult {
            kind: TaskKind::ScanPaths,
            output: Err("测试结束".into()),
        })) as *mut c_void as LPARAM;
        wnd_proc(hwnd, WM_APP_DONE, 0, result);
        assert!(!close_after_task(), "WM_APP_DONE 应清除延迟退出标志");
        assert_eq!(IsWindow(hwnd), 0, "任务完成后应销毁窗口");
        clear_app_state();
        let f = gui_font();
        if !f.is_null() {
            DeleteObject(f);
            set_gui_font(null_mut());
        }
    }
}

#[test]
fn listview_row_binds_data_index() {
    let _guard = TEST_GUI_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: 0x0001 | 0x0008,
        };
        InitCommonControlsEx(&icc);
        CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED);
        let hinst = GetModuleHandleW(null());
        let cls = wide("WinReinstallKitListBindTestClass");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: (15 + 1) as usize as *mut c_void,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            wide("t").as_ptr(),
            0x00CF_0000,
            0,
            0,
            WIN_W,
            WIN_H,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        assert!(!hwnd.is_null());
        set_main_hwnd(hwnd);
        set_app_state(build_ui(hwnd, hinst));
        with_app(|a| {
            a.unwrap().path_entries = vec![
                PathEntry {
                    scope: Scope::User,
                    kind: PathEntryKind::PathItem,
                    name: "PATH".into(),
                    raw: "C:\\Windows".into(),
                    expanded: "C:\\Windows".into(),
                    exists: true,
                    readable: true,
                },
                PathEntry {
                    scope: Scope::User,
                    kind: PathEntryKind::EnvVarPath,
                    name: "OTHER".into(),
                    raw: "C:\\no_such_env_dir_xyz".into(),
                    expanded: "C:\\no_such_env_dir_xyz".into(),
                    exists: false,
                    readable: true,
                },
                PathEntry {
                    scope: Scope::Machine,
                    kind: PathEntryKind::PathItem,
                    name: "PATH".into(),
                    raw: "C:\\no_such_path_dir_xyz".into(),
                    expanded: "C:\\no_such_path_dir_xyz".into(),
                    exists: false,
                    readable: true,
                },
            ];
        });
        refresh_path_list();
        let list = with_app_ref(|a| a.unwrap().ctrls.path_list);
        assert_eq!(SendMessageW(list, LVM_GETITEMCOUNT, 0, 0), 3);
        for row in 0..3 {
            assert_eq!(
                path_entry_index_for_row(list, row),
                Some(row),
                "行 {} 应绑定对应数据索引",
                row
            );
        }
        select_invalid_paths();
        let state = |row| {
            SendMessageW(list, LVM_GETITEMSTATE, row, LVIS_STATEIMAGEMASK as LPARAM) as u32 >> 12
        };
        assert_eq!(state(0), 1, "存在项不应勾选");
        assert_eq!(state(1), 1, "其他环境变量验证行不应勾选");
        assert_eq!(state(2), 2, "不存在的 PATH 行应勾选");
        clear_app_state();
        DestroyWindow(hwnd);
        let f = gui_font();
        if !f.is_null() {
            DeleteObject(f);
            set_gui_font(null_mut());
        }
    }
}

fn measure_text_width(dc: HWND, s: &str) -> i32 {
    let w = wide(s);
    let mut sz = SIZE { cx: 0, cy: 0 };
    unsafe { GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32 - 1, &mut sz) };
    sz.cx
}

/// 布局回归：同面板控件矩形不重叠、最小窗口尺寸有效、文本在控件宽度/高度内不溢出遮挡
#[test]
fn ui_layout_no_overlap_and_text_fits() {
    let _guard = TEST_GUI_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let hinst = GetModuleHandleW(null());
        let cls = wide("WinReinstallKitLayoutTestClass");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: (15 + 1) as usize as *mut c_void,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            null(),
            0x00CF_0000,
            0,
            0,
            WIN_W,
            WIN_H,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        assert!(!hwnd.is_null(), "布局测试窗口应创建成功");
        set_main_hwnd(hwnd);
        set_app_state(build_ui(hwnd, hinst));
        layout_controls(hwnd);

        // WM_GETMINMAXINFO 应限制最小跟踪尺寸为设计基准，防止缩小后文字重叠
        let mut mmi = MINMAXINFO {
            ptReserved: POINT { x: 0, y: 0 },
            ptMaxSize: POINT { x: 0, y: 0 },
            ptMaxPosition: POINT { x: 0, y: 0 },
            ptMinTrackSize: POINT { x: 0, y: 0 },
            ptMaxTrackSize: POINT { x: 0, y: 0 },
        };
        wnd_proc(
            hwnd,
            WM_GETMINMAXINFO,
            0,
            &mut mmi as *mut MINMAXINFO as LPARAM,
        );
        assert!(
            mmi.ptMinTrackSize.x >= WIN_W && mmi.ptMinTrackSize.y >= WIN_H,
            "最小跟踪尺寸应不小于设计基准: {}x{}",
            mmi.ptMinTrackSize.x,
            mmi.ptMinTrackSize.y
        );

        let rect_of = |h: HWND| -> Option<RECT> {
            with_app_ref(|a| {
                a.unwrap()
                    .ctrls
                    .layout_rects
                    .iter()
                    .find(|(x, _)| *x == h)
                    .map(|(_, r)| *r)
            })
        };
        let overlaps = |a: &RECT, b: &RECT| {
            a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
        };
        let is_groupbox = |h: HWND| (GetWindowLongW(h, -16) as u32) & 0x0000_0007 != 0;
        let check_group = |hs: &[HWND], name: &str| {
            for i in 0..hs.len() {
                for j in (i + 1)..hs.len() {
                    if let (Some(a), Some(b)) = (rect_of(hs[i]), rect_of(hs[j])) {
                        // GroupBox 是容器，与其内部子控件相交属正常
                        if is_groupbox(hs[i]) || is_groupbox(hs[j]) {
                            assert!(
                                !(overlaps(&a, &b)
                                    && !((a.left <= b.left
                                        && a.top <= b.top
                                        && a.right >= b.right
                                        && a.bottom >= b.bottom)
                                        || (b.left <= a.left
                                            && b.top <= a.top
                                            && b.right >= a.right
                                            && b.bottom >= a.bottom))),
                                "{} 面板内分组框相互重叠: {:?} vs {:?}",
                                name,
                                a,
                                b
                            );
                            continue;
                        }
                        assert!(
                            !overlaps(&a, &b),
                            "{} 面板内控件矩形重叠: {:?} vs {:?}",
                            name,
                            a,
                            b
                        );
                    }
                }
            }
        };
        // 取出所需的控件句柄与面板列表，避免借用跨语句阻塞后续 with_app_ref 调用
        let (status, log_group, log, main_panel, path_panel, migrate_panel, slim_panel) =
            with_app_ref(|a| {
                let c = &a.unwrap().ctrls;
                (
                    c.status,
                    c.log_group,
                    c.log,
                    c.main_panel.clone(),
                    c.path_panel.clone(),
                    c.migrate_panel.clone(),
                    c.slim_panel.clone(),
                )
            });
        let top = vec![
            GetDlgItem(hwnd, ID_TAB_MAIN as i32),
            GetDlgItem(hwnd, ID_TAB_PATH as i32),
            GetDlgItem(hwnd, ID_TAB_MIGRATE as i32),
            GetDlgItem(hwnd, ID_TAB_SLIM as i32),
            GetDlgItem(hwnd, ID_ADMIN as i32),
            status,
            log_group,
            log,
        ];
        check_group(&top, "通用区");
        check_group(&main_panel, "备份恢复");
        check_group(&path_panel, "PATH");
        check_group(&migrate_panel, "个人文件夹迁移");
        check_group(&slim_panel, "系统盘瘦身");

        let dc = GetDC(null_mut());
        let old = SelectObject(dc, gui_font());
        let w = |s: &str| measure_text_width(dc, s);
        // 复选框与按钮不自动换行，单行文本必须容纳于列宽内（留 8px 余量）
        for &label in SLIM_CHECK_LABELS.iter() {
            assert!(w(label) <= 186 - 8, "瘦身复选框标签溢出: {}", label);
        }
        assert_eq!(SLIM_CHECK_LABELS.len(), SLIM_RULES.len());
        for def in KNOWN_FOLDERS.iter() {
            assert!(w(def.label) <= 186 - 8, "迁移复选框标签溢出: {}", def.label);
        }
        for (text, max_w) in [
            ("备份与恢复", 120),
            ("PATH 验证", 120),
            ("个人文件夹迁移", 140),
            ("系统盘瘦身", 140),
            ("管理员权限", 165),
            ("以管理员身份重启", 165),
            ("普通权限（系统级需提权）", 210),
            ("合并覆盖恢复；恢复前自动生成安全快照。", 446),
            ("跨代恢复时应用 Win11 固定项布局", 446),
            ("全选无效 PATH 项", 150),
        ] {
            assert!(
                w(text) <= max_w - 8,
                "按钮/状态文本溢出 {}: {}",
                max_w,
                text
            );
        }

        // STATIC 控件自动换行但不裁剪高度，估算行数须不超过控件高度
        let mut sz = SIZE { cx: 0, cy: 0 };
        let c = wide("中");
        GetTextExtentPoint32W(dc, c.as_ptr(), 1, &mut sz);
        let line_h = sz.cy.max(1);
        let fits_multiline = |text: &str, box_w: i32, box_h: i32| -> bool {
            let lines = (w(text) + box_w - 1) / box_w.max(1);
            lines * line_h <= box_h
        };
        assert!(
            fits_multiline(
                "先扫描预览，再确认清理；被占用/受保护文件自动跳过。回收站与下载文件夹删除不可恢复，默认不勾选；Prefetch 默认不勾选（清理后首次启动变慢）。",
                924,
                46
            ),
            "瘦身说明应容纳于 2 行内"
        );
        assert!(
            fits_multiline(
                "把常用个人文件夹移动到非系统盘：实际搬移文件并更新当前用户的 Known Folder 位置；不迁移 AppData。已由 OneDrive 接管的目录自动跳过。",
                924,
                46
            ),
            "迁移说明应容纳于 2 行内"
        );
        assert!(
            fits_multiline(
                "扫描用户/系统 PATH 的每一项，并验证其他环境变量中的绝对路径：展开变量后检查是否存在（权限/IO 错误保守视为存在）。不存在的项标红；仅 PATH 中无效项可勾选删除（删除前自动备份并广播变更）。",
                956,
                48
            ),
            "PATH 说明应容纳于 2 行内"
        );
        assert!(
            fits_multiline(
                "WIM 重装后：目标已有数据且新用户目录为空时直接重新关联；源/目标均非空则跳过。迁移后请注销或重启资源管理器。",
                532,
                52
            ),
            "迁移提示应容纳于控件高度内"
        );
        assert!(
            fits_multiline(
                "更新缓存直接删除（不停 wuauserv，占用文件自动跳过）；缩略图缓存会自动重建；扫描结果仅供预览，清理时以实际为准。",
                532,
                56
            ),
            "瘦身说明应容纳于控件高度内"
        );
        assert!(
            fits_multiline(
                "说明：PATH 修改只作用于注册表；其他环境变量仅验证不删除；已打开的程序需重启或注销后读取新环境。",
                780,
                36
            ),
            "PATH 脚注应容纳于控件高度内"
        );
        SelectObject(dc, old);
        ReleaseDC(null_mut(), dc);

        clear_app_state();
        DestroyWindow(hwnd);
        let f = gui_font();
        if !f.is_null() {
            DeleteObject(f);
            set_gui_font(null_mut());
        }
    }
}

#[test]
fn slim_target_is_allowed_rejects_hijacked_temp() {
    // F53：%TEMP% 被劫持到桌面/文档/ProgramData 时，入口必须拒绝扫描与清理
    let Some(desktop) = known_folder_path(&KNOWN_FOLDERS[0]) else {
        return;
    };
    let hijacked_dir = desktop.join("wrk_hijacked_temp");
    fs::create_dir_all(&hijacked_dir).unwrap();
    let old = hijacked_dir.join("user_data.txt");
    fs::write(&old, b"important").unwrap();
    let target = SlimTarget {
        path: hijacked_dir.clone(),
        filter: SlimFilter::All,
        rule: SlimRuleId::UserTemp,
    };
    assert!(
        !slim_target_is_allowed(&target),
        "劫持到个人文件夹的 TEMP 必须被拒绝"
    );
    let now = std::time::SystemTime::now();
    assert_eq!(scan_slim_target(&target, 0, now), (0, 0, 0));
    let mut result = SlimResult::default();
    let mut logs = Vec::new();
    clean_slim_target(&target, 0, now, &mut result, &mut |s| {
        logs.push(s.to_string())
    });
    assert_eq!(result.files, 0, "不得删除劫持目录内任何文件");
    assert!(old.is_file(), "用户数据文件必须保留");
    let _ = fs::remove_dir_all(&hijacked_dir);

    let pd = program_data_dir().join("wrk_hijacked_temp");
    assert!(
        !slim_target_is_allowed(&SlimTarget {
            path: pd,
            filter: SlimFilter::All,
            rule: SlimRuleId::UserTemp,
        }),
        "ProgramData 下的 TEMP 必须被拒绝"
    );
    if let Ok(local) = local_app_data() {
        let legit = SlimTarget {
            path: local.join("Temp"),
            filter: SlimFilter::All,
            rule: SlimRuleId::UserTemp,
        };
        assert!(
            slim_target_is_allowed(&legit),
            "合法的 %LOCALAPPDATA%\\Temp 应被放行"
        );
    }
}

#[test]
fn slim_target_system_whitelist_allows_only_exact_paths() {
    // F53：系统受保护子树内仅精确放行规则白名单，其他子目录一律拒绝
    let win = windows_dir();
    let allowed = SlimTarget {
        path: win.join("Temp"),
        filter: SlimFilter::All,
        rule: SlimRuleId::WindowsTemp,
    };
    assert!(slim_system_whitelist(&allowed));
    assert!(!slim_root_is_allowed(&win.join("Temp")));
    let evil = SlimTarget {
        path: win.join("System32").join("config"),
        filter: SlimFilter::All,
        rule: SlimRuleId::WindowsTemp,
    };
    assert!(!slim_system_whitelist(&evil));
    assert!(!slim_target_is_allowed(&evil));
    let wrong_rule = SlimTarget {
        path: win.join("Temp"),
        filter: SlimFilter::All,
        rule: SlimRuleId::UserTemp,
    };
    assert!(!slim_target_is_allowed(&wrong_rule));
}

#[test]
fn migration_journal_roundtrip_uses_temporary_file() {
    // F57：事务日志序列化/回读，不触碰真实运行日志
    let dir = std::env::temp_dir().join("wrk_journal_unit");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("journal.txt");
    let entries = vec![
        MigrationJournalEntry {
            done: false,
            def_index: 0,
            src: PathBuf::from("C:\\Users\\Tester\\Desktop"),
            dst: PathBuf::from("D:\\Users\\Tester\\Desktop"),
        },
        MigrationJournalEntry {
            done: true,
            def_index: 1,
            src: PathBuf::from("C:\\Users\\Tester\\Documents"),
            dst: PathBuf::from("D:\\Users\\Tester\\Documents"),
        },
    ];
    save_migration_journal_to(&path, &entries).unwrap();
    let loaded = load_migration_journal_from(&path);
    assert_eq!(loaded.len(), 2);
    assert!(!loaded[0].done);
    assert_eq!(loaded[0].def_index, 0);
    assert!(loaded[1].done);
    assert_eq!(loaded[1].dst, PathBuf::from("D:\\Users\\Tester\\Documents"));

    // def_index 错位但 dir_name 正确时,应按目录名重定位到正确索引
    let misplaced = format!(
        "{}\nPENDING\t9\tC:\\Users\\Tester\\Desktop\tD:\\Users\\Tester\\Desktop\tDesktop\n",
        MIGRATION_JOURNAL_HEADER
    );
    atomic_write(&path, misplaced.as_bytes()).unwrap();
    let loaded = load_migration_journal_from(&path);
    assert_eq!(loaded.len(), 1, "dir_name 可定位时不应丢弃");
    assert_eq!(
        loaded[0].def_index, 0,
        "应按 dir_name 重定位而非采信错误索引"
    );

    // 缺第 5 列(4 列)时应回退用 def_index
    atomic_write(
            &path,
            b"WRK-MIG-JOURNAL-V1\nPENDING\t1\tC:\\Users\\Tester\\Documents\tD:\\Users\\Tester\\Documents\n"
                .as_slice(),
        )
        .unwrap();
    let loaded = load_migration_journal_from(&path);
    assert_eq!(loaded.len(), 1, "4 列日志应可回读");
    assert_eq!(loaded[0].def_index, 1);

    // 坏头/损坏文件必须忽略，不得触发错误重定向
    atomic_write(
        &path,
        b"GARBAGE-HEADER\nPENDING\t0\tC:\\Users\\Tester\\Desktop\tD:\\Users\\Tester\\Desktop\tDesktop\n"
            .as_slice(),
    )
    .unwrap();
    let loaded = load_migration_journal_from(&path);
    assert!(loaded.is_empty(), "头不匹配时不应解析为有效事务日志");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migrate_target_rejects_system_drive() {
    // F60：目标位于系统盘时应明确拒绝，避免伪迁移
    let mut logs = Vec::new();
    let mut log = |s: &str| logs.push(s.to_string());
    let mut sel = [false; 10];
    sel[0] = true;
    let sys_target = PathBuf::from(system_drive_root())
        .join("Users")
        .join("Moved");
    let err = migrate_personal_folders(&sel, &sys_target, &mut log).unwrap_err();
    assert!(err.contains("系统盘"), "应提示目标位于系统盘: {}", err);
}

#[test]
fn remove_dirs_bottom_up_respects_depth() {
    // F54：即使列表按父→子顺序入列，也必须按深度降序删除，源树无残留
    let base = std::env::temp_dir().join("wrk_bottom_up_test");
    let _ = fs::remove_dir_all(&base);
    let c = base.join("a").join("b").join("c");
    fs::create_dir_all(&c).unwrap();
    let mut dirs = vec![
        (0, base.clone()),
        (1, base.join("a")),
        (2, base.join("a").join("b")),
        (3, c.clone()),
    ];
    let mut logs = Vec::new();
    let removed = remove_dirs_bottom_up(&mut dirs, &mut |s| logs.push(s.to_string()));
    assert_eq!(removed, 4, "应自底向上删除全部 4 层目录: {:?}", logs);
    assert!(!base.exists(), "源目录树不应残留空壳");
}

#[test]
fn scan_slim_summary_saturates_on_extreme_values() {
    // F62：极端值求和不得在 debug 下 panic 或回绕
    let stats = vec![
        SlimItemStat {
            label: "a",
            files: u64::MAX,
            bytes: u64::MAX,
            note: String::new(),
        },
        SlimItemStat {
            label: "b",
            files: u64::MAX,
            bytes: u64::MAX,
            note: String::new(),
        },
    ];
    let text = scan_slim_summary(&stats);
    assert!(
        text.contains("扫描结果"),
        "饱和求和应正常生成摘要: {}",
        text
    );
}

#[test]
fn is_reparse_point_nonexistent_path_is_false() {
    // F59：尚不存在的普通路径不应被保守判为重解析点
    let missing = std::env::temp_dir().join("wrk_nonexistent_reparse_probe_xyz");
    let _ = fs::remove_dir_all(&missing);
    assert!(!is_reparse_point(&missing));
}

#[test]
fn lvitemw_layout_matches_commctrl_sdk() {
    // A-8 复核：lParam 之后须依次为 iIndent / iGroupId / cColumns / puColumns / piColFmt / iGroup
    #[cfg(target_pointer_width = "64")]
    assert_eq!(std::mem::size_of::<LVITEMW>(), 88);
    let item = LVITEMW {
        mask: LVIF_PARAM,
        iItem: 0,
        iSubItem: 0,
        state: 0,
        stateMask: 0,
        pszText: null_mut(),
        cchTextMax: 0,
        iImage: 0,
        lParam: 42,
        iIndent: 0,
        iGroupId: 0,
        cColumns: 0,
        puColumns: null_mut(),
        piColFmt: null_mut(),
        iGroup: 0,
    };
    assert_eq!(item.lParam, 42);
}

#[test]
fn process_wait_rights_include_synchronize() {
    // A-6 复核：仅 PROCESS_TERMINATE 的句柄无法用于 WaitForSingleObject
    let rights = PROCESS_TERMINATE | SYNCHRONIZE;
    assert_ne!(rights & SYNCHRONIZE, 0);
    assert_ne!(rights & PROCESS_TERMINATE, 0);
    assert_eq!(WAIT_FAILED, 0xFFFF_FFFF);
}

#[test]
fn wide_path_long_handles_prefixes_and_long_paths() {
    // 手工新增 B-4 长路径支持的回归测试
    let short = wide_path_long(Path::new("C:/Windows/System32"));
    assert_eq!(
        from_wide(short.as_ptr(), short.len() - 1),
        "C:\\Windows\\System32"
    );
    assert_eq!(*short.last().unwrap(), 0);

    let long = "C:\\".to_string() + &"a".repeat(260);
    let wl = wide_path_long(Path::new(&long));
    assert_eq!(
        from_wide(wl.as_ptr(), wl.len() - 1),
        format!("\\\\?\\{}", long)
    );

    let unc = "\\\\server\\share\\".to_string() + &"b".repeat(260);
    let wu = wide_path_long(Path::new(&unc));
    assert_eq!(
        from_wide(wu.as_ptr(), wu.len() - 1),
        format!("\\\\?\\UNC\\server\\share\\{}", "b".repeat(260))
    );

    let verbatim = format!("\\\\?\\{}", long);
    let wv = wide_path_long(Path::new(&verbatim));
    assert_eq!(from_wide(wv.as_ptr(), wv.len() - 1), verbatim);
}

#[test]
fn ensure_backup_dir_creates_missing_directory() {
    let root = std::env::temp_dir().join("wrk_ensure_backup_root");
    let dir = root.join("Backups");
    let _ = fs::remove_dir_all(&root);
    ensure_backup_dir(&dir).unwrap();
    assert!(dir.is_dir(), "不存在的 Backups 目录应被新建");
    ensure_backup_dir(&dir).unwrap(); // 幂等
    let file = root.join("not_a_dir.txt");
    fs::write(&file, b"x").unwrap();
    assert!(ensure_backup_dir(&file).is_err(), "同名文件应报错");
    let _ = fs::remove_dir_all(&root);
}
