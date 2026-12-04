#[cfg(windows)]
const NORMAL_RECT: &str = "win32_normal_window_rect";

pub const MIN_WINDOW_SIZE: [f32; 2] = [540.0, 580.0];

fn chrome_id() -> egui::Id {
    egui::Id::new("native_chrome")
}

pub fn load_placement(cc: &eframe::CreationContext<'_>) {
    #[cfg(windows)]
    if let Some(rect) = cc
        .storage
        .and_then(|storage| eframe::get_value::<[i32; 4]>(storage, NORMAL_RECT))
    {
        cc.egui_ctx
            .data_mut(|d| d.insert_temp(chrome_id().with(NORMAL_RECT), rect));
    }
    #[cfg(not(windows))]
    let _ = cc;
}

pub fn save_placement(ctx: &egui::Context, storage: &mut dyn eframe::Storage) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, WINDOWPLACEMENT};
        if let Some((hwnd, _, _)) = ctx.data(|d| d.get_temp::<(isize, bool, u32)>(chrome_id())) {
            let mut placement: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
            placement.length = std::mem::size_of_val(&placement) as u32;
            if unsafe { GetWindowPlacement(hwnd as _, &mut placement) } != 0 {
                let r = placement.rcNormalPosition;
                eframe::set_value(storage, NORMAL_RECT, &[r.left, r.top, r.right, r.bottom]);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (ctx, storage);
}

pub fn apply(frame: &eframe::Frame, ctx: &egui::Context) {
    #[cfg(windows)]
    apply_windows(frame, ctx);

    #[cfg(not(windows))]
    let _ = (frame, ctx);
}

pub(crate) fn is_foreground(frame: &eframe::Frame) -> bool {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

        let Ok(handle) = frame.window_handle() else {
            return false;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return false;
        };
        (unsafe { GetForegroundWindow() }) as isize == handle.hwnd.get()
    }
    #[cfg(not(windows))]
    {
        let _ = frame;
        true
    }
}

#[cfg(windows)]
pub(crate) fn post_close(ctx: &egui::Context) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsWindowVisible, PostMessageW, ShowWindowAsync, SW_SHOWNOACTIVATE, WM_CLOSE,
    };
    let window = ctx.data(|d| d.get_temp::<(isize, bool, u32)>(chrome_id()));
    window.is_some_and(|(hwnd, _, _)| unsafe {
        let hwnd = hwnd as _;
        // A hidden viewport needs a paint to handle its close request.
        if IsWindowVisible(hwnd) == 0 {
            ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
        }
        PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0
    })
}

#[cfg(windows)]
fn apply_windows(frame: &eframe::Frame, ctx: &egui::Context) {
    use crate::ui::theme;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{ffi::c_void, mem::size_of_val};
    use windows_sys::Win32::{
        Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            WindowsAndMessaging::{
                LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED, SM_CXICON,
                SM_CXSMICON, SM_CYICON, SM_CYSMICON, WM_SETICON,
            },
        },
    };

    let Ok(handle) = frame.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let hwnd = handle.hwnd.get() as *mut c_void;
    let dark = theme::is_dark();
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let id = chrome_id();
    let chrome = (handle.hwnd.get(), dark, dpi);
    let previous = ctx.data(|d| d.get_temp::<(isize, bool, u32)>(id));
    if previous == Some(chrome) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, chrome));
    if previous.is_none_or(|(old_hwnd, _, _)| old_hwnd != chrome.0) {
        unsafe {
            windows_sys::Win32::UI::Shell::SetWindowSubclass(hwnd, Some(resize_hit_test), 1, 0);
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&DWMWCP_ROUND as *const i32).cast(),
                size_of_val(&DWMWCP_ROUND) as u32,
            );
        }
        if let Some(rect) = ctx.data_mut(|d| d.remove_temp::<[i32; 4]>(id.with(NORMAL_RECT))) {
            restore_maximized_placement(hwnd, rect);
        }
    }

    let rgb =
        |c: egui::Color32| u32::from(c.r()) | (u32::from(c.g()) << 8) | (u32::from(c.b()) << 16);
    for (attribute, value) in [
        (20, u32::from(dark)),
        (35, rgb(theme::BG())),
        (36, rgb(theme::TEXT())),
    ] {
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute,
                (&value as *const u32).cast(),
                size_of_val(&value) as u32,
            )
        };
    }

    if previous.is_none_or(|(old_hwnd, _, old_dpi)| old_hwnd != chrome.0 || old_dpi != dpi) {
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            for (kind, x, y) in [
                (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
                (ICON_BIG, SM_CXICON, SM_CYICON),
            ] {
                // Resource 1 contains PNG frames at the supported Windows icon sizes.
                let icon = LoadImageW(
                    module,
                    1_usize as *const u16,
                    IMAGE_ICON,
                    GetSystemMetricsForDpi(x, dpi),
                    GetSystemMetricsForDpi(y, dpi),
                    LR_SHARED,
                );
                if !icon.is_null() {
                    SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize);
                }
            }
        }
    }
}

// eframe restores the maximized viewport. Win32 keeps a separate rectangle for Restore.
#[cfg(windows)]
fn restore_maximized_placement(
    hwnd: windows_sys::Win32::Foundation::HWND,
    [left, top, right, bottom]: [i32; 4],
) {
    use windows_sys::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        },
        UI::{
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::{GetWindowPlacement, IsZoomed, SetWindowPlacement, WINDOWPLACEMENT},
        },
    };
    if unsafe { IsZoomed(hwnd) } == 0 {
        return;
    }
    let scale = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
    let [min_width, min_height] = MIN_WINDOW_SIZE.map(|size| (size * scale).round() as i32);
    let width = right.saturating_sub(left);
    let height = bottom.saturating_sub(top);
    if width < min_width || height < min_height {
        return;
    }
    let mut placement: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
    placement.length = std::mem::size_of_val(&placement) as u32;
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of_val(&info) as u32;
    if unsafe {
        GetWindowPlacement(hwnd, &mut placement) == 0
            || GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) == 0
    } {
        return;
    }
    let work_width = info.rcWork.right - info.rcWork.left;
    let work_height = info.rcWork.bottom - info.rcWork.top;
    let width = width.min(work_width);
    let height = height.min(work_height);
    let x = left.clamp(
        info.rcMonitor.left,
        info.rcMonitor.left + work_width - width,
    );
    let y = top.clamp(
        info.rcMonitor.top,
        info.rcMonitor.top + work_height - height,
    );
    placement.rcNormalPosition = RECT {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    };
    unsafe { SetWindowPlacement(hwnd, &placement) };
}

#[cfg(windows)]
unsafe extern "system" fn resize_hit_test(
    hwnd: windows_sys::Win32::Foundation::HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
    subclass: usize,
    _: usize,
) -> isize {
    use windows_sys::Win32::{
        Foundation::RECT,
        UI::{
            HiDpi::GetDpiForWindow,
            Shell::{DefSubclassProc, RemoveWindowSubclass},
            WindowsAndMessaging::{
                GetWindowRect, IsZoomed, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT,
                HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, WM_NCDESTROY, WM_NCHITTEST,
            },
        },
    };
    if message == WM_NCDESTROY {
        unsafe { RemoveWindowSubclass(hwnd, Some(resize_hit_test), subclass) };
    }
    let hit = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    if message != WM_NCHITTEST || hit != HTCLIENT as isize || unsafe { IsZoomed(hwnd) } != 0 {
        return hit;
    }
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
        return hit;
    }
    let edge = (5 * unsafe { GetDpiForWindow(hwnd) }.max(96) / 96) as i32;
    let x = i32::from(lparam as i16);
    let y = i32::from((lparam >> 16) as i16);
    let horizontal = if x < rect.left + edge {
        -1
    } else if x >= rect.right - edge {
        1
    } else {
        0
    };
    let vertical = if y < rect.top + edge {
        -1
    } else if y >= rect.bottom - edge {
        1
    } else {
        0
    };
    (match (horizontal, vertical) {
        (-1, -1) => HTTOPLEFT,
        (1, -1) => HTTOPRIGHT,
        (-1, 1) => HTBOTTOMLEFT,
        (1, 1) => HTBOTTOMRIGHT,
        (-1, _) => HTLEFT,
        (1, _) => HTRIGHT,
        (_, -1) => HTTOP,
        (_, 1) => HTBOTTOM,
        _ => HTCLIENT,
    }) as isize
}
