use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::AppHandle;

#[cfg(target_os = "windows")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(target_os = "windows")]
use tauri::Manager;

#[cfg(target_os = "windows")]
#[repr(C)]
struct LastInputInfo {
    cb_size: u32,
    dw_time: u32,
}

#[cfg(any(target_os = "windows", test))]
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[allow(clippy::upper_case_acronyms)]
pub(in crate::commands::window) struct POINT {
    pub x: i32,
    pub y: i32,
}

#[cfg(target_os = "windows")]
#[repr(C)]
#[derive(Copy, Clone)]
#[allow(clippy::upper_case_acronyms)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[cfg(target_os = "windows")]
#[repr(C)]
#[derive(Copy, Clone)]
#[allow(clippy::upper_case_acronyms)]
struct MONITORINFO {
    cb_size: u32,
    rc_monitor: RECT,
    rc_work: RECT,
    dw_flags: u32,
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
unsafe extern "system" {
    fn GetLastInputInfo(pli: *mut LastInputInfo) -> i32;
    fn GetTickCount() -> u32;
    fn MonitorFromPoint(pt: POINT, dwFlags: u32) -> isize;
    fn GetMonitorInfoW(hMonitor: isize, lpmi: *mut MONITORINFO) -> i32;
    fn GetCursorPos(lpPoint: *mut POINT) -> i32;
    fn GetAsyncKeyState(vKey: i32) -> i16;
    fn IsWindow(hWnd: isize) -> i32;
    fn IsWindowVisible(hWnd: isize) -> i32;
    fn ScreenToClient(hWnd: isize, lpPoint: *mut POINT) -> i32;
    fn GetClientRect(hWnd: isize, lpRect: *mut RECT) -> i32;
    fn SetPropW(hWnd: isize, lpString: *const u16, hData: isize) -> i32;
    fn GetPropW(hWnd: isize, lpString: *const u16) -> isize;
    fn GetWindowLongPtrW(hWnd: isize, nIndex: i32) -> isize;
    fn SetWindowLongPtrW(hWnd: isize, nIndex: i32, dwNewLong: isize) -> isize;
    fn SetWindowPos(
        hWnd: isize,
        hWndInsertAfter: isize,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        uFlags: u32,
    ) -> i32;
    fn GetWindowRect(hWnd: isize, lpRect: *mut RECT) -> i32;
}

#[cfg(target_os = "windows")]
#[link(name = "comctl32")]
unsafe extern "system" {
    fn SetWindowSubclass(
        h_wnd: isize,
        pfn_subclass: SUBCLASSPROC,
        u_id_subclass: usize,
        dw_ref_data: usize,
    ) -> i32;
    fn DefSubclassProc(h_wnd: isize, u_msg: u32, w_param: usize, l_param: isize) -> isize;
}

#[cfg(target_os = "windows")]
#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: isize,
        dw_attribute: u32,
        pv_attribute: *const std::ffi::c_void,
        cb_attribute: u32,
    ) -> i32;
}

#[cfg(target_os = "windows")]
#[allow(clippy::upper_case_acronyms)]
type SUBCLASSPROC = unsafe extern "system" fn(
    h_wnd: isize,
    u_msg: u32,
    w_param: usize,
    l_param: isize,
    u_id_subclass: usize,
    dw_ref_data: usize,
) -> isize;

#[cfg(target_os = "windows")]
const MONITOR_DEFAULTTONEAREST: u32 = 2;

/// ─── 窗口逻辑尺寸常量（与 tauri.conf.json / windowMorphConfig.ts 保持唯一一致） ───
/// 控制中心窗口（`island`）逻辑尺寸
#[allow(dead_code)]
pub const CONTROL_CENTER_W: i32 = 460;
#[allow(dead_code)]
pub const CONTROL_CENTER_H: i32 = 560;
/// 顶边灵动岛透明画布（`capsule`）默认逻辑尺寸（含四周 CSS 投影边距）
pub const CAPSULE_CANVAS_W: i32 = 420;
pub const CAPSULE_CANVAS_H: i32 = 72;
/// 左右侧边灵动岛透明画布（`capsule`）逻辑尺寸（含四周 CSS 投影边距）
#[allow(dead_code)]
pub const CAPSULE_SIDE_CANVAS_W: i32 = 360;
#[allow(dead_code)]
pub const CAPSULE_SIDE_CANVAS_H: i32 = 140;

/// 逻辑坐标系内容矩形（CSS px，相对 `capsule` 画布左上角）
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LogicalRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Default for LogicalRect {
    fn default() -> Self {
        DEFAULT_CAPSULE_HIT_RECT
    }
}

/// 物理像素内容矩形（相对 `capsule` 客户区左上角）
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// 默认灵动岛命中矩形：对应顶边 `compact` 常驻态（184×34），在 420×72 画布中水平居中、顶边距 8px。
pub const DEFAULT_CAPSULE_HIT_RECT: LogicalRect = LogicalRect {
    x: 118.0,
    y: 8.0,
    w: 184.0,
    h: 34.0,
};

// Window property names for hit-test state
#[cfg(target_os = "windows")]
const HT_MODE_PROP: &str = "PonyCleanHitMode\0";
#[cfg(target_os = "windows")]
const HT_MODE_CAPSULE: isize = 0;
#[cfg(target_os = "windows")]
const HT_MODE_FULL: isize = 1;

#[cfg(target_os = "windows")]
const HIT_RECT_X_PROP: &str = "PonyCleanHitX\0";
#[cfg(target_os = "windows")]
const HIT_RECT_Y_PROP: &str = "PonyCleanHitY\0";
#[cfg(target_os = "windows")]
const HIT_RECT_W_PROP: &str = "PonyCleanHitW\0";
#[cfg(target_os = "windows")]
const HIT_RECT_H_PROP: &str = "PonyCleanHitH\0";
#[cfg(target_os = "windows")]
const HIT_RECT_READY_PROP: &str = "PonyCleanHitReady\0";
#[cfg(target_os = "windows")]
const CANVAS_LOGICAL_W_PROP: &str = "PonyCleanCanvasW\0";
#[cfg(target_os = "windows")]
const CANVAS_LOGICAL_H_PROP: &str = "PonyCleanCanvasH\0";

mod commands;
pub mod dwm;
mod region;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub(in crate::commands::window) use self::region::*;

pub use self::commands::*;
#[allow(unused_imports)]
pub use self::dwm::{BackdropMode, WindowsTier, apply_fluent2_backdrop, apply_round_corners};
pub use self::region::{EdgeCursorState, install_hit_test_subclass};
#[cfg(target_os = "windows")]
pub use self::region::{get_hwnd_for_label, strip_title_bar};
