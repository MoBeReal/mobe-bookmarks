//! Connecting the app to browsers: puts the extension's files and the helper program in the
//! data folder, and tells the browsers where the helper is ("native messaging host").
//!
//! On Windows the browsers find the helper through the registry (current user only, so no
//! administrator rights are needed). Opera, Vivaldi and others read Chrome's key.

use std::path::{Path, PathBuf};

/// The helper's name, as the extension asks for it.
pub const HOST_NAME: &str = "com.mobe.bookmarks";
/// The extension's id. It is fixed by the public key in its manifest, so it is the same in
/// every browser and on every computer.
pub const EXTENSION_ID: &str = "eoghclbnnfjdpihicicdgeefgflbpmfk";

/// The extension's files, built into the app so it can always install the matching version.
const EXTENSION_FILES: &[(&str, &[u8])] = &[
    ("background.js", include_bytes!("../extension/background.js")),
    ("popup.html", include_bytes!("../extension/popup.html")),
    ("popup.css", include_bytes!("../extension/popup.css")),
    ("popup.js", include_bytes!("../extension/popup.js")),
    ("icons/icon16.png", include_bytes!("../extension/icons/icon16.png")),
    ("icons/icon32.png", include_bytes!("../extension/icons/icon32.png")),
    ("icons/icon48.png", include_bytes!("../extension/icons/icon48.png")),
    ("icons/icon128.png", include_bytes!("../extension/icons/icon128.png")),
    // Last: once it is there, the extension loads its new files.
    ("manifest.json", include_bytes!("../extension/manifest.json")),
];

const HELPER_EXE: &str = if cfg!(windows) { "mobe-bookmarks-host.exe" } else { "mobe-bookmarks-host" };

/// Registry keys (under HKEY_CURRENT_USER) where Chromium-based browsers look for helpers.
#[cfg(windows)]
const REGISTRY_KEYS: &[&str] = &[
    r"Software\Google\Chrome\NativeMessagingHosts",
    r"Software\Chromium\NativeMessagingHosts",
    r"Software\Microsoft\Edge\NativeMessagingHosts",
    r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts",
];

/// The folder to choose with "Load unpacked" in the browser.
pub fn extension_dir() -> PathBuf {
    crate::data_dir().join("Browser extension")
}

/// Where the helper program and its description for the browsers are kept.
fn helper_dir() -> PathBuf {
    crate::data_dir().join("Browser helper")
}

fn manifest_path() -> PathBuf {
    helper_dir().join(format!("{HOST_NAME}.json"))
}

/// The helper built next to the app (`cargo build` makes both).
fn built_helper() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let helper = exe.parent()?.join(HELPER_EXE);
    helper.is_file().then_some(helper)
}

/// Whether "Connect browsers" has been done (and not undone).
pub fn is_connected() -> bool {
    manifest_path().is_file() && helper_dir().join(HELPER_EXE).is_file()
}

/// Writes the extension's files into `dir`, replacing older ones.
pub fn write_extension(dir: &Path) -> std::io::Result<()> {
    for (name, bytes) in EXTENSION_FILES {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if std::fs::read(&path).ok().as_deref() != Some(*bytes) {
            std::fs::write(&path, bytes)?;
        }
    }
    Ok(())
}

/// The version of the extension's files that are in the folder now.
pub fn installed_extension() -> Option<String> {
    let manifest = std::fs::read(extension_dir().join("manifest.json")).ok()?;
    let manifest: serde_json::Value = serde_json::from_slice(&manifest).ok()?;
    Some(manifest.get("version")?.as_str()?.to_string())
}

/// The description browsers read to find and allow the helper.
pub fn host_manifest(helper: &Path) -> String {
    let manifest = serde_json::json!({
        "name": HOST_NAME,
        "description": "MoBe Bookmarks helper: saves pages from the browser extension",
        "path": helper,
        "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{EXTENSION_ID}/")],
    });
    serde_json::to_string_pretty(&manifest).unwrap_or_default()
}

/// Copies the helper if it changed (a new version was built). A copy is used so that
/// rebuilding the app never breaks the browsers, and the build folder can be cleaned.
fn update_helper() -> Result<PathBuf, String> {
    let target = helper_dir().join(HELPER_EXE);
    let Some(source) = built_helper() else {
        if target.is_file() {
            return Ok(target);
        }
        return Err(format!(
            "The helper program ({HELPER_EXE}) wasn\u{2019}t found next to the app. Build it with \
             \u{201C}cargo build --release\u{201D} in the project folder, then try again."
        ));
    };
    let same = match (std::fs::metadata(&source), std::fs::metadata(&target)) {
        (Ok(a), Ok(b)) => a.len() == b.len() && a.modified().ok() <= b.modified().ok(),
        _ => false,
    };
    if !same {
        std::fs::create_dir_all(helper_dir()).map_err(|e| e.to_string())?;
        // The browser may be running the old one for a moment; then it is copied next time.
        if let Err(e) = std::fs::copy(&source, &target)
            && !target.is_file()
        {
            return Err(format!("Could not copy the helper program: {e}"));
        }
    }
    Ok(target)
}

/// "Connect browsers": installs the extension's files and the helper, and registers the helper.
/// Returns where the browsers were told about it.
pub fn connect() -> Result<Vec<String>, String> {
    write_extension(&extension_dir()).map_err(|e| format!("Could not write the extension\u{2019}s files: {e}"))?;
    let helper = update_helper()?;
    std::fs::write(manifest_path(), host_manifest(&helper)).map_err(|e| format!("Could not write {e}"))?;
    let result = register(&manifest_path());
    if result.is_err() {
        let _ = std::fs::remove_file(manifest_path());
    }
    result
}

/// Undoes `connect`, apart from the extension's files (the browser may still be using them).
pub fn disconnect() -> Result<(), String> {
    unregister();
    let _ = std::fs::remove_file(manifest_path());
    let _ = std::fs::remove_file(helper_dir().join(HELPER_EXE));
    Ok(())
}

/// At startup: if connected, keep the extension's files and the helper up to date with this
/// version of the app. Problems are ignored here; "Connect browsers" reports them.
pub fn refresh_if_connected() {
    if is_connected() {
        let _ = write_extension(&extension_dir());
        if let Ok(helper) = update_helper() {
            let _ = std::fs::write(manifest_path(), host_manifest(&helper));
        }
    }
}

#[cfg(windows)]
fn reg(args: &[&str]) -> std::io::Result<std::process::Output> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("reg").args(args).creation_flags(CREATE_NO_WINDOW).output()
}

#[cfg(windows)]
fn register(manifest: &Path) -> Result<Vec<String>, String> {
    let value = manifest.to_string_lossy();
    let mut done = Vec::new();
    for key in REGISTRY_KEYS {
        let key = format!(r"HKCU\{key}\{HOST_NAME}");
        let out = reg(&["add", &key, "/ve", "/t", "REG_SZ", "/d", &value, "/f"])
            .map_err(|e| format!("Could not run the registry tool: {e}"))?;
        if !out.status.success() {
            return Err(format!("Could not write to the registry: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        done.push(key);
    }
    Ok(done)
}

#[cfg(windows)]
fn unregister() {
    for key in REGISTRY_KEYS {
        let _ = reg(&["delete", &format!(r"HKCU\{key}\{HOST_NAME}"), "/f"]);
    }
}

/// Folders (under the home folder) where browsers on Linux and macOS look for helpers.
#[cfg(not(windows))]
fn host_dirs() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else { return Vec::new() };
    let browsers: &[&str] = if cfg!(target_os = "macos") {
        &[
            "Library/Application Support/Google/Chrome",
            "Library/Application Support/Chromium",
            "Library/Application Support/Microsoft Edge",
            "Library/Application Support/BraveSoftware/Brave-Browser",
            "Library/Application Support/Vivaldi",
            "Library/Application Support/com.operasoftware.Opera",
        ]
    } else {
        &[
            ".config/google-chrome",
            ".config/chromium",
            ".config/microsoft-edge",
            ".config/BraveSoftware/Brave-Browser",
            ".config/vivaldi",
            ".config/opera",
        ]
    };
    browsers.iter().map(|b| home.join(b)).filter(|d| d.is_dir()).map(|d| d.join("NativeMessagingHosts")).collect()
}

#[cfg(not(windows))]
fn register(manifest: &Path) -> Result<Vec<String>, String> {
    let text = std::fs::read(manifest).map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    for dir in host_dirs() {
        let target = dir.join(format!("{HOST_NAME}.json"));
        if std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&target, &text)).is_ok() {
            done.push(target.display().to_string());
        }
    }
    if done.is_empty() {
        return Err("No supported browser was found.".into());
    }
    Ok(done)
}

#[cfg(not(windows))]
fn unregister() {
    for dir in host_dirs() {
        let _ = std::fs::remove_file(dir.join(format!("{HOST_NAME}.json")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_matches_its_id() {
        // The id comes from the manifest's public key: first 32 hex digits of its SHA-256,
        // written with the letters a-p. A wrong key would stop the helper from answering.
        let manifest: serde_json::Value =
            serde_json::from_slice(include_bytes!("../extension/manifest.json")).expect("valid manifest");
        assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"), "extension version follows the app");
        assert!(manifest["key"].as_str().is_some_and(|k| k.len() > 300));
        let host: serde_json::Value = serde_json::from_str(&host_manifest(Path::new("/x/helper"))).unwrap();
        assert_eq!(host["allowed_origins"][0], format!("chrome-extension://{EXTENSION_ID}/"));
        assert_eq!(host["name"], HOST_NAME);
    }

    #[test]
    fn writes_extension_files() {
        let dir = std::env::temp_dir().join(format!("mobe-ext-{}", std::process::id()));
        write_extension(&dir).unwrap();
        assert!(dir.join("icons/icon128.png").is_file());
        write_extension(&dir).unwrap(); // a second time changes nothing
        std::fs::remove_dir_all(dir).unwrap();
    }
}
