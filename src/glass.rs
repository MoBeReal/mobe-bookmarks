//! Glass effects: on Windows 11, whatever is behind the window shows, blurred, through the
//! sidebar and the title bar ("Acrylic"). Everywhere, floating elements get a translucent, glassy look.
//!
//! The backdrop needs a see-through window, which is set up when the app starts. Should a
//! graphics driver not cope with that and the app not get as far as showing its window, the
//! next start notices and turns glass off (see `start` and `started`).

use eframe::NativeOptions;
use eframe::egui_wgpu::WgpuSetup;

use crate::db::Db;

#[cfg(windows)]
mod win;

/// "on" or "off"; on if never set.
pub const SETTING: &str = "glass";
/// Present from the start of the app until its window has been drawn a few times.
const STARTING: &str = "glass_starting";

/// The backdrop needs Windows 11, version 22H2 or later.
pub fn backdrop_supported() -> bool {
    #[cfg(windows)]
    {
        windows_version::OsVersion::current().build >= 22621
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Whether to start with a see-through window. Remembers that a start is under way.
pub fn start(db: &Db) -> bool {
    if db.setting(SETTING).as_deref() == Some("off") || !backdrop_supported() {
        return false;
    }
    if db.setting(STARTING).as_deref() == Some("yes") {
        // The last start with glass never got going.
        failed(db);
        return false;
    }
    // If this can't be written there would be no way back, so better without glass.
    db.set_setting(STARTING, "yes").is_ok()
}

pub fn started(db: &Db) {
    let _ = db.set_setting(STARTING, "no");
}

/// Starting with glass failed: turn it off.
pub fn failed(db: &Db) {
    let _ = db.set_setting(SETTING, "off");
    // The app tells the user the next time it opens.
    let _ = db.set_setting("glass_notice", "yes");
    started(db);
}

/// Asks for a see-through window. On Windows only DirectX 12 can do that, through a
/// "composition visual".
pub fn see_through(options: &mut NativeOptions) {
    use eframe::wgpu;
    options.viewport = std::mem::take(&mut options.viewport).with_transparent(true);
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = wgpu::Backends::DX12;
        setup.instance_descriptor.backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
    }
}

/// Whether Windows itself has transparency effects switched on. Without them the glass is
/// one solid colour.
pub fn transparency_effects() -> bool {
    #[cfg(windows)]
    {
        win::transparency_effects()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// Puts the glass backdrop behind the window (or takes it away). False if that isn't possible.
pub fn set_backdrop(frame: &eframe::Frame, on: bool, dark: bool) -> bool {
    #[cfg(windows)]
    {
        win::set_backdrop(frame, on, dark)
    }
    #[cfg(not(windows))]
    {
        let _ = (frame, on, dark);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_up_a_see_through_window() {
        let mut options = NativeOptions::default();
        see_through(&mut options);
        assert_eq!(options.viewport.transparent, Some(true));
        let WgpuSetup::CreateNew(setup) = &options.wgpu_options.wgpu_setup else { panic!("new setup") };
        assert_eq!(setup.instance_descriptor.backends, eframe::wgpu::Backends::DX12);
    }
}
