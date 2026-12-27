//! Windows 自定义抓握手型光标。
//!
//! winit 在 Windows 上把 `Grab` / `Grabbing` 都映射为系统四向箭头 `IDC_SIZEALL`，
//! 无法呈现 qimgv（Qt `ClosedHandCursor`）那样的抓握小手。这里通过窗口子类化
//! 接管客户区的 `WM_SETCURSOR`：按住鼠标平移时显示自定义闭合小手光标，松开后
//! 立即恢复普通箭头并交还 winit/egui 管理光标。

use std::sync::atomic::{AtomicIsize, Ordering};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateCompatibleBitmap, DeleteObject, GetDC, ReleaseDC, SetBitmapBits, HGDIOBJ,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyCursor, GetSystemMetrics, LoadCursorW, SetCursor, HCURSOR,
    ICONINFO, IDC_ARROW, HTCLIENT, SM_CXCURSOR, WM_NCDESTROY, WM_SETCURSOR,
};

/// 窗口子类标识，避免与其他子类冲突。
const SUBCLASS_ID: usize = 0x5EE9_C001;

/// 当前生效的自定义 `HCURSOR` 原始句柄（0 表示交还系统/egui 默认光标）。
/// 子类回调与 `set_grabbing` 均在 UI 线程访问。
static ACTIVE_CURSOR: AtomicIsize = AtomicIsize::new(0);

/// qimgv 使用 `Qt::ClosedHandCursor`；Qt 5/6 在 Windows 上根据系统光标尺寸从这三张
/// 原版 PNG 中挑选最匹配尺寸（不缩放原图），热点如下表。以下资源与 qimgv 自带
/// qwindows.dll 中的内嵌 PNG 字节完全一致。
const CURSOR_VARIANTS: &[(u32, u32, u32, &[u8])] = &[
    (32, 10, 12, include_bytes!("../assets/closedhandcursor_32.png")),
    (48, 15, 16, include_bytes!("../assets/closedhandcursor_48.png")),
    (64, 20, 24, include_bytes!("../assets/closedhandcursor_64.png")),
];

pub struct ClosedHandCursor {
    hwnd: HWND,
    hcursor: HCURSOR,
    active: bool,
}

impl ClosedHandCursor {
    pub fn install(cc: &impl HasWindowHandle) -> Option<Self> {
        let handle = cc.window_handle().ok()?;
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return None;
        };
        let hwnd = HWND(win32.hwnd.get() as *mut core::ffi::c_void);
        let hcursor = unsafe { create_hcursor()? };

        let ok = unsafe {
            SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0).as_bool()
        };
        if !ok {
            unsafe {
                let _ = DestroyCursor(hcursor);
            }
            return None;
        }

        Some(Self {
            hwnd,
            hcursor,
            active: false,
        })
    }

    pub fn set_grabbing(&mut self, grabbing: bool) {
        let changed = self.active != grabbing;
        if changed {
            self.active = grabbing;
            ACTIVE_CURSOR.store(
                if grabbing {
                    self.hcursor.0 as isize
                } else {
                    0
                },
                Ordering::Relaxed,
            );
        }
        unsafe {
            if grabbing {
                // 激活期间每帧重申一次，防止悬浮控件改变 egui 光标而短暂覆盖手型。
                SetCursor(Some(self.hcursor));
            } else if changed {
                // 松开切换帧显式恢复箭头，避免鼠标未移动时光标仍是小手。
                if let Ok(arrow) = LoadCursorW(None, IDC_ARROW) {
                    SetCursor(Some(arrow));
                }
            }
        }
    }
}

impl Drop for ClosedHandCursor {
    fn drop(&mut self) {
        ACTIVE_CURSOR.store(0, Ordering::Relaxed);
        unsafe {
            let _ = RemoveWindowSubclass(self.hwnd, Some(subclass_proc), SUBCLASS_ID);
            let _ = DestroyCursor(self.hcursor);
        }
    }
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _ref_data: usize,
) -> LRESULT {
    if msg == WM_SETCURSOR {
        let hit_test = (lparam.0 as usize & 0xFFFF) as u32;
        if hit_test == HTCLIENT {
            let cursor = ACTIVE_CURSOR.load(Ordering::Relaxed);
            if cursor != 0 {
                unsafe { SetCursor(Some(HCURSOR(cursor as *mut core::ffi::c_void))) };
                // 返回非零告知系统光标已设置，不再进入 winit 的 WM_SETCURSOR 处理。
                return LRESULT(1);
            }
        }
    } else if msg == WM_NCDESTROY {
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), id);
        }
        ACTIVE_CURSOR.store(0, Ordering::Relaxed);
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

unsafe fn create_hcursor() -> Option<HCURSOR> {
    let cursor_size = GetSystemMetrics(SM_CXCURSOR).max(1) as u32;
    // 与 Qt 的 bestFit 逻辑一致：从 32/48/64 中选差值最小者（差值相同时保留更小的尺寸）。
    let mut best = &CURSOR_VARIANTS[0];
    let mut min_delta = u32::MAX;
    for variant in CURSOR_VARIANTS {
        let delta = variant.0.abs_diff(cursor_size);
        if delta < min_delta {
            min_delta = delta;
            best = variant;
            if delta == 0 {
                break;
            }
        }
    }
    let (size, hotspot_x, hotspot_y, png_bytes) = *best;
    let rgba = image::load_from_memory_with_format(png_bytes, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (w, h) = (size, size);
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for px in rgba.pixels() {
        let [r, g, b, a] = px.0;
        // 预乘 alpha，保证抗锯齿边缘与背景平滑混合。
        let p = |c: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
        bgra.extend_from_slice(&[p(b), p(g), p(r), a]);
    }

    let hdc_screen = GetDC(None);
    if hdc_screen.is_invalid() {
        return None;
    }
    let hbm_color = CreateCompatibleBitmap(hdc_screen, w as i32, h as i32);
    ReleaseDC(None, hdc_screen);
    if hbm_color.is_invalid() {
        return None;
    }

    // AND 掩码全置 1 表示透明位；32bpp 颜色位图中的 alpha 通道负责最终混合（与 winit 一致）。
    let row_bytes = ((w + 15) >> 4) << 1;
    let mask_bits = vec![0xffu8; (row_bytes * h) as usize];
    let hbm_mask = CreateBitmap(
        w as i32,
        h as i32,
        1,
        1,
        Some(mask_bits.as_ptr() as *const core::ffi::c_void),
    );
    if hbm_mask.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(hbm_color.0));
        return None;
    }

    let written = SetBitmapBits(
        hbm_color,
        bgra.len() as u32,
        bgra.as_ptr() as *const core::ffi::c_void,
    );
    let info = ICONINFO {
        fIcon: BOOL(0),
        xHotspot: hotspot_x,
        yHotspot: hotspot_y,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let cursor = if written != 0 {
        CreateIconIndirect(&info)
            .ok()
            .map(|icon| HCURSOR(icon.0))
    } else {
        None
    };

    let _ = DeleteObject(HGDIOBJ(hbm_color.0));
    let _ = DeleteObject(HGDIOBJ(hbm_mask.0));
    cursor
}
