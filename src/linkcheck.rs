//! Checks whether bookmarked links still work, in background threads.
//!
//! Each link gets one of these results:
//! - **OK**: the page answers normally (a redirect that only adds https, "www." or a trailing
//!   slash still counts as OK).
//! - **Moved**: the page redirects somewhere else. The new address is kept so it can be updated.
//! - **Broken**: the page is gone (404 / 410) or the website's name no longer exists.
//! - **Uncertain**: anything that may be temporary or a refusal to answer robots: timeouts,
//!   server errors, "forbidden", "too many requests"… These are worth a look, not a deletion.
//!
//! Many sites refuse the quick "HEAD" request, so a normal "GET" is tried before giving up.

use std::collections::VecDeque;
use std::net::ToSocketAddrs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::db::{self, Id, LinkStatus};

/// Result of checking one bookmark.
#[derive(Clone, Debug)]
pub struct CheckResult {
    pub id: Id,
    pub status: LinkStatus,
    /// HTTP status code of the final answer, if there was one.
    pub code: Option<u16>,
    /// For "Moved": where the link now leads.
    pub final_url: Option<String>,
    /// A short explanation shown to the user ("Page not found (404)").
    pub detail: String,
}

/// A running check of a list of links.
pub struct Checker {
    queue: Arc<Mutex<VecDeque<(Id, String)>>>,
    results: Receiver<CheckResult>,
    stop: Arc<AtomicBool>,
    running_workers: Arc<AtomicUsize>,
    pub total: usize,
    pub done: usize,
    pub broken: usize,
    pub moved: usize,
    pub uncertain: usize,
}

const WORKERS: usize = 8;
const MAX_REDIRECTS: usize = 8;
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
                          Chrome/131.0 Safari/537.36 MoBeBookmarks/0.6";

impl Checker {
    /// Starts checking `links` (bookmark id and address) in the background.
    pub fn start(links: Vec<(Id, String)>) -> Self {
        Self::with_workers(links, WORKERS)
    }

    /// Like `start`, checking at most `most` links at the same time.
    pub fn with_workers(links: Vec<(Id, String)>, most: usize) -> Self {
        let total = links.len();
        let queue = Arc::new(Mutex::new(VecDeque::from(links)));
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let running = Arc::new(AtomicUsize::new(0));

        let workers = most.min(total.max(1));
        running.store(workers, Ordering::SeqCst);
        // Checked once: if the computer can't look up well-known websites, it is probably
        // offline, and "website not found" must not be reported as broken.
        let online = Arc::new(Mutex::new(None::<bool>));
        for _ in 0..workers {
            let (queue, tx, stop, running, online) =
                (queue.clone(), tx.clone(), stop.clone(), running.clone(), online.clone());
            thread::spawn(move || {
                worker(&queue, &tx, &stop, &online);
                running.fetch_sub(1, Ordering::SeqCst);
            });
        }
        Checker {
            queue,
            results: rx,
            stop,
            running_workers: running,
            total,
            done: 0,
            broken: 0,
            moved: 0,
            uncertain: 0,
        }
    }

    /// Results that arrived since the last call.
    pub fn poll(&mut self) -> Vec<CheckResult> {
        let results: Vec<CheckResult> = self.results.try_iter().collect();
        for r in &results {
            self.done += 1;
            match r.status {
                LinkStatus::Broken => self.broken += 1,
                LinkStatus::Moved => self.moved += 1,
                LinkStatus::Uncertain => self.uncertain += 1,
                _ => {}
            }
        }
        results
    }

    /// Stops after the links being checked right now; the rest are skipped.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut q) = self.queue.lock() {
            q.clear();
        }
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// True once every worker has finished (all links checked, or stopped).
    pub fn finished(&self) -> bool {
        self.running_workers.load(Ordering::SeqCst) == 0
    }
}

fn worker(
    queue: &Mutex<VecDeque<(Id, String)>>,
    tx: &Sender<CheckResult>,
    stop: &AtomicBool,
    online: &Mutex<Option<bool>>,
) {
    let agent = make_agent();
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let Some((id, url)) = queue.lock().ok().and_then(|mut q| q.pop_front()) else { return };
        let is_online = || *online.lock().unwrap().get_or_insert_with(looks_online);
        let mut result = check_url(&agent, &url, &is_online);
        result.id = id;
        if tx.send(result).is_err() {
            return; // the app closed the check
        }
    }
}

fn make_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0) // we follow redirects ourselves to see where they lead
        .timeout_global(Some(Duration::from_secs(20)))
        .timeout_connect(Some(Duration::from_secs(10)))
        .user_agent(USER_AGENT)
        .build()
        .into()
}

/// Whether well-known names can be looked up, i.e. the computer is probably online.
pub fn looks_online() -> bool {
    ["www.google.com:443", "one.one.one.one:443", "www.microsoft.com:443"]
        .iter()
        .any(|host| host.to_socket_addrs().is_ok_and(|mut a| a.next().is_some()))
}

enum Answer {
    Status(u16, Option<String>),
    Failed(ureq::Error),
}

fn ask(agent: &ureq::Agent, url: &str, head: bool) -> Answer {
    let result = if head { agent.head(url).call() } else { agent.get(url).call() };
    match result {
        Ok(resp) => {
            let location = resp.headers().get("location").and_then(|v| v.to_str().ok()).map(|s| s.trim().to_string());
            Answer::Status(resp.status().as_u16(), location)
            // The response body is dropped unread: only the status matters.
        }
        Err(e) => Answer::Failed(e),
    }
}

/// Checks one address. `is_online` is only asked when a website name can't be found.
pub fn check_url(agent: &ureq::Agent, url: &str, is_online: &dyn Fn() -> bool) -> CheckResult {
    let mk = |status, code, final_url, detail: String| CheckResult { id: 0, status, code, final_url, detail };
    let mut current = url.trim().to_string();

    for _ in 0..=MAX_REDIRECTS {
        // HEAD first; many servers mishandle it, so anything but success or a redirect is
        // confirmed with a normal GET.
        let mut answer = ask(agent, &current, true);
        let retry = match &answer {
            Answer::Status(code, _) => !(200..400).contains(code),
            Answer::Failed(ureq::Error::HostNotFound) => false,
            Answer::Failed(_) => true,
        };
        if retry {
            answer = ask(agent, &current, false);
        }

        match answer {
            Answer::Status(code, location) if (300..400).contains(&code) && code != 304 => {
                let Some(location) = location else {
                    return mk(
                        LinkStatus::Uncertain,
                        Some(code),
                        None,
                        format!("Redirect without a destination ({code})"),
                    );
                };
                match url::Url::parse(&current).and_then(|base| base.join(&location)) {
                    Ok(next) => current = next.to_string(),
                    Err(_) => {
                        return mk(
                            LinkStatus::Uncertain,
                            Some(code),
                            None,
                            format!("Redirect to an invalid address ({code})"),
                        );
                    }
                }
            }
            Answer::Status(code, _) if (200..300).contains(&code) || code == 304 => {
                return if db::url_key(&current) != db::url_key(url) {
                    mk(LinkStatus::Moved, Some(code), Some(current.clone()), format!("Now at {current}"))
                } else {
                    mk(LinkStatus::Ok, Some(code), None, format!("OK ({code})"))
                };
            }
            Answer::Status(code @ (404 | 410), _) => {
                let what = if code == 404 { "Page not found" } else { "Page removed" };
                return mk(LinkStatus::Broken, Some(code), None, format!("{what} ({code})"));
            }
            Answer::Status(code, _) => {
                let what = match code {
                    401 => "Needs a sign-in",
                    403 => "The website refused the check",
                    429 => "Too many requests; try again later",
                    500..=599 => "Server error",
                    _ => "Unexpected answer",
                };
                return mk(LinkStatus::Uncertain, Some(code), None, format!("{what} ({code})"));
            }
            Answer::Failed(ureq::Error::HostNotFound) => {
                return if is_online() {
                    mk(LinkStatus::Broken, None, None, "Website not found (the name no longer exists)".into())
                } else {
                    mk(LinkStatus::Uncertain, None, None, "Couldn\u{2019}t look up the website; are you online?".into())
                };
            }
            Answer::Failed(e) => {
                let detail = match e {
                    ureq::Error::Timeout(_) => "No answer (timed out)".to_string(),
                    ureq::Error::ConnectionFailed => "Couldn\u{2019}t connect to the website".to_string(),
                    ureq::Error::BadUri(_) => "Not a valid web address".to_string(),
                    ureq::Error::Tls(_) => "Secure connection failed (certificate problem)".to_string(),
                    other => format!("Couldn\u{2019}t check: {other}"),
                };
                return mk(LinkStatus::Uncertain, None, None, detail);
            }
        }
    }
    mk(LinkStatus::Uncertain, None, None, "Too many redirects".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// A tiny web server for the tests. Paths: /ok, /gone, /moved, /dir, /nohead,
    /// /forbidden, /error, /loop.
    fn serve() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() {
                        return;
                    }
                    loop {
                        let mut h = String::new();
                        if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                            break;
                        }
                    }
                    let mut parts = line.split_whitespace();
                    let method = parts.next().unwrap_or("");
                    let path = parts.next().unwrap_or("");
                    let (status, extra) = match (method, path) {
                        (_, "/ok") | (_, "/dir/") | (_, "/new-place") => ("200 OK", String::new()),
                        (_, "/gone") => ("404 Not Found", String::new()),
                        (_, "/moved") => ("301 Moved Permanently", "Location: /new-place\r\n".into()),
                        (_, "/dir") => ("301 Moved Permanently", "Location: /dir/\r\n".into()),
                        ("HEAD", "/nohead") => ("405 Method Not Allowed", String::new()),
                        ("GET", "/nohead") => ("200 OK", String::new()),
                        (_, "/forbidden") => ("403 Forbidden", String::new()),
                        (_, "/error") => ("503 Service Unavailable", String::new()),
                        (_, "/loop") => ("302 Found", "Location: /loop\r\n".into()),
                        _ => ("404 Not Found", String::new()),
                    };
                    let mut s = stream;
                    let _ = write!(s, "HTTP/1.1 {status}\r\n{extra}Content-Length: 0\r\nConnection: close\r\n\r\n");
                });
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn classifies_answers() {
        let base = serve();
        let agent = make_agent();
        let online = || true;
        let check = |path: &str| check_url(&agent, &format!("{base}{path}"), &online);

        assert_eq!(check("/ok").status, LinkStatus::Ok);
        assert_eq!(check("/dir").status, LinkStatus::Ok, "adding a trailing slash isn't a move");
        assert_eq!(check("/nohead").status, LinkStatus::Ok, "falls back to GET");
        let gone = check("/gone");
        assert_eq!((gone.status, gone.code), (LinkStatus::Broken, Some(404)));
        let moved = check("/moved");
        assert_eq!(moved.status, LinkStatus::Moved);
        assert_eq!(moved.final_url.as_deref(), Some(format!("{base}/new-place").as_str()));
        assert_eq!(check("/forbidden").status, LinkStatus::Uncertain);
        assert_eq!(check("/error").status, LinkStatus::Uncertain);
        assert_eq!(check("/loop").detail, "Too many redirects");
        // Nothing listens on port 9 here: can't connect, which may be temporary.
        assert_eq!(check_url(&agent, "http://127.0.0.1:9/", &online).status, LinkStatus::Uncertain);
    }

    #[test]
    fn checker_runs_in_background() {
        let base = serve();
        let links = vec![(1, format!("{base}/ok")), (2, format!("{base}/gone")), (3, format!("{base}/moved"))];
        let mut c = Checker::start(links);
        let mut all = Vec::new();
        for _ in 0..200 {
            all.extend(c.poll());
            if c.finished() && all.len() == 3 {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        all.extend(c.poll());
        assert_eq!(all.len(), 3);
        assert_eq!((c.done, c.broken, c.moved), (3, 1, 1));
        let gone = all.iter().find(|r| r.id == 2).unwrap();
        assert_eq!(gone.status, LinkStatus::Broken);
    }
}
