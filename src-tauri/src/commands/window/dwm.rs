//! Win11 原生 DWM 圆角与 Fluent 2 背景材质（Acrylic / Mica Alt）封装。
//!
//! 遵循 SPEC-037 三档系统兼容策略：
//! - Win11 22H2+ (Build >= 22621)：先启用 `DWMWA_USE_IMMERSIVE_DARK_MODE = 1`（属性 20），再应用
//!   `DWMWCP_ROUND`（属性 33）、`DWMWA_COLOR_NONE`（属性 34）与 `DWMWA_SYSTEMBACKDROP_TYPE`（属性 38）
//! - Win11 21H2  (22000 <= Build < 22621)：原生 `DWMWCP_ROUND`（属性 33）+ SWCA Acrylic 兜底
//! - Win10 及更早 (Build < 22000)：优雅降级，由前端深色半透明玻璃承接

/// Fluent 2 窗口背景材质模式。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BackdropMode {
    /// Win11 瞬态亚克力（`DWMSBT_TRANSIENTWINDOW = 3`）
    #[default]
    Acrylic,
    /// Win11 标签页云母（`DWMSBT_TABBEDWINDOW = 4`）
    MicaAlt,
    /// 禁用系统材质（`DWMSBT_NONE = 1`）
    None,
}

impl BackdropMode {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "acrylic" => Ok(Self::Acrylic),
            "mica_alt" | "mica-alt" | "tabbed" => Ok(Self::MicaAlt),
            "none" | "off" => Ok(Self::None),
            other => Err(format!("unknown backdrop mode: {other}")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Acrylic => "acrylic",
            Self::MicaAlt => "mica_alt",
            Self::None => "none",
        }
    }

    #[cfg(any(windows, test))]
    pub fn dwm_backdrop_value(self) -> u32 {
        match self {
            Self::None => 1,    // DWMSBT_NONE
            Self::Acrylic => 3, // DWMSBT_TRANSIENTWINDOW
            Self::MicaAlt => 4, // DWMSBT_TABBEDWINDOW
        }
    }
}

/// Windows DWM 能力分档（按 OS Build 号判定）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)]
pub enum WindowsTier {
    /// Build >= 22621：完整支持原生圆角与 `DWMWA_SYSTEMBACKDROP_TYPE`
    Win11_22H2Plus,
    /// 22000 <= Build < 22621：支持原生圆角，背景材质回退 SWCA
    Win11_21H2,
    /// Build < 22000：Win10 降级路径（前端 CSS 暗色玻璃）
    Win10Fallback,
    /// 非 Windows 平台
    NonWindows,
}

impl WindowsTier {
    pub fn from_build_number(build: u32) -> Self {
        if build >= 22621 {
            Self::Win11_22H2Plus
        } else if build >= 22000 {
            Self::Win11_21H2
        } else {
            Self::Win10Fallback
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Win11_22H2Plus => "win11_22h2_plus",
            Self::Win11_21H2 => "win11_21h2",
            Self::Win10Fallback => "win10_fallback",
            Self::NonWindows => "non_windows",
        }
    }
}

#[cfg(windows)]
mod win_impl {
    use super::{BackdropMode, WindowsTier};

    /// DWM 窗口属性常量
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;

    /// `DWM_WINDOW_CORNER_PREFERENCE::DWMWCP_ROUND`
    const DWMWCP_ROUND: u32 = 2;
    /// `DWMWA_COLOR_NONE`（隐藏系统默认边框色，交由前端自然顶部高光）
    const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;

    /// `DwmExtendFrameIntoClientArea` 边距结构
    #[repr(C)]
    struct Margins {
        cx_left_width: i32,
        cx_right_width: i32,
        cy_top_height: i32,
        cy_bottom_height: i32,
    }

    /// `RTL_OSVERSIONINFOW`（用于 `ntdll!RtlGetVersion`，不受清单伪装影响）
    #[repr(C)]
    struct RtlOsVersionInfoW {
        dw_os_version_info_size: u32,
        dw_major_version: u32,
        dw_minor_version: u32,
        dw_build_number: u32,
        dw_platform_id: u32,
        sz_csd_version: [u16; 128],
    }

    /// SWCA 兜底结构（仅 Win11 21H2 使用）
    #[repr(C)]
    struct AccentPolicy {
        accent_state: u32,
        accent_flags: u32,
        gradient_color: u32,
        animation_id: u32,
    }

    #[repr(C)]
    struct WindowCompositionAttribData {
        attribute: u32,
        data: *mut AccentPolicy,
        size_of_data: u32,
    }

    const WCA_ACCENT_POLICY: u32 = 19;
    const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dw_attribute: u32,
            pv_attribute: *const std::ffi::c_void,
            cb_attribute: u32,
        ) -> i32;
        fn DwmExtendFrameIntoClientArea(hwnd: isize, p_mar_inset: *const Margins) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
        fn GetProcAddress(h_module: isize, lp_proc_name: *const u8) -> *mut std::ffi::c_void;
    }

    /// 通过 `ntdll!RtlGetVersion` 探测真实 Windows Build 号。
    pub fn detect_windows_build() -> u32 {
        type RtlGetVersionFn = unsafe extern "system" fn(*mut RtlOsVersionInfoW) -> i32;
        unsafe {
            let ntdll_name: Vec<u16> = "ntdll.dll\0".encode_utf16().collect();
            let module = GetModuleHandleW(ntdll_name.as_ptr());
            if module == 0 {
                return 0;
            }
            let addr = GetProcAddress(module, c"RtlGetVersion".as_ptr().cast());
            if addr.is_null() {
                return 0;
            }
            let rtl_get_version: RtlGetVersionFn = std::mem::transmute(addr);
            let mut info = RtlOsVersionInfoW {
                dw_os_version_info_size: std::mem::size_of::<RtlOsVersionInfoW>() as u32,
                dw_major_version: 0,
                dw_minor_version: 0,
                dw_build_number: 0,
                dw_platform_id: 0,
                sz_csd_version: [0; 128],
            };
            if rtl_get_version(&mut info) == 0 {
                info.dw_build_number
            } else {
                0
            }
        }
    }

    /// 启用 Win11 原生圆角（`DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`）。
    pub fn apply_round_corners(hwnd: isize) -> Result<(), String> {
        let pref = DWMWCP_ROUND;
        let hr = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &pref as *const u32 as *const std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            )
        };
        if hr < 0 {
            Err(format!(
                "DwmSetWindowAttribute(DWMWA_WINDOW_CORNER_PREFERENCE) failed: 0x{:08X}",
                hr as u32
            ))
        } else {
            Ok(())
        }
    }

    fn apply_swca_acrylic_fallback(hwnd: isize, rgba: (u8, u8, u8, u8)) -> Result<(), String> {
        type SwcaFn = unsafe extern "system" fn(isize, *mut WindowCompositionAttribData) -> i32;
        unsafe {
            let user32_name: Vec<u16> = "user32.dll\0".encode_utf16().collect();
            let user32 = GetModuleHandleW(user32_name.as_ptr());
            if user32 == 0 {
                return Err("GetModuleHandleW(user32.dll) failed".into());
            }
            let addr = GetProcAddress(user32, c"SetWindowCompositionAttribute".as_ptr().cast());
            if addr.is_null() {
                return Err("SetWindowCompositionAttribute not found".into());
            }
            let swca: SwcaFn = std::mem::transmute(addr);
            let (r, g, b, a) = rgba;
            let gradient = ((a as u32) << 24) | ((b as u32) << 16) | ((g as u32) << 8) | (r as u32);
            let mut policy = AccentPolicy {
                accent_state: ACCENT_ENABLE_ACRYLICBLURBEHIND,
                accent_flags: 0,
                gradient_color: gradient,
                animation_id: 0,
            };
            let mut data = WindowCompositionAttribData {
                attribute: WCA_ACCENT_POLICY,
                data: &mut policy,
                size_of_data: std::mem::size_of::<AccentPolicy>() as u32,
            };
            if swca(hwnd, &mut data) == 0 {
                Err("SetWindowCompositionAttribute failed".into())
            } else {
                Ok(())
            }
        }
    }

    /// 对控制中心窗口应用 Win11 Fluent 2 原生圆角与背景材质（含三档系统兼容）。
    ///
    /// 调用顺序严格遵循：
    /// 1. `DWMWA_USE_IMMERSIVE_DARK_MODE = 1`（属性 20）
    /// 2. `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`（属性 33）
    /// 3. `DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE`（属性 34）
    /// 4. `DwmExtendFrameIntoClientArea` + `DWMWA_SYSTEMBACKDROP_TYPE`（属性 38）
    pub fn apply_fluent2_backdrop(hwnd: isize, mode: BackdropMode) -> Result<WindowsTier, String> {
        let build = detect_windows_build();
        let tier = WindowsTier::from_build_number(build);

        // 1. 先启用深色沉浸模式（属性 20），确保 Win11 原生 Acrylic/Mica Alt 呈现深色磨砂毛玻璃
        let dark_mode: i32 = 1;
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark_mode as *const i32 as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }

        match tier {
            WindowsTier::Win11_22H2Plus => {
                // 2. 应用原生抗锯齿圆角（属性 33）
                let _ = apply_round_corners(hwnd);

                // 3. 隐藏系统默认硬边框色（属性 34）并扩展玻璃帧至整个客户区
                let border = DWMWA_COLOR_NONE;
                let margins = Margins {
                    cx_left_width: -1,
                    cx_right_width: -1,
                    cy_top_height: -1,
                    cy_bottom_height: -1,
                };
                unsafe {
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_BORDER_COLOR,
                        &border as *const u32 as *const std::ffi::c_void,
                        std::mem::size_of::<u32>() as u32,
                    );
                    let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
                }

                // 4. 应用 Win11 原生系统背景材质（属性 38，默认 Acrylic）
                let backdrop = mode.dwm_backdrop_value();
                let hr = unsafe {
                    DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_SYSTEMBACKDROP_TYPE,
                        &backdrop as *const u32 as *const std::ffi::c_void,
                        std::mem::size_of::<u32>() as u32,
                    )
                };
                if hr < 0 {
                    return Err(format!(
                        "DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE={}) failed: 0x{:08X}",
                        backdrop, hr as u32
                    ));
                }
                eprintln!(
                    "[PonyClean] Fluent 2 DWM applied (build={build}, tier={}, mode={})",
                    tier.as_str(),
                    mode.as_str()
                );
                Ok(tier)
            }
            WindowsTier::Win11_21H2 => {
                let _ = apply_round_corners(hwnd);
                let border = DWMWA_COLOR_NONE;
                unsafe {
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_BORDER_COLOR,
                        &border as *const u32 as *const std::ffi::c_void,
                        std::mem::size_of::<u32>() as u32,
                    );
                }
                if mode != BackdropMode::None
                    && let Err(e) = apply_swca_acrylic_fallback(hwnd, (16, 16, 20, 145))
                {
                    eprintln!("[PonyClean] Win11 21H2 SWCA fallback failed: {e}");
                }
                eprintln!(
                    "[PonyClean] Win11 21H2 round corners + fallback applied (build={build})"
                );
                Ok(tier)
            }
            WindowsTier::Win10Fallback | WindowsTier::NonWindows => {
                eprintln!(
                    "[PonyClean] Win10 fallback active (build={build}); frontend CSS handles dark glass"
                );
                Ok(tier)
            }
        }
    }
}

#[cfg(windows)]
#[allow(unused_imports)]
pub use win_impl::{apply_fluent2_backdrop, apply_round_corners, detect_windows_build};

#[cfg(not(windows))]
pub fn detect_windows_build() -> u32 {
    0
}

#[cfg(not(windows))]
pub fn apply_round_corners(_hwnd: isize) -> Result<(), String> {
    Ok(())
}

#[cfg(not(windows))]
pub fn apply_fluent2_backdrop(_hwnd: isize, _mode: BackdropMode) -> Result<WindowsTier, String> {
    Ok(WindowsTier::NonWindows)
}
