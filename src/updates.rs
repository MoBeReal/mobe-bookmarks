//! Updates: asks GitHub for the latest release, compares its version with this one and, when the
//! user says so, downloads it and puts it in place of this one.
//!
//! Windows doesn't let a running program be overwritten, but it can be renamed. So the new files
//! are written next to the old ones first, then the old ones are renamed to ".old" and the new
//! ones take their names. If any of that fails, everything goes back to how it was. The ".old"
//! files are removed the next time the app starts.

use std::ffi::OsString;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "https://api.github.com/repos/MoBeReal/mobe-bookmarks/releases/latest";
const RELEASES: &str = "https://github.com/MoBeReal/mobe-bookmarks/releases";
/// Only files from this app's own releases are ever installed.
const DOWNLOADS: &str = "https://github.com/MoBeReal/mobe-bookmarks/releases/download/";

/// The programs in a release's zip.
const APP: &str = "mobe-bookmarks.exe";
const HELPER: &str = "mobe-bookmarks-host.exe";
const README: &str = "README.md";
/// Far more than a release takes; stops a wrong file from filling the disk.
const MAX_SIZE: u64 = 300 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// "0.10.0" (without the "v").
    pub version: String,
    pub notes: String,
    /// The release's page on github.com.
    pub page_url: String,
    /// The Windows zip, if the release has one.
    pub download_url: Option<String>,
    /// The zip's SHA-256 in hexadecimal, and its size, as GitHub gives them.
    pub sha256: Option<String>,
    pub size: u64,
}

/// The latest release. Takes up to 15 seconds, so it is run on a background thread.
pub fn latest() -> Result<Release, String> {
    fetch(LATEST)
}

fn fetch(url: &str) -> Result<Release, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .user_agent(concat!("MoBeBookmarks/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut answer = agent
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Could not reach GitHub: {e}"))?;
    match answer.status().as_u16() {
        200 => {}
        404 => return Err("No release was found on GitHub.".into()),
        403 | 429 => return Err("GitHub is limiting requests right now. Try again in an hour.".into()),
        code => return Err(format!("GitHub answered with error {code}.")),
    }
    let text = answer.body_mut().read_to_string().map_err(|e| format!("Could not read GitHub\u{2019}s answer: {e}"))?;
    let release: Value = serde_json::from_str(&text).map_err(|e| format!("Unexpected answer from GitHub: {e}"))?;
    from_github(&release).ok_or("Unexpected answer from GitHub.".into())
}

/// Only links to GitHub are ever opened.
fn github_url(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).filter(|u| u.starts_with("https://github.com/")).map(str::to_string)
}

fn is_sha256(hex: &str) -> bool {
    hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

fn from_github(v: &Value) -> Option<Release> {
    let version = v.get("tag_name")?.as_str()?.trim_start_matches(['v', 'V']).to_string();
    let assets = v.get("assets").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let zip = assets
        .iter()
        .find(|a| a.get("name").and_then(Value::as_str).is_some_and(|n| n.to_lowercase().ends_with("windows-x64.zip")));
    Some(Release {
        version,
        notes: v.get("body").and_then(Value::as_str).unwrap_or("").trim().to_string(),
        page_url: github_url(v.get("html_url")).unwrap_or_else(|| RELEASES.into()),
        download_url: zip.and_then(|a| github_url(a.get("browser_download_url"))),
        sha256: zip
            .and_then(|a| a.get("digest")?.as_str()?.strip_prefix("sha256:"))
            .filter(|h| is_sha256(h))
            .map(str::to_lowercase),
        size: zip.and_then(|a| a.get("size")?.as_u64()).unwrap_or(0),
    })
}

impl Release {
    pub fn is_newer(&self) -> bool {
        is_newer(&self.version, CURRENT)
    }

    /// Whether the app can install it: it is one of this app's downloads, and can be checked.
    pub fn is_installable(&self) -> bool {
        self.sha256.is_some() && self.download_url.as_ref().is_some_and(|u| u.starts_with(DOWNLOADS))
    }

    /// Kept in the settings, so the notice is still there the next time the app starts.
    pub fn to_setting(&self) -> String {
        json!({
            "version": self.version, "notes": self.notes,
            "page_url": self.page_url, "download_url": self.download_url,
            "sha256": self.sha256, "size": self.size,
        })
        .to_string()
    }

    pub fn from_setting(text: &str) -> Option<Release> {
        let v: Value = serde_json::from_str(text).ok()?;
        Some(Release {
            version: v.get("version")?.as_str()?.to_string(),
            notes: v.get("notes").and_then(Value::as_str).unwrap_or("").to_string(),
            page_url: github_url(v.get("page_url")).unwrap_or_else(|| RELEASES.into()),
            download_url: github_url(v.get("download_url")),
            sha256: v.get("sha256").and_then(Value::as_str).filter(|h| is_sha256(h)).map(str::to_string),
            size: v.get("size").and_then(Value::as_u64).unwrap_or(0),
        })
    }
}

// -------------------------------------------------------------------------
// Installing
// -------------------------------------------------------------------------

/// The app to start once this one has closed, after an update.
static RESTART: OnceLock<PathBuf> = OnceLock::new();

/// Asks for the app at `exe` to be started when this one has closed.
pub fn restart_with(exe: PathBuf) {
    let _ = RESTART.set(exe);
}

/// Called when the window has closed and everything is saved: starts the new version, if there is one.
pub fn restart_if_asked() {
    if let Some(exe) = RESTART.get() {
        // If it can't be started, the user starts it as usual; the update itself is in place.
        let _ = std::process::Command::new(exe).spawn();
    }
}

/// Downloads a release and installs it over the program at `app`, which may be running.
/// `progress` counts the bytes downloaded so far.
pub fn download_and_install(release: &Release, app: &Path, progress: &AtomicU64) -> Result<(), String> {
    let (Some(url), Some(sha256), true) = (&release.download_url, &release.sha256, release.is_installable()) else {
        return Err("This version can\u{2019}t be installed from here.".into());
    };
    let zip = download(url, sha256, progress)?;
    install(&zip, app)
}

fn download(url: &str, sha256: &str, progress: &AtomicU64) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_resolve(Some(Duration::from_secs(15)))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(15 * 60)))
        .http_status_as_error(false)
        .user_agent(concat!("MoBeBookmarks/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let answer = agent.get(url).call().map_err(|e| format!("Could not download the update: {e}"))?;
    if !answer.status().is_success() {
        return Err(format!("Could not download the update: GitHub answered with error {}.", answer.status().as_u16()));
    }
    let mut reader = answer.into_body().into_reader().take(MAX_SIZE);
    let mut zip = Vec::new();
    let mut part = vec![0; 64 * 1024];
    loop {
        match reader.read(&mut part) {
            Ok(0) => break,
            Ok(n) => {
                zip.extend_from_slice(&part[..n]);
                progress.store(zip.len() as u64, Ordering::Relaxed);
            }
            Err(e) => return Err(format!("The download was interrupted: {e}")),
        }
    }
    let digest = ring::digest::digest(&ring::digest::SHA256, &zip);
    let hex: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    if hex != sha256 {
        return Err("The download didn\u{2019}t arrive intact, so it wasn\u{2019}t installed. Try again.".into());
    }
    Ok(zip)
}

/// "name.exe" -> "name.exe.old".
fn with_ending(path: &Path, ending: &str) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_owned();
    name.push(ending);
    PathBuf::from(name)
}

/// The files an update replaces, for the app at `app`: (name in the zip, where it goes).
/// The app itself keeps the name it has, in case it was renamed.
fn targets(app: &Path) -> [(&'static str, PathBuf); 3] {
    let dir = app.parent().unwrap_or(Path::new("."));
    [(APP, app.to_path_buf()), (HELPER, dir.join(HELPER)), (README, dir.join(README))]
}

/// Virus scanners often hold a new file for a moment, so this is tried a few times.
fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Err(_) if tries < 10 && from.exists() => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(200));
            }
            r => return r,
        }
    }
}

/// Puts the programs in `zip` in place of the ones next to `app`: all of them, or none.
fn install(zip: &[u8], app: &Path) -> Result<(), String> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(zip)).map_err(|e| format!("The update can\u{2019}t be read: {e}"))?;
    let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    for (name, target) in targets(app) {
        // The README is only replaced where there is one.
        if name == README && !target.is_file() {
            continue;
        }
        let inside = archive
            .file_names()
            .flatten()
            .find(|n| n.rsplit(['/', '\\']).next() == Some(name))
            .map(|n| n.into_owned())
            .ok_or_else(|| format!("The update is incomplete: {name} is missing."))?;
        let mut bytes = Vec::new();
        archive
            .by_name(&inside)
            .map_err(|e| e.to_string())
            .and_then(|f| f.take(MAX_SIZE).read_to_end(&mut bytes).map_err(|e| e.to_string()))
            .map_err(|e| format!("The update can\u{2019}t be read: {e}"))?;
        files.push((target, bytes));
    }

    let clean = |files: &[(PathBuf, Vec<u8>)]| {
        for (target, _) in files {
            let _ = fs::remove_file(with_ending(target, ".new"));
        }
    };
    let write = |target: &Path, bytes: &[u8]| -> std::io::Result<()> {
        let mut f = fs::File::create(with_ending(target, ".new"))?;
        f.write_all(bytes)?;
        f.sync_all()
    };
    for (target, bytes) in &files {
        if let Err(e) = write(target, bytes) {
            clean(&files);
            return Err(format!("Could not write to the app\u{2019}s folder: {e}. Nothing was changed."));
        }
    }

    // From here on, whatever was done is taken back if something fails.
    let mut replaced: Vec<(&Path, bool)> = Vec::new();
    for (target, _) in &files {
        let old = with_ending(target, ".old");
        let existed = target.exists();
        let result = if existed { rename(target, &old) } else { Ok(()) }.and_then(|_| {
            rename(&with_ending(target, ".new"), target).inspect_err(|_| {
                if existed {
                    let _ = rename(&old, target);
                }
            })
        });
        if let Err(e) = result {
            for (target, existed) in replaced.iter().rev() {
                let _ = fs::remove_file(target);
                if *existed {
                    let _ = rename(&with_ending(target, ".old"), target);
                }
            }
            clean(&files);
            return Err(format!("Could not replace the app: {e}. The version you have is still in place."));
        }
        replaced.push((target, existed));
    }
    Ok(())
}

/// At startup: removes what the last update replaced. The old version may still be closing, so
/// this is tried for a few seconds (on a background thread).
pub fn clean_up(app: &Path) {
    for _ in 0..10 {
        let mut left = false;
        for (_, target) in targets(app) {
            let old = with_ending(&target, ".old");
            left |= old.exists() && fs::remove_file(&old).is_err();
        }
        if !left {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// "0.10.1" is newer than "0.9.3"; anything that isn't a version is never newer.
fn is_newer(remote: &str, current: &str) -> bool {
    let parse = |v: &str| -> Option<Vec<u64>> {
        let numbers = v.split(['-', '+']).next()?;
        let mut parts = numbers.split('.').map(|p| p.parse().ok()).collect::<Option<Vec<u64>>>()?;
        parts.resize(3, 0);
        Some(parts)
    };
    matches!((parse(remote), parse(current)), (Some(r), Some(c)) if r > c)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compares_versions() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(is_newer("0.5.0-beta", "0.4.0"));
        assert!(!is_newer("0.4.0", "0.4.0"));
        assert!(!is_newer("0.3.9", "0.4.0"));
        assert!(!is_newer("nightly", "0.4.0"));
    }

    #[test]
    fn asks_and_reads_the_answer() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/latest", server.local_addr().unwrap());
        std::thread::spawn(move || {
            let body = r#"{"tag_name":"v99.1.0","body":"- Faster\r\n","html_url":"https://evil.example/",
                "assets":[{"name":"notes.txt","browser_download_url":"https://github.com/x/notes.txt"},
                {"name":"MoBeBookmarks-v99.1.0-windows-x64.zip","browser_download_url":"https://github.com/x/a.zip",
                "size":7,"digest":"sha256:ZZ"}]}"#;
            for status in ["200 OK", "404 Not Found"] {
                let (mut s, _) = server.accept().unwrap();
                let _ = s.read(&mut [0; 2048]);
                let len = body.len();
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n");
                s.write_all((head + body).as_bytes()).unwrap();
            }
        });
        let r = fetch(&url).unwrap();
        assert_eq!(r.version, "99.1.0");
        assert!(r.is_newer());
        assert_eq!(r.notes, "- Faster");
        assert_eq!(r.page_url, RELEASES, "links elsewhere aren't used");
        assert_eq!(r.download_url.as_deref(), Some("https://github.com/x/a.zip"));
        assert_eq!((r.size, r.sha256.as_deref()), (7, None), "not a checksum");
        assert!(!r.is_installable());
        assert_eq!(Release::from_setting(&r.to_setting()), Some(r.clone()));
        let sha256 = Some("0f".repeat(32));
        let r = Release { sha256, ..r };
        assert!(!r.is_installable(), "not one of this app's downloads");
        let r = Release { download_url: Some(format!("{DOWNLOADS}v99.1.0/a.zip")), ..r };
        assert!(r.is_installable());
        assert_eq!(Release::from_setting(&r.to_setting()), Some(r));
        assert!(fetch(&url).unwrap_err().contains("No release"));
    }

    fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(bytes).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mobe-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> =
            fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    /// Not a test: what "installs_over_a_running_program" runs.
    #[test]
    #[ignore]
    fn keeps_running_for_a_while() {
        if std::env::var_os("MOBE_TEST_WAIT").is_some() {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    #[test]
    fn installs_over_a_running_program() {
        let dir = test_dir("running");
        let app = dir.join(APP);
        fs::copy(std::env::current_exe().unwrap(), &app).unwrap();
        fs::write(dir.join(HELPER), "old helper").unwrap();
        let mut running = std::process::Command::new(&app)
            .args(["--ignored", "--exact", "updates::tests::keeps_running_for_a_while"])
            .env("MOBE_TEST_WAIT", "1")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert!(running.try_wait().unwrap().is_none(), "still running");

        let zip = make_zip(&[
            ("MoBe/README.md", b"r"),
            ("MoBe/mobe-bookmarks-host.exe", b"h2"),
            ("MoBe/mobe-bookmarks.exe", b"a2"),
        ]);
        install(&zip, &app).unwrap();
        assert_eq!(fs::read(&app).unwrap(), b"a2");
        assert_eq!(fs::read(dir.join(HELPER)).unwrap(), b"h2");
        assert!(running.try_wait().unwrap().is_none(), "the old version isn't disturbed");
        running.kill().unwrap();
        running.wait().unwrap();
        clean_up(&app);
        assert_eq!(names(&dir), [HELPER, APP], "no leftovers, and no README where there was none");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_install_changes_nothing() {
        let dir = test_dir("failed");
        // The app was renamed by the user.
        let app = dir.join("My bookmarks.exe");
        fs::write(&app, "a1").unwrap();
        fs::write(dir.join(HELPER), "h1").unwrap();
        assert!(install(b"not a zip", &app).is_err());
        let incomplete = make_zip(&[("x/mobe-bookmarks.exe", b"a2")]);
        assert!(install(&incomplete, &app).unwrap_err().contains("incomplete"));
        assert_eq!(names(&dir), ["My bookmarks.exe", HELPER]);

        // The helper can't be replaced: a folder is in the way of its old copy.
        fs::create_dir_all(dir.join("mobe-bookmarks-host.exe.old/x")).unwrap();
        let good = make_zip(&[("x/mobe-bookmarks.exe", b"a2"), ("x/mobe-bookmarks-host.exe", b"h2")]);
        assert!(install(&good, &app).unwrap_err().contains("still in place"));
        assert_eq!((fs::read(&app).unwrap(), fs::read(dir.join(HELPER)).unwrap()), (b"a1".to_vec(), b"h1".to_vec()));
        fs::remove_dir_all(dir.join("mobe-bookmarks-host.exe.old")).unwrap();
        assert_eq!(names(&dir), ["My bookmarks.exe", HELPER]);

        // A second update before the first one's leftovers are gone.
        fs::write(dir.join(README), "r1").unwrap();
        let good = make_zip(&[("mobe-bookmarks.exe", b"a2"), ("mobe-bookmarks-host.exe", b"h2"), ("README.md", b"r2")]);
        install(&good, &app).unwrap();
        install(&good, &app).unwrap();
        assert_eq!(fs::read(&app).unwrap(), b"a2");
        assert_eq!(fs::read(dir.join(README)).unwrap(), b"r2");
        clean_up(&app);
        assert_eq!(names(&dir), ["My bookmarks.exe", README, HELPER]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn downloads_are_checked() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a.zip", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                let _ = s.read(&mut [0; 2048]);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc");
            }
        });
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let progress = AtomicU64::new(0);
        assert_eq!(download(&url, abc, &progress).unwrap(), b"abc");
        assert_eq!(progress.load(Ordering::Relaxed), 3);
        assert!(download(&url, &"0".repeat(64), &progress).unwrap_err().contains("intact"));
    }
}
