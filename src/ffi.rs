//! Win32 FFI 声明、结构体与宽字符底层工具

use std::ffi::c_void;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null;
use std::ptr::null_mut;

// ============================================================================
// Win32 FFI 声明（全部为 Windows 系统 DLL）
// ============================================================================

pub(crate) type HWND = *mut c_void;
pub(crate) type HINSTANCE = *mut c_void;
pub(crate) type HKEY = *mut c_void;
pub(crate) type HMENU = *mut c_void;
pub(crate) type HFONT = *mut c_void;
pub(crate) type WPARAM = usize;
pub(crate) type LPARAM = isize;
pub(crate) type LRESULT = isize;

pub(crate) const HKEY_CURRENT_USER: HKEY = 0x8000_0001_u32 as i32 as isize as *mut c_void;
pub(crate) const HKEY_LOCAL_MACHINE: HKEY = 0x8000_0002_u32 as i32 as isize as *mut c_void;
pub(crate) const KEY_READ: u32 = 0x0002_0019;
pub(crate) const KEY_ALL_ACCESS: u32 = 0x000F_003F;
pub(crate) const REG_SZ: u32 = 1;
pub(crate) const REG_EXPAND_SZ: u32 = 2;
pub(crate) const REG_BINARY: u32 = 3;
pub(crate) const ERROR_SUCCESS: i32 = 0;
pub(crate) const ERROR_NO_MORE_ITEMS: i32 = 259;
pub(crate) const ERROR_MORE_DATA: i32 = 234;
pub(crate) const ERROR_FILE_NOT_FOUND: i32 = 2;
pub(crate) const ERROR_PATH_NOT_FOUND: i32 = 3;
pub(crate) const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;

/// Windows SDK objbase.h: COINIT_APARTMENTTHREADED = 0x2（STA，Shell 对话框与 Known Folder API 要求）
pub(crate) const COINIT_APARTMENTTHREADED: u32 = 0x2;
/// Win32 MAX_PATH：SHSetKnownFolderPath 等传统 Shell API 的路径长度上限
pub(crate) const MAX_PATH_LEN: usize = 260;

pub(crate) const HWND_BROADCAST: HWND = 0xFFFF_usize as *mut c_void;
pub(crate) const WM_SETTINGCHANGE: u32 = 0x001A;
pub(crate) const SMTO_ABORTIFHUNG: u32 = 0x0002;

pub(crate) const WS_EX_CLIENTEDGE: u32 = 0x0000_0200;
pub(crate) const WS_CHILD: u32 = 0x4000_0000;
pub(crate) const WS_VISIBLE: u32 = 0x1000_0000;
pub(crate) const WS_TABSTOP: u32 = 0x0001_0000;
pub(crate) const WS_GROUP: u32 = 0x0002_0000;
pub(crate) const WS_BORDER: u32 = 0x0080_0000;
pub(crate) const WS_VSCROLL: u32 = 0x0020_0000;
pub(crate) const BS_AUTOCHECKBOX: u32 = 0x0000_0003;
pub(crate) const BS_GROUPBOX: u32 = 0x0000_0007;
pub(crate) const ES_MULTILINE: u32 = 0x0000_0004;
pub(crate) const ES_READONLY: u32 = 0x0000_0800;
pub(crate) const ES_AUTOVSCROLL: u32 = 0x0000_0040;
pub(crate) const SS_LEFT: u32 = 0x0000_0000;
pub(crate) const SWP_NOZORDER: u32 = 0x0000_0004;
pub(crate) const SWP_NOACTIVATE: u32 = 0x0000_0010;
pub(crate) const ERROR_ALREADY_EXISTS: u32 = 183;
pub(crate) const SW_SHOW: i32 = 5;
pub(crate) const SW_HIDE: i32 = 0;
pub(crate) const WM_SETFONT: u32 = 0x0030;
pub(crate) const WM_SETTEXT: u32 = 0x000C;
pub(crate) const WM_COMMAND: u32 = 0x0111;
pub(crate) const WM_NOTIFY: u32 = 0x004E;
pub(crate) const WM_SIZE: u32 = 0x0005;
pub(crate) const WM_GETMINMAXINFO: u32 = 0x0024;
pub(crate) const WM_DESTROY: u32 = 0x0002;
pub(crate) const WM_CLOSE: u32 = 0x0010;
/// Per-Monitor V2：窗口 DPI 变化通知（wParam 低 16 位为新 DPI X，lParam 为建议矩形指针）
pub(crate) const WM_DPICHANGED: u32 = 0x02E0;
// WM_APP(0x8000) 到 0xBFFF 是应用私有消息区,仅经 PostMessageW 投递本进程窗口,
// 与其他软件不冲突,无需避让
pub(crate) const WM_APP_LOG: u32 = 0x8000; // WM_APP + 0
pub(crate) const WM_APP_DONE: u32 = 0x8001; // WM_APP + 1
pub(crate) const EM_SETSEL: u32 = 0x00B1;
pub(crate) const EM_REPLACESEL: u32 = 0x00C2;
pub(crate) const EM_SCROLLCARET: u32 = 0x00B7;
pub(crate) const EM_SETLIMITTEXT: u32 = 0x00C5;
pub(crate) const MB_YESNO: u32 = 0x0000_0004;
pub(crate) const MB_ICONERROR: u32 = 0x0000_0010;
pub(crate) const MB_ICONWARNING: u32 = 0x0000_0030;
pub(crate) const MB_ICONINFORMATION: u32 = 0x0000_0040;
pub(crate) const IDYES: i32 = 6;
pub(crate) const DEFAULT_CHARSET: u32 = 1;
pub(crate) const OUT_TT_PRECIS: u32 = 4;
pub(crate) const CLIP_DEFAULT_PRECIS: u32 = 0;
pub(crate) const CLEARTYPE_QUALITY: u32 = 5;
pub(crate) const DEFAULT_PITCH: u32 = 0;

// ListView 常量
pub(crate) const LVM_FIRST: u32 = 0x1000;
pub(crate) const LVM_GETITEMCOUNT: u32 = LVM_FIRST + 4;
pub(crate) const LVM_DELETEALLITEMS: u32 = LVM_FIRST + 9;
pub(crate) const LVM_SETITEMSTATE: u32 = LVM_FIRST + 43;
pub(crate) const LVM_GETITEMSTATE: u32 = LVM_FIRST + 44;
pub(crate) const LVM_INSERTITEMW: u32 = LVM_FIRST + 77;
pub(crate) const LVM_SETITEMTEXTW: u32 = LVM_FIRST + 76;
pub(crate) const LVM_GETITEMW: u32 = LVM_FIRST + 75;
pub(crate) const LVM_INSERTCOLUMNW: u32 = LVM_FIRST + 97;
pub(crate) const LVM_SETEXTENDEDLISTVIEWSTYLE: u32 = LVM_FIRST + 54;
pub(crate) const LVCF_FMT: u32 = 0x0001;
pub(crate) const LVCF_WIDTH: u32 = 0x0002;
pub(crate) const LVCF_TEXT: u32 = 0x0004;
pub(crate) const LVIF_TEXT: u32 = 0x0001;
pub(crate) const LVIF_PARAM: u32 = 0x0004;
pub(crate) const LVIS_STATEIMAGEMASK: u32 = 0xF000;
pub(crate) const LVS_REPORT: u32 = 0x0000_0001;
pub(crate) const LVS_SINGLESEL: u32 = 0x0000_0004;
pub(crate) const LVS_EX_CHECKBOXES: u32 = 0x0000_0004;
pub(crate) const LVS_EX_FULLROWSELECT: u32 = 0x0000_0020;
pub(crate) const LVS_EX_GRIDLINES: u32 = 0x0000_0001;
pub(crate) const NM_CUSTOMDRAW: u32 = 0xFFFF_FFF4; // -12
pub(crate) const CDDS_PREPAINT: u32 = 0x0000_0000;
pub(crate) const CDDS_ITEMPREPAINT: u32 = 0x0001_0000;
pub(crate) const CDRF_DODEFAULT: u32 = 0x0000_0000;
pub(crate) const CDRF_NEWFONT: u32 = 0x0000_0002;
pub(crate) const CDRF_NOTIFYITEMDRAW: u32 = 0x0000_0020;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct POINT {
    pub(crate) x: i32,
    pub(crate) y: i32,
}

#[cfg(test)]
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct SIZE {
    pub(crate) cx: i32,
    pub(crate) cy: i32,
}

#[repr(C)]
pub(crate) struct MINMAXINFO {
    pub(crate) ptReserved: POINT,
    pub(crate) ptMaxSize: POINT,
    pub(crate) ptMaxPosition: POINT,
    pub(crate) ptMinTrackSize: POINT,
    pub(crate) ptMaxTrackSize: POINT,
}

#[repr(C)]
pub(crate) struct MSG {
    pub(crate) hwnd: HWND,
    pub(crate) message: u32,
    pub(crate) wParam: WPARAM,
    pub(crate) lParam: LPARAM,
    pub(crate) time: u32,
    pub(crate) pt: POINT,
}

#[repr(C)]
pub(crate) struct WNDCLASSEXW {
    pub(crate) cbSize: u32,
    pub(crate) style: u32,
    pub(crate) lpfnWndProc: Option<unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT>,
    pub(crate) cbClsExtra: i32,
    pub(crate) cbWndExtra: i32,
    pub(crate) hInstance: HINSTANCE,
    pub(crate) hIcon: HWND,
    pub(crate) hCursor: HWND,
    pub(crate) hbrBackground: HWND,
    pub(crate) lpszMenuName: *const u16,
    pub(crate) lpszClassName: *const u16,
    pub(crate) hIconSm: HWND,
}

#[repr(C)]
pub(crate) struct INITCOMMONCONTROLSEX {
    pub(crate) dwSize: u32,
    pub(crate) dwICC: u32,
}

#[repr(C)]
pub(crate) struct LVCOLUMNW {
    pub(crate) mask: u32,
    pub(crate) fmt: i32,
    pub(crate) cx: i32,
    pub(crate) pszText: *mut u16,
    pub(crate) cchTextMax: i32,
    pub(crate) iSubItem: i32,
    pub(crate) iImage: i32,
    pub(crate) iOrder: i32,
    pub(crate) cxMin: i32,
    pub(crate) cxDefault: i32,
    pub(crate) cxIdeal: i32,
}

/// 按 SDK commctrl.h 完整定义（尾部 puColumns / piColFmt / iGroup 为占位空值，
/// 本工程仅使用前部字段，补全后与 API 端结构尺寸一致，避免按指针访问越界）
#[repr(C)]
pub(crate) struct LVITEMW {
    pub(crate) mask: u32,
    pub(crate) iItem: i32,
    pub(crate) iSubItem: i32,
    pub(crate) state: u32,
    pub(crate) stateMask: u32,
    pub(crate) pszText: *mut u16,
    pub(crate) cchTextMax: i32,
    pub(crate) iImage: i32,
    pub(crate) lParam: LPARAM,
    pub(crate) iIndent: i32,
    pub(crate) iGroupId: i32,
    pub(crate) cColumns: u32,
    pub(crate) puColumns: *mut i32,
    pub(crate) piColFmt: *mut i32,
    pub(crate) iGroup: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct RECT {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

#[repr(C)]
pub(crate) struct NMHDR {
    pub(crate) hwndFrom: HWND,
    pub(crate) idFrom: usize,
    pub(crate) code: u32,
}

/// 按 SDK commctrl.h 的 NMLVCUSTOMDRAW 定义（内嵌 NMCUSTOMDRAW + ListView 附加字段）。
/// 此前 clrTextBk 之后的字段被误命名为 iItemLevel/bRTL（那是 TREEVIEW 的布局），
/// 实际应为 iSubItem/dwItemType，现按 SDK 名称与顺序补全
#[repr(C)]
pub(crate) struct NMLVCUSTOMDRAW {
    pub(crate) hdr: NMHDR,
    pub(crate) dwDrawStage: u32,
    // SDK 中此处为 HDC，与 HWND 同为句柄指针，本工程共用类型别名
    pub(crate) hdc: HWND,
    pub(crate) rc: RECT,
    pub(crate) dwItemSpec: usize,
    pub(crate) uItemState: u32,
    pub(crate) lItemlParam: LPARAM,
    pub(crate) clrText: u32,
    pub(crate) clrTextBk: u32,
    pub(crate) iSubItem: i32,
    pub(crate) dwItemType: u32,
    pub(crate) clrFace: u32,
    pub(crate) iIconEffect: i32,
    pub(crate) iIconPhase: i32,
    pub(crate) iPartId: i32,
    pub(crate) iStateId: i32,
    pub(crate) rcText: RECT,
    pub(crate) uAlign: u32,
}

#[repr(C)]
pub(crate) struct BROWSEINFOW {
    pub(crate) hwndOwner: HWND,
    pub(crate) pidlRoot: *mut c_void,
    pub(crate) pszDisplayName: *mut u16,
    pub(crate) lpszTitle: *const u16,
    pub(crate) ulFlags: u32,
    // BFFCALLBACK 原型：int CALLBACK(HWND hwnd, UINT uMsg, LPARAM lParam, LPARAM lpData)，返回 int(i32)
    pub(crate) lpfn: Option<unsafe extern "system" fn(HWND, u32, LPARAM, LPARAM) -> i32>,
    pub(crate) lParam: LPARAM,
    pub(crate) iImage: i32,
}

#[repr(C)]
pub(crate) struct SHQUERYRBINFO {
    pub(crate) cbSize: u32,
    pub(crate) i64Size: i64,
    pub(crate) i64NumItems: i64,
}

#[repr(C)]
pub(crate) struct PROCESSENTRY32W {
    pub(crate) dwSize: u32,
    pub(crate) cntUsage: u32,
    pub(crate) th32ProcessID: u32,
    pub(crate) th32DefaultHeapID: usize,
    pub(crate) th32ModuleID: u32,
    pub(crate) cntThreads: u32,
    pub(crate) th32ParentProcessID: u32,
    pub(crate) pcPriClassBase: i32,
    pub(crate) dwFlags: u32,
    // SDK shutil.h: szExeFile 为 MAX_PATH(260) WCHAR;读取时需截取到首个 NUL
    pub(crate) szExeFile: [u16; 260],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FILETIME {
    pub(crate) dwLowDateTime: u32,
    pub(crate) dwHighDateTime: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct GUID {
    pub(crate) data1: u32,
    pub(crate) data2: u16,
    pub(crate) data3: u16,
    pub(crate) data4: [u8; 8],
}

impl GUID {
    pub(crate) const fn new(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Self {
        GUID {
            data1,
            data2,
            data3,
            data4,
        }
    }
}

pub(crate) const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
pub(crate) const PROCESS_TERMINATE: u32 = 0x0001;
pub(crate) const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;
pub(crate) const MOVEFILE_COPY_ALLOWED: u32 = 0x0000_0002;
pub(crate) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
pub(crate) const SHERB_NOCONFIRMATION: u32 = 0x0000_0001;
pub(crate) const SHERB_NOPROGRESSUI: u32 = 0x0000_0002;
pub(crate) const SHERB_NOSOUND: u32 = 0x0000_0004;
pub(crate) const INVALID_HANDLE_VALUE: HWND = (-1isize) as *mut c_void;

// 文件属性与时间戳保留相关常量
pub(crate) const FILE_ATTRIBUTE_READONLY: u32 = 0x0000_0001;
pub(crate) const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
pub(crate) const FILE_ATTRIBUTE_SYSTEM: u32 = 0x0000_0004;
pub(crate) const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
pub(crate) const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x0000_0020;
pub(crate) const FILE_ATTRIBUTE_NOT_CONTENT_INDEXED: u32 = 0x0000_2000;
// 备份时允许保留的属性掩码（排除压缩/加密/重解析点/脱机等设备相关标志）
pub(crate) const PRESERVABLE_FILE_ATTRS: u32 = FILE_ATTRIBUTE_READONLY
    | FILE_ATTRIBUTE_HIDDEN
    | FILE_ATTRIBUTE_SYSTEM
    | FILE_ATTRIBUTE_ARCHIVE
    | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED;
pub(crate) const GENERIC_READ: u32 = 0x8000_0000;
pub(crate) const GENERIC_WRITE: u32 = 0x4000_0000;
pub(crate) const FILE_SHARE_READ: u32 = 0x0000_0001;
pub(crate) const FILE_SHARE_WRITE: u32 = 0x0000_0002;
pub(crate) const FILE_SHARE_DELETE: u32 = 0x0000_0004;
pub(crate) const OPEN_EXISTING: u32 = 3;
pub(crate) const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
pub(crate) const WAIT_OBJECT_0: u32 = 0x0000_0000;
pub(crate) const WAIT_TIMEOUT: u32 = 0x0000_0102;
pub(crate) const WAIT_FAILED: u32 = 0xFFFF_FFFF;
/// WaitForSingleObject 等待进程对象退出所需的访问权限
pub(crate) const SYNCHRONIZE: u32 = 0x0010_0000;
pub(crate) const LOGPIXELSX: i32 = 88;

#[link(name = "kernel32")]
unsafe extern "system" {
    pub(crate) fn GetModuleHandleW(lpModuleName: *const u16) -> HINSTANCE;
    pub(crate) fn CreateToolhelp32Snapshot(dwFlags: u32, th32ProcessID: u32) -> HWND;
    pub(crate) fn Process32FirstW(hSnapshot: HWND, lppe: *mut PROCESSENTRY32W) -> i32;
    pub(crate) fn Process32NextW(hSnapshot: HWND, lppe: *mut PROCESSENTRY32W) -> i32;
    pub(crate) fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> HWND;
    pub(crate) fn TerminateProcess(hProcess: HWND, uExitCode: u32) -> i32;
    pub(crate) fn WaitForSingleObject(hHandle: HWND, dwMilliseconds: u32) -> u32;
    pub(crate) fn GetCurrentProcess() -> HWND;
    pub(crate) fn CloseHandle(hObject: HWND) -> i32;
    pub(crate) fn OpenProcessToken(
        ProcessHandle: HWND,
        DesiredAccess: u32,
        TokenHandle: *mut HWND,
    ) -> i32;
    pub(crate) fn GetTokenInformation(
        TokenHandle: HWND,
        TokenInformationClass: u32,
        TokenInformation: *mut c_void,
        TokenInformationLength: u32,
        ReturnLength: *mut u32,
    ) -> i32;
    pub(crate) fn ExpandEnvironmentStringsW(lpSrc: *const u16, lpDst: *mut u16, nSize: u32) -> u32;
    pub(crate) fn GetComputerNameW(lpBuffer: *mut u16, lpnSize: *mut u32) -> i32;
    pub(crate) fn FormatMessageW(
        dwFlags: u32,
        lpSource: *const c_void,
        dwMessageId: u32,
        dwLanguageId: u32,
        lpBuffer: *mut u16,
        nSize: u32,
        Arguments: *mut c_void,
    ) -> u32;
    pub(crate) fn GetProcAddress(hModule: HINSTANCE, lpProcName: *const i8) -> *mut c_void;
    pub(crate) fn GetFileAttributesW(lpFileName: *const u16) -> u32;
    pub(crate) fn SetFileAttributesW(lpFileName: *const u16, dwFileAttributes: u32) -> i32;
    pub(crate) fn CreateFileW(
        lpFileName: *const u16,
        dwDesiredAccess: u32,
        dwShareMode: u32,
        lpSecurityAttributes: *const c_void,
        dwCreationDisposition: u32,
        dwFlagsAndAttributes: u32,
        hTemplateFile: HWND,
    ) -> HWND;
    pub(crate) fn GetFileTime(
        hFile: HWND,
        lpCreationTime: *mut FILETIME,
        lpLastAccessTime: *mut FILETIME,
        lpLastWriteTime: *mut FILETIME,
    ) -> i32;
    pub(crate) fn SetFileTime(
        hFile: HWND,
        lpCreationTime: *const FILETIME,
        lpLastAccessTime: *const FILETIME,
        lpLastWriteTime: *const FILETIME,
    ) -> i32;
    pub(crate) fn MoveFileExW(
        lpExistingFileName: *const u16,
        lpNewFileName: *const u16,
        dwFlags: u32,
    ) -> i32;
    pub(crate) fn GetLastError() -> u32;
    pub(crate) fn GetDiskFreeSpaceExW(
        lpDirectoryName: *const u16,
        lpFreeBytesAvailableToCaller: *mut u64,
        lpTotalNumberOfBytes: *mut u64,
        lpTotalNumberOfFreeBytes: *mut u64,
    ) -> i32;
    pub(crate) fn GetVolumePathNameW(
        lpszFileName: *const u16,
        lpszVolumePathName: *mut u16,
        cchBufferLength: u32,
    ) -> i32;
    pub(crate) fn GetWindowsDirectoryW(lpBuffer: *mut u16, uSize: u32) -> u32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    pub(crate) fn RegOpenKeyExW(
        hKey: HKEY,
        lpSubKey: *const u16,
        ulOptions: u32,
        samDesired: u32,
        phkResult: *mut HKEY,
    ) -> i32;
    pub(crate) fn RegCreateKeyExW(
        hKey: HKEY,
        lpSubKey: *const u16,
        Reserved: u32,
        lpClass: *const u16,
        dwOptions: u32,
        samDesired: u32,
        lpSecurityAttributes: *const c_void,
        phkResult: *mut HKEY,
        lpdwDisposition: *mut u32,
    ) -> i32;
    pub(crate) fn RegCloseKey(hKey: HKEY) -> i32;
    pub(crate) fn RegQueryValueExW(
        hKey: HKEY,
        lpValueName: *const u16,
        lpReserved: *mut u32,
        lpType: *mut u32,
        lpData: *mut u8,
        lpcbData: *mut u32,
    ) -> i32;
    pub(crate) fn RegSetValueExW(
        hKey: HKEY,
        lpValueName: *const u16,
        dwReserved: u32,
        dwType: u32,
        lpData: *const u8,
        cbData: u32,
    ) -> i32;
    pub(crate) fn RegEnumKeyExW(
        hKey: HKEY,
        dwIndex: u32,
        lpName: *mut u16,
        lpcchName: *mut u32,
        lpReserved: *mut u32,
        lpClass: *mut u16,
        lpcchClass: *mut u32,
        lpftLastWriteTime: *mut FILETIME,
    ) -> i32;
    pub(crate) fn RegEnumValueW(
        hKey: HKEY,
        dwIndex: u32,
        lpValueName: *mut u16,
        lpcchValueName: *mut u32,
        lpReserved: *mut u32,
        lpType: *mut u32,
        lpData: *mut u8,
        lpcbData: *mut u32,
    ) -> i32;
    pub(crate) fn RegDeleteTreeW(hKey: HKEY, lpSubKey: *const u16) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    pub(crate) fn CreateMutexW(
        lpMutexAttributes: *mut c_void,
        bInitialOwner: i32,
        lpName: *const u16,
    ) -> HWND;
    pub(crate) fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> u16;
    pub(crate) fn CreateWindowExW(
        dwExStyle: u32,
        lpClassName: *const u16,
        lpWindowName: *const u16,
        dwStyle: u32,
        x: i32,
        y: i32,
        nWidth: i32,
        nHeight: i32,
        hWndParent: HWND,
        hMenu: HMENU,
        hInstance: HINSTANCE,
        lpParam: *mut c_void,
    ) -> HWND;
    pub(crate) fn ShowWindow(hWnd: HWND, nCmdShow: i32) -> i32;
    pub(crate) fn UpdateWindow(hWnd: HWND) -> i32;
    pub(crate) fn DestroyWindow(hWnd: HWND) -> i32;
    pub(crate) fn IsWindow(hWnd: HWND) -> i32;
    pub(crate) fn IsDialogMessageW(hDlg: HWND, lpMsg: *mut MSG) -> i32;
    pub(crate) fn GetMessageW(
        lpMsg: *mut MSG,
        hWnd: HWND,
        wMsgFilterMin: u32,
        wMsgFilterMax: u32,
    ) -> i32;
    pub(crate) fn TranslateMessage(lpMsg: *const MSG) -> i32;
    pub(crate) fn DispatchMessageW(lpMsg: *const MSG) -> LRESULT;
    pub(crate) fn PostQuitMessage(nExitCode: i32);
    pub(crate) fn DefWindowProcW(hWnd: HWND, Msg: u32, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub(crate) fn SendMessageW(hWnd: HWND, Msg: u32, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub(crate) fn SendMessageTimeoutW(
        hWnd: HWND,
        Msg: u32,
        wParam: WPARAM,
        lParam: LPARAM,
        fuFlags: u32,
        uTimeout: u32,
        lpdwResult: *mut usize,
    ) -> isize;
    pub(crate) fn MessageBoxW(
        hWnd: HWND,
        lpText: *const u16,
        lpCaption: *const u16,
        uType: u32,
    ) -> i32;
    pub(crate) fn GetSystemMetrics(nIndex: i32) -> i32;
    pub(crate) fn GetWindowTextW(hWnd: HWND, lpString: *mut u16, nMaxCount: i32) -> i32;
    pub(crate) fn GetWindowTextLengthW(hWnd: HWND) -> i32;
    pub(crate) fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: *const u16) -> HWND;
    pub(crate) fn PostMessageW(hWnd: HWND, Msg: u32, wParam: WPARAM, lParam: LPARAM) -> i32;
    pub(crate) fn MoveWindow(
        hWnd: HWND,
        x: i32,
        y: i32,
        nWidth: i32,
        nHeight: i32,
        bRepaint: i32,
    ) -> i32;
    pub(crate) fn EnableWindow(hWnd: HWND, bEnable: i32) -> i32;
    pub(crate) fn SetProcessDPIAware() -> i32;
    pub(crate) fn GetDC(hWnd: HWND) -> HWND;
    pub(crate) fn GetClientRect(hWnd: HWND, lpRect: *mut RECT) -> i32;
    pub(crate) fn AdjustWindowRectEx(
        lpRect: *mut RECT,
        dwStyle: u32,
        bMenu: i32,
        dwExStyle: u32,
    ) -> i32;
    pub(crate) fn GetDlgItem(hDlg: HWND, nIDDlgItem: i32) -> HWND;
    pub(crate) fn SetWindowPos(
        hWnd: HWND,
        hWndInsertAfter: HWND,
        X: i32,
        Y: i32,
        cx: i32,
        cy: i32,
        uFlags: u32,
    ) -> i32;
}

#[link(name = "comctl32")]
unsafe extern "system" {
    pub(crate) fn InitCommonControlsEx(lpICC: *const INITCOMMONCONTROLSEX) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub(crate) fn CreateFontW(
        cHeight: i32,
        cWidth: i32,
        cEscapement: i32,
        cOrientation: i32,
        cWeight: i32,
        bItalic: u32,
        bUnderline: u32,
        bStrikeOut: u32,
        iCharSet: u32,
        iOutPrecision: u32,
        iClipPrecision: u32,
        iQuality: u32,
        iPitchAndFamily: u32,
        pszFaceName: *const u16,
    ) -> HFONT;
    pub(crate) fn DeleteObject(hObject: HWND) -> i32;
    pub(crate) fn ReleaseDC(hWnd: HWND, hDC: HWND) -> i32;
    pub(crate) fn GetDeviceCaps(hDC: HWND, nIndex: i32) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    pub(crate) fn SHBrowseForFolderW(lpbi: *mut BROWSEINFOW) -> *mut c_void;
    pub(crate) fn SHGetPathFromIDListW(pidl: *const c_void, pszPath: *mut u16) -> i32;
    pub(crate) fn ShellExecuteW(
        hwnd: HWND,
        lpOperation: *const u16,
        lpFile: *const u16,
        lpParameters: *const u16,
        lpDirectory: *const u16,
        nShowCmd: i32,
    ) -> isize;
    pub(crate) fn SHGetKnownFolderPath(
        rfid: *const GUID,
        dwFlags: u32,
        hToken: HWND,
        ppszPath: *mut *mut u16,
    ) -> i32;
    pub(crate) fn SHSetKnownFolderPath(
        rfid: *const GUID,
        dwFlags: u32,
        hToken: HWND,
        pszPath: *const u16,
    ) -> i32;
    pub(crate) fn SHQueryRecycleBinW(
        pszRootPath: *const u16,
        pSHQueryRBInfo: *mut SHQUERYRBINFO,
    ) -> i32;
    pub(crate) fn SHEmptyRecycleBinW(hwnd: HWND, pszRootPath: *const u16, dwFlags: u32) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    pub(crate) fn CoInitializeEx(pvReserved: *mut c_void, dwCoInit: u32) -> i32;
    pub(crate) fn CoUninitialize();
    pub(crate) fn CoTaskMemFree(pv: *mut c_void);
}

pub(crate) fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

/// 将路径转为 UTF-16 NUL 结尾字符串，保留非 UTF-8 路径原始字节
pub(crate) fn wide_path(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// 转换为 verbatim（\\?\ 前缀）宽字符路径，绕过 MAX_PATH=260 限制。
/// 仅当路径超过 240 个 UTF-16 码元时才加前缀：verbatim 形式不解析 `.` / `..`
/// 组件、不接受正斜杠，短路径保持原样可避免改变既有行为与语义。
/// - 已带 \\?\ 或 \\.\ 前缀：原样；
/// - UNC（\\server\share）：转为 \\?\UNC\server\share；
/// - 相对路径：不加前缀（verbatim 仅接受绝对路径）。
pub(crate) fn wide_path_long(p: &Path) -> Vec<u16> {
    const SLASH: u16 = b'\\' as u16;
    // 全程在 UTF-16 域操作，避免 to_string_lossy() 对孤立替代项造成有损替换
    let mut raw: Vec<u16> = p.as_os_str().encode_wide().collect();
    for u in &mut raw {
        if *u == b'/' as u16 {
            *u = SLASH;
        }
    }
    let verbatim = raw.len() >= 4
        && raw[0] == SLASH
        && raw[1] == SLASH
        && (raw[2] == b'?' as u16 || raw[2] == b'.' as u16)
        && raw[3] == SLASH;
    if raw.len() < 240 || verbatim {
        raw.push(0);
        return raw;
    }
    if raw.starts_with(&[SLASH, SLASH]) {
        // \\server\share -> \\?\UNC\server\share
        let mut out = vec![
            SLASH,
            SLASH,
            b'?' as u16,
            SLASH,
            b'U' as u16,
            b'N' as u16,
            b'C' as u16,
            SLASH,
        ];
        out.extend_from_slice(&raw[2..]);
        out.push(0);
        return out;
    }
    // 绝对路径(X:\...)才加 \\?\ 前缀;盘符首字符必须是 ASCII 字母,
    // 防止把非法/特殊开头(如数字、符号)的文本误加前缀导致 API 拒绝
    if raw.len() >= 3
        && ((raw[0] >= b'A' as u16 && raw[0] <= b'Z' as u16)
            || (raw[0] >= b'a' as u16 && raw[0] <= b'z' as u16))
        && raw[1] == b':' as u16
        && raw[2] == SLASH
    {
        let mut out = vec![SLASH, SLASH, b'?' as u16, SLASH];
        out.extend_from_slice(&raw);
        out.push(0);
        return out;
    }
    raw.push(0);
    raw
}

pub(crate) fn from_wide(ptr: *const u16, len: usize) -> String {
    if ptr.is_null() || len == 0 {
        return String::new();
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    String::from_utf16_lossy(slice)
}

pub(crate) fn win_error(code: i32) -> String {
    let mut buf = [0u16; 512];
    let len = unsafe {
        FormatMessageW(
            0x0000_1200, // FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS
            null(),
            code as u32,
            0,
            buf.as_mut_ptr(),
            buf.len() as u32,
            null_mut(),
        )
    };
    if len > 0 {
        from_wide(buf.as_ptr(), len as usize).trim().to_string()
    } else {
        format!("Win32 错误 {}", code)
    }
}
