//! The Windows side of the glass backdrop.

use std::ffi::c_void;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{
    DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_COLOR_NONE,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmExtendFrameIntoClientArea,
    DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, RDW_ERASE, RDW_INVALIDATE, RedrawWindow};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::WindowsAndMessaging::{GCLP_HBRBACKGROUND, SetClassLongPtrW};
use windows_sys::w;

/// `DWMWA_REDIRECTIONBITMAP_ALPHA`, from Windows 11 24H2. Newer than `windows-sys`.
const REDIRECTION_BITMAP_ALPHA: i32 = 39;

/// Sets one of the window's attributes; false if Windows doesn't know it.
fn set(hwnd: HWND, attribute: i32, value: u32) -> bool {
    // SAFETY: `value` outlives the call, and every attribute used here is four bytes.
    unsafe { DwmSetWindowAttribute(hwnd, attribute as u32, (&raw const value).cast::<c_void>(), 4) >= 0 }
}

pub fn set_backdrop(window: &impl HasWindowHandle, on: bool, dark: bool) -> bool {
    let Ok(handle) = window.window_handle() else { return false };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return false };
    let hwnd = handle.hwnd.get() as HWND;

    set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, dark.into());
    if !on {
        set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE as u32);
        set(hwnd, DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT);
        set(hwnd, DWMWA_TEXT_COLOR, DWMWA_COLOR_DEFAULT);
        extend_frame(hwnd, 0);
        return true;
    }

    // Behind what egui draws, every window has an older drawing layer. It has to be see-through
    // too, or it covers the glass. Since 24H2, Windows ignores its transparency unless asked
    // not to (older versions don't know this attribute, and don't need it). Black with this
    // brush has an alpha of zero, so it erases the layer to nothing, also after resizing.
    set(hwnd, REDIRECTION_BITMAP_ALPHA, 1);
    // SAFETY: `hwnd` is this app's own open window, and a stock brush never goes away.
    unsafe {
        SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, GetStockObject(BLACK_BRUSH) as isize);
        RedrawWindow(hwnd, std::ptr::null(), std::ptr::null_mut(), RDW_INVALIDATE | RDW_ERASE);
    }
    // The glass belongs to the window's frame; this stretches the frame over the whole window.
    let done = extend_frame(hwnd, -1) && set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW as u32);
    // An accent colour on title bars would be painted over the glass. Its text colour is
    // chosen for that accent colour, so that has to be set as well.
    if done {
        set(hwnd, DWMWA_CAPTION_COLOR, DWMWA_COLOR_NONE);
        set(hwnd, DWMWA_TEXT_COLOR, if dark { 0x00F0_F0F0 } else { 0x001F_1F1F });
    } else {
        extend_frame(hwnd, 0);
    }
    done
}

fn extend_frame(hwnd: HWND, margin: i32) -> bool {
    let margins =
        MARGINS { cxLeftWidth: margin, cxRightWidth: margin, cyTopHeight: margin, cyBottomHeight: margin };
    // SAFETY: `margins` outlives the call.
    unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) >= 0 }
}

/// Settings > Personalization > Colors > Transparency effects. On if it can't be read.
pub fn transparency_effects() -> bool {
    let mut value = 1u32;
    let mut size = 4u32;
    // SAFETY: `value` has room for the four bytes that `size` promises.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast::<c_void>(),
            &mut size,
        )
    };
    result != 0 || value != 0
}
