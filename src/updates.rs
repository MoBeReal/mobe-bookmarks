//! "Check for updates": asks GitHub for the latest release and compares its version with this
//! one. Nothing is downloaded or installed; the app only offers to open the download.

use std::time::Duration;

use serde_json::{Value, json};

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "https://api.github.com/repos/MoBeReal/mobe-bookmarks/releases/latest";
const RELEASES: &str = "https://github.com/MoBeReal/mobe-bookmarks/releases";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// "0.10.0" (without the "v").
    pub version: String,
    pub notes: String,
    /// The release's page on github.com.
    pub page_url: String,
    /// The Windows zip, if the release has one.
    pub download_url: Option<String>,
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
    })
}

impl Release {
    pub fn is_newer(&self) -> bool {
        is_newer(&self.version, CURRENT)
    }

    /// Kept in the settings, so the notice is still there the next time the app starts.
    pub fn to_setting(&self) -> String {
        json!({
            "version": self.version, "notes": self.notes,
            "page_url": self.page_url, "download_url": self.download_url,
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
        })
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
    use std::io::{Read, Write};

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
                {"name":"MoBeBookmarks-v99.1.0-windows-x64.zip","browser_download_url":"https://github.com/x/a.zip"}]}"#;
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
        assert_eq!(Release::from_setting(&r.to_setting()), Some(r));
        assert!(fetch(&url).unwrap_err().contains("No release"));
    }
}
