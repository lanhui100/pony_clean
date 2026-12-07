use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager};

#[repr(C)]
struct LastInputInfo {
    cb_size: u32,
    dw_time: u32,
}

#[repr(C)]
#[derive(Copy, Clone)]
#[allow(clippy::upper_case_acronyms)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Copy, Clone)]
#[allow(clippy::upper_case_acronyms)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Copy, Clone)]
#[allow(clippy::upper_case_acronyms)]
struct MONITORINFO {
    cb_size: u32,
    rc_monitor: RECT,
    rc_work: RECT,
    dw_flags: u32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetLastInputInfo(pli: *mut LastInputInfo) -> i32;
    fn GetTickCount() -> u32;
    fn MonitorFromPoint(pt: POINT, dwFlags: u32) -> isize;
    fn GetMonitorInfoW(hMonitor: isize, lpmi: *mut MONITORINFO) -> i32;
    // 延迟刷新线程的句柄有效性守卫
    fn IsWindow(hWnd: isize) -> i32;
    // Hit-test functions
    fn ScreenToClient(hWnd: isize, lpPoint: *mut POINT) -> i32;
    fn GetClientRect(hWnd: isize, lpRect: *mut RECT) -> i32;
    fn SetPropW(hWnd: isize, lpString: *const u16, hData: isize) -> i32;
    fn GetPropW(hWnd: isize, lpString: *const u16) -> isize;
    #[allow(dead_code)]
    fn RemovePropW(hWnd: isize, lpString: *const u16) -> isize;
    fn GetWindowLongPtrW(hWnd: isize, nIndex: i32) -> isize;
    fn SetWindowLongPtrW(hWnd: isize, nIndex: i32, dwNewLong: isize) -> isize;
    fn GetClassLongPtrW(hWnd: isize, nIndex: i32) -> isize;
    fn SetClassLongPtrW(hWnd: isize, nIndex: i32, dwNewLong: isize) -> isize;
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
    // Acrylic (SWCA)
    fn GetModuleHandleW(lpModuleName: *const u16) -> isize;
    fn GetProcAddress(hModule: isize, lpProcName: *const u8) -> *mut std::ffi::c_void;
}

#[link(name = "comctl32")]
unsafe extern "system" {
    fn SetWindowSubclass(
        h_wnd: isize,
        pfn_subclass: SUBCLASSPROC,
        u_id_subclass: usize,
        dw_ref_data: usize,
    ) -> i32;
    fn DefSubclassProc(h_wnd: isize, u_msg: u32, w_param: usize, l_param: isize) -> isize;
    #[allow(dead_code)]
    fn RemoveWindowSubclass(h_wnd: isize, pfn_subclass: SUBCLASSPROC, u_id_subclass: usize) -> i32;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: isize,
        dw_attribute: u32,
        pv_attribute: *const std::ffi::c_void,
        cb_attribute: u32,
    ) -> i32;
}

/// CombineRgn 模式：并集
#[cfg(target_os = "windows")]
const RGN_OR: i32 = 2;

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateRoundRectRgn(x1: i32, y1: i32, x2: i32, y2: i32, w: i32, h: i32) -> isize;
    fn CreateRectRgn(x1: i32, y1: i32, x2: i32, y2: i32) -> isize;
    fn CombineRgn(hDst: isize, hSrc1: isize, hSrc2: isize, iMode: i32) -> i32;
    fn DeleteObject(ho: isize) -> i32;
    fn SetWindowRgn(hWnd: isize, hRgn: isize, bRedraw: i32) -> i32;
}

#[allow(clippy::upper_case_acronyms)]
type SUBCLASSPROC = unsafe extern "system" fn(
    h_wnd: isize,
    u_msg: u32,
    w_param: usize,
    l_param: isize,
    u_id_subclass: usize,
    dw_ref_data: usize,
) -> isize;

// ─── Acrylic 毛玻璃（SWCA 手写实现） ───
// 不使用 window-vibrancy 的 apply_acrylic：其在 Win11 走
// DWMSBT_TRANSIENTWINDOW 路径，会强制 DWM 绘制系统标题栏（最小化/关闭/最大化按钮）。
// SWCA（SetWindowCompositionAttribute + ACCENT_ENABLE_ACRYLICBLURBEHIND）
// 是 Win10/11 通用的 Acrylic 实现，不触发标题栏。

/// ACCENT_POLICY（SetWindowCompositionAttribute 数据结构）
#[repr(C)]
pub struct AccentPolicy {
    pub accent_state: u32,
    pub accent_flags: u32,
    pub gradient_color: u32,
    pub animation_id: u32,
}

/// WCA_DATA（SetWindowCompositionAttribute 数据结构）
#[repr(C)]
pub struct WCA_DATA {
    pub attribute: u32,
    pub data: *mut AccentPolicy,
    pub size_of_data: u32,
}

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;
const ACCENT_ENABLE_BLURBEHIND: u32 = 3;

/// 对窗口应用 Acrylic 毛玻璃（SWCA 路径，不触发 DWM 标题栏）
///
/// `rgba` 为着色色值 (R, G, B, A)，A 越大背景越实、模糊越弱。
#[cfg(target_os = "windows")]
pub fn apply_acrylic_swca(hwnd: isize, rgba: (u8, u8, u8, u8)) -> Result<(), String> {
    apply_accent(hwnd, ACCENT_ENABLE_ACRYLICBLURBEHIND, rgba)
}

/// 对窗口应用 Blur 毛玻璃（SWCA 路径，Acrylic 不可用时的回退）
#[cfg(target_os = "windows")]
pub fn apply_blur_swca(hwnd: isize, rgba: (u8, u8, u8, u8)) -> Result<(), String> {
    apply_accent(hwnd, ACCENT_ENABLE_BLURBEHIND, rgba)
}

#[cfg(target_os = "windows")]
fn apply_accent(hwnd: isize, state: u32, rgba: (u8, u8, u8, u8)) -> Result<(), String> {
    // SetWindowCompositionAttribute 是 Win10 1809+ 的动态 API，
    // 不在 MSVC user32.lib 导入表中，必须 GetProcAddress 动态加载。
    type SwcaFn = unsafe extern "system" fn(isize, *mut WCA_DATA) -> i32;
    let swca: SwcaFn = unsafe {
        let user32 = GetModuleHandleW(
            [
                0x75, 0x73, 0x65, 0x72, 0x33, 0x32, 0x2e, 0x64, 0x6c, 0x6c, 0,
            ]
            .as_ptr(),
        );
        if user32 == 0 {
            return Err("GetModuleHandleW(user32) failed".into());
        }
        let name = b"SetWindowCompositionAttribute\0";
        let addr = GetProcAddress(user32, name.as_ptr());
        if addr.is_null() {
            return Err("SetWindowCompositionAttribute not found".into());
        }
        std::mem::transmute(addr)
    };

    let (r, g, b, a) = rgba;
    // gradient_color 格式：0xAARRGGBB
    let gradient = ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    let mut policy = AccentPolicy {
        accent_state: state,
        accent_flags: 0,
        gradient_color: gradient,
        animation_id: 0,
    };
    let mut data = WCA_DATA {
        attribute: WCA_ACCENT_POLICY,
        data: &mut policy,
        size_of_data: std::mem::size_of::<AccentPolicy>() as u32,
    };
    let ret = unsafe { swca(hwnd, &mut data) };
    if ret == 0 {
        Err("SetWindowCompositionAttribute failed".into())
    } else {
        Ok(())
    }
}

const MONITOR_DEFAULTTONEAREST: u32 = 2;

// Logical window dimensions (CSS pixels)
//
// 面板即窗口（SPEC-029 二次修订）：SWCA Acrylic 是窗口级效果、铺满整个窗口
// 矩形且不被圆角 Region 裁剪。若窗口比 CSS 面板大（留阴影边距），边距区会露出
// 一圈直角毛玻璃（用户反馈的「外圈」）。故面板 CSS 占满窗口；阴影改用原生 DWM
// 阴影（CS_DROPSHADOW，跟随圆角 Region 投影，不占 CSS 边距）。
const LOGICAL_W: i32 = 315; // island 窗口宽 = 内容宽
const LOGICAL_H: i32 = 100; // island 概要态高度
const ISLAND_EXPANDED_H: i32 = 480; // island 展开态高度
const CAPSULE_W_LOGICAL: i32 = 166; // 胶囊窗口宽（含 3px 左右抗锯齿余量）
const CAPSULE_H_LOGICAL: i32 = 44; // 胶囊窗口高（含 2px 上下余量）
const PILL_W: i32 = 160; // 胶囊视觉宽度
const PILL_H: i32 = 40; // 胶囊视觉高度
const STRIP_THICK: i32 = 10; // 贴边进度条厚度

// Window property name for hit-test mode
const HT_MODE_PROP: &str = "PonyCleanHitMode\0";

// Hit-test mode values stored in window property
const HT_MODE_CAPSULE: isize = 0;
const HT_MODE_FULL: isize = 1;

// 胶囊窗口几何属性（形态 + 贴边方向），供 subclass 命中区域与原生命中区域计算
const GEO_FORM_PROP: &str = "PonyCleanGeoForm\0";
const GEO_EDGE_PROP: &str = "PonyCleanGeoEdge\0";
const FORM_PILL: isize = 0;
const FORM_BAR: isize = 1;
const EDGE_TOP: isize = 0;
const EDGE_BOTTOM: isize = 1;
const EDGE_LEFT: isize = 2;
const EDGE_RIGHT: isize = 3;

/// 胶囊窗口显示形态：胶囊（药丸）或贴边进度条
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CapsuleForm {
    #[default]
    Pill,
    Bar,
}

impl CapsuleForm {
    /// 胶囊窗口是否需要原生 DWM 阴影（CS_DROPSHADOW）。
    ///
    /// 方案 A（彻底移除原生阴影）：Pill 与 Bar 均不启用原生 DWM 阴影。
    /// 避免 GDI 阶梯 Region 投影导致的粗糙黑边、锯齿发脏以及形态切换残影。
    pub fn wants_shadow(self) -> bool {
        false
    }
}

/// 屏幕边缘
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ScreenEdge {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

/// 胶囊窗口当前的形态 + 贴边方向
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CapsuleGeometry {
    pub form: CapsuleForm,
    pub edge: ScreenEdge,
}

mod commands;
mod region;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub(in crate::commands::window) use self::region::*;

pub use self::commands::*;
pub use self::region::{EdgeCursorState, install_hit_test_subclass};
#[cfg(target_os = "windows")]
pub use self::region::{get_hwnd_for_label, strip_title_bar};
