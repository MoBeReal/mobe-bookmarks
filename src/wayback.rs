//! Finds copies of dead pages in the Internet Archive's Wayback Machine.
//!
//! Its "availability" service answers with the copy closest to a date. The date used is when
//! the bookmark was added: that copy is most likely to show the page as it was saved, rather
//! than an error page or whatever replaced it.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::db::Id;

const SERVICE: &str = "https://archive.org/wayback/available";

/// A copy in the Wayback Machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub url: String,
    pub date: chrono::NaiveDate,
}

impl Snapshot {
    pub fn date_text(&self) -> String {
        self.date.format("%B %-d, %Y").to_string()
    }
}

/// `Ok(None)`: the archive has no copy of the page.
pub type Found = Result<Option<Snapshot>, String>;

/// One page to look for.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub id: Id,
    pub url: String,
    pub added_at: i64,
}

/// A search running in the background; stops when dropped.
pub struct Finder {
    results: Receiver<(Id, Found)>,
    stop: Arc<AtomicBool>,
}

impl Finder {
    pub fn start(pages: Vec<Wanted>) -> Self {
        #[allow(unused_mut)]
        let mut service = SERVICE.to_string();
        // For trying the dialog with a local stand-in; not in release builds.
        #[cfg(debug_assertions)]
        if let Ok(s) = std::env::var("MOBE_WAYBACK_SERVICE") {
            service = s;
        }
        Self::start_at(service, pages, Duration::from_millis(700))
    }

    /// One page after the other with a pause in between: the archive is a free public service
    /// and turns away computers that ask too quickly.
    fn start_at(service: String, pages: Vec<Wanted>, pause: Duration) -> Self {
        let (tx, results) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        thread::spawn(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_global(Some(Duration::from_secs(30)))
                .user_agent(concat!("MoBeBookmarks/", env!("CARGO_PKG_VERSION")))
                .build()
                .into();
            let mut queue = VecDeque::from(pages);
            while let Some(page) = queue.pop_front() {
                let mut found = find(&agent, &service, &page);
                if found.is_err() && !stopped.load(Ordering::Relaxed) {
                    // Often just busy: wait a little and ask once more.
                    thread::sleep(pause * 4);
                    found = find(&agent, &service, &page);
                }
                if stopped.load(Ordering::Relaxed) || tx.send((page.id, found)).is_err() {
                    return;
                }
                if !queue.is_empty() {
                    thread::sleep(pause);
                }
            }
        });
        Finder { results, stop }
    }

    pub fn poll(&mut self) -> Vec<(Id, Found)> {
        self.results.try_iter().collect()
    }
}

impl Drop for Finder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn find(agent: &ureq::Agent, service: &str, page: &Wanted) -> Found {
    let date = chrono::DateTime::from_timestamp(page.added_at, 0).unwrap_or_default().format("%Y%m%d").to_string();
    let mut answer = agent
        .get(service)
        .query("url", &page.url)
        .query("timestamp", &date)
        .call()
        .map_err(|e| format!("Could not reach the Wayback Machine: {e}"))?;
    match answer.status().as_u16() {
        200 => {}
        429 => return Err("The Wayback Machine is busy. Try again in a few minutes.".into()),
        code => return Err(format!("The Wayback Machine answered with error {code}.")),
    }
    let text = answer.body_mut().read_to_string().map_err(|e| format!("Could not read the answer: {e}"))?;
    let json: Value = serde_json::from_str(&text).map_err(|_| "Unexpected answer from the Wayback Machine.")?;
    Ok(snapshot(&json))
}

fn snapshot(json: &Value) -> Option<Snapshot> {
    let c = json.get("archived_snapshots")?.get("closest")?;
    // Copies of error pages are no help.
    if c.get("available")?.as_bool() != Some(true) || !c.get("status")?.as_str()?.starts_with('2') {
        return None;
    }
    let stamp = c.get("timestamp")?.as_str()?;
    let date = chrono::NaiveDate::parse_from_str(stamp.get(..8)?, "%Y%m%d").ok()?;
    let url = c.get("url")?.as_str()?;
    let rest = url.strip_prefix("http://").or(url.strip_prefix("https://"))?;
    // Only links to the archive itself are ever used.
    rest.starts_with("web.archive.org/web/").then(|| Snapshot { url: format!("https://{rest}"), date })
}

/// Whether an address is already a copy in the Wayback Machine.
pub fn is_archived(url: &str) -> bool {
    crate::db::domain_of(url) == "web.archive.org"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::Mutex;

    #[test]
    fn finds_copies() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let service = format!("http://{}/available", server.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        thread::spawn(move || {
            let copy = |status: &str, url: &str| {
                format!(
                    r#"{{"url":"x","archived_snapshots":{{"closest":{{"status":"{status}","available":true,
                    "url":"{url}","timestamp":"20190304112233"}}}}}}"#
                )
            };
            let good = copy("200", "http://web.archive.org/web/20190304112233/http://a.example/?x=1&y=2");
            for (status, body) in [
                ("200 OK", good.clone()),
                ("200 OK", r#"{"url":"x","archived_snapshots":{}}"#.to_string()),
                ("200 OK", copy("404", "http://web.archive.org/web/20190304112233/http://c.example/")),
                ("200 OK", copy("200", "http://evil.example/web.archive.org/web/1/")),
                ("503 Busy", String::new()),
                ("200 OK", good),
                ("429 Slow down", String::new()),
                ("429 Slow down", String::new()),
            ] {
                let (mut s, _) = server.accept().unwrap();
                let mut buf = [0; 2048];
                let n = s.read(&mut buf).unwrap();
                log.lock().unwrap().push(String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_string());
                let len = body.len();
                write!(s, "HTTP/1.1 {status}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}").unwrap();
            }
        });
        let pages =
            (1..=6).map(|id| Wanted { id, url: "http://a.example/?x=1&y=2".into(), added_at: 1_551_700_000 }).collect();
        let finder = Finder::start_at(service, pages, Duration::from_millis(1));
        let found: Vec<Found> = (0..6).map(|_| finder.results.recv().unwrap().1).collect();
        let copy = found[0].clone().unwrap().unwrap();
        assert_eq!(copy.url, "https://web.archive.org/web/20190304112233/http://a.example/?x=1&y=2");
        assert_eq!(copy.date_text(), "March 4, 2019");
        assert_eq!(found[1], Ok(None));
        assert_eq!(found[2], Ok(None), "a copy of an error page");
        assert_eq!(found[3], Ok(None), "not the archive");
        assert!(matches!(found[4], Ok(Some(_))), "asks again when busy");
        assert!(found[5].as_ref().unwrap_err().contains("busy"));
        let first = &asked.lock().unwrap()[0];
        assert!(first.contains("url=http%3A%2F%2Fa.example%2F%3Fx%3D1%26y%3D2"), "{first}");
        assert!(first.contains("timestamp=20190304"), "{first}");
        assert!(is_archived(&copy.url) && !is_archived("https://a.example/web.archive.org"));
    }
}
