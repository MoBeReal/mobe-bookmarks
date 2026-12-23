//! Offline copies of pages: the article (text and pictures) in one HTML file, without the ads,
//! menus and scripts around it. Any browser can open it, with or without a connection.
//!
//! Files are kept in the "Offline copies" folder next to the database, not inside it, so the
//! daily backups stay small.

use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use base64::Engine;
use ureq::ResponseExt;

use crate::db::{Id, OfflineCopy};

const WORKERS: usize = 2;
const MAX_PAGE: u64 = 8 * 1024 * 1024;
const MAX_PICTURE: u64 = 5 * 1024 * 1024;
/// Pictures stop being added when a page reaches this size.
const MAX_TOTAL: usize = 25 * 1024 * 1024;
const MAX_PICTURES: usize = 80;

pub fn folder(db_path: &Path) -> PathBuf {
    db_path.parent().unwrap_or(Path::new(".")).join("Offline copies")
}

#[derive(Clone, Debug)]
pub struct Job {
    pub id: Id,
    pub url: String,
    pub title: String,
    pub manual: bool,
}

/// Saves copies in the background, two at a time.
pub struct Saver {
    queue: Arc<(Mutex<VecDeque<Job>>, Condvar)>,
    results: Receiver<(Id, OfflineCopy)>,
    /// Jobs handed out and not finished yet.
    pub waiting: usize,
}

impl Saver {
    pub fn new(dir: PathBuf) -> Self {
        let queue: Arc<(Mutex<VecDeque<Job>>, Condvar)> = Arc::default();
        let (tx, results) = mpsc::channel();
        for _ in 0..WORKERS {
            let (queue, tx, dir) = (queue.clone(), tx.clone(), dir.clone());
            thread::spawn(move || worker(&queue, &tx, &dir));
        }
        Saver { queue, results, waiting: 0 }
    }

    pub fn add(&mut self, job: Job) {
        let (lock, ready) = &*self.queue;
        if let Ok(mut q) = lock.lock() {
            // What was asked for by hand goes first.
            if job.manual {
                q.push_front(job)
            } else {
                q.push_back(job)
            }
            self.waiting += 1;
            ready.notify_one();
        }
    }

    pub fn poll(&mut self) -> Vec<(Id, OfflineCopy)> {
        let done: Vec<_> = self.results.try_iter().collect();
        self.waiting -= done.len().min(self.waiting);
        done
    }
}

fn worker(queue: &(Mutex<VecDeque<Job>>, Condvar), tx: &Sender<(Id, OfflineCopy)>, dir: &Path) {
    let agent = make_agent();
    loop {
        let job = {
            let Ok(q) = queue.0.lock() else { return };
            let Ok(mut q) = queue.1.wait_while(q, |q| q.is_empty()) else { return };
            q.pop_front()
        };
        let Some(job) = job else { continue };
        let mut copy = OfflineCopy {
            url: job.url.clone(),
            saved_at: chrono::Utc::now().timestamp(),
            file: None,
            error: None,
            bytes: 0,
            manual: job.manual,
        };
        // A strange page must not take the worker down with it.
        let page = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(&agent, &job.url, &job.title)))
            .unwrap_or_else(|_| Err("The page could not be read".into()));
        match page.and_then(|html| write(dir, &job, &html)) {
            Ok((file, bytes)) => {
                copy.file = Some(file);
                copy.bytes = bytes;
            }
            Err(e) => copy.error = Some(e),
        }
        if tx.send((job.id, copy)).is_err() {
            return;
        }
    }
}

fn make_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36",
        )
        .build()
        .into()
}

fn write(dir: &Path, job: &Job, html: &str) -> Result<(String, i64), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not create the folder: {e}"))?;
    // The address is part of the name: ids can be used again after a backup is restored.
    let hash = job.url.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    let name = format!("{}-{:08x}.html", job.id, hash as u32);
    // Written under another name first, so a half-written file never replaces a good one.
    let temp = dir.join(format!("{name}.part"));
    std::fs::write(&temp, html)
        .and_then(|_| std::fs::rename(&temp, dir.join(&name)))
        .map_err(|e| format!("Could not write the file: {e}"))?;
    Ok((name, html.len() as i64))
}

/// Deletes files that no longer belong to a copy (deleted bookmarks, older copies).
pub fn clean(dir: &Path, copies: &HashMap<Id, OfflineCopy>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let kept: std::collections::HashSet<&str> = copies.values().filter_map(|c| c.file.as_deref()).collect();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // Only files this app wrote: "12-0a1b2c3d.html", or an unfinished ".part".
        let ours = name.trim_end_matches(".part").strip_suffix(".html").and_then(|n| n.split_once('-')).is_some_and(
            |(id, hash)| {
                !id.is_empty()
                    && id.bytes().all(|b| b.is_ascii_digit())
                    && hash.len() == 8
                    && hash.bytes().all(|b| b.is_ascii_hexdigit())
            },
        );
        if ours && !kept.contains(name.as_str()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Downloads a page and turns it into one readable file.
fn make(agent: &ureq::Agent, url: &str, title: &str) -> Result<String, String> {
    let resp = agent.get(url).call().map_err(|e| match e {
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => "Could not reach the website".to_string(),
        ureq::Error::Timeout(_) => "The website took too long to answer".to_string(),
        e => format!("Could not download the page: {e}"),
    })?;
    let code = resp.status().as_u16();
    if !(200..300).contains(&code) {
        return Err(match code {
            401 | 403 => format!("The website refused, or needs a sign-in ({code})"),
            404 | 410 => format!("Page not found ({code})"),
            _ => format!("The website answered with error {code}"),
        });
    }
    let kind = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("text/html").to_lowercase();
    if !kind.contains("html") {
        return Err("Not a web page (a PDF, picture or other file)".into());
    }
    let final_url = resp.get_uri().to_string();
    let mut bytes = Vec::new();
    resp.into_body()
        .into_reader()
        .take(MAX_PAGE)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("The download was interrupted: {e}"))?;
    let html = decode(&bytes, &kind);

    let no_article = || "No article found on the page (it may need a sign-in, or be built by scripts)".to_string();
    let mut reader =
        dom_smoothie::Readability::new(html, Some(&final_url), None).map_err(|_| "The page could not be read")?;
    let article = reader.parse().map_err(|_| no_article())?;
    if article.text_content.split_whitespace().count() < 25 {
        return Err(no_article());
    }
    let content = embed_pictures(agent, &article.content, &final_url);
    let title = if article.title.trim().is_empty() { title } else { article.title.trim() };
    Ok(page(title, article.byline.as_deref(), article.lang.as_deref(), url, &content))
}

/// Text of a page in whatever encoding it uses (many older French sites use Windows-1252).
fn decode(bytes: &[u8], content_type: &str) -> String {
    let label = |s: &str| {
        let at = s.find("charset=")? + 8;
        let v = s[at..].trim_start_matches(['"', '\'', ' ']);
        let end = v.find(|c: char| !(c.is_ascii_alphanumeric() || "-_:".contains(c))).unwrap_or(v.len());
        encoding_rs::Encoding::for_label(&v.as_bytes()[..end])
    };
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_lowercase();
    let encoding = label(content_type).or_else(|| label(&start)).unwrap_or(encoding_rs::UTF_8);
    encoding.decode(bytes).0.into_owned()
}

/// Puts the pictures inside the page. Those that can't be downloaded are left out.
fn embed_pictures(agent: &ureq::Agent, content: &str, base: &str) -> String {
    let doc = dom_smoothie_document(content);
    let base = url::Url::parse(base).ok();
    let mut total = 0;
    for (i, img) in doc.select("img").iter().enumerate() {
        // Many sites put a placeholder in "src" and the real address elsewhere.
        let address = ["src", "data-src", "data-original", "data-lazy-src"]
            .iter()
            .filter_map(|a| img.attr(a))
            .map(|v| v.trim().to_string())
            .find(|v| !v.is_empty() && !v.starts_with("data:"))
            .or_else(|| img.attr("srcset").and_then(|v| v.split_whitespace().next().map(str::to_string)));
        let picture = address
            .filter(|_| i < MAX_PICTURES && total < MAX_TOTAL)
            .and_then(|a| base.as_ref()?.join(&a).ok())
            .filter(|u| matches!(u.scheme(), "http" | "https"))
            .and_then(|u| download_picture(agent, u.as_str()));
        match picture {
            Some(data) => {
                total += data.len();
                for a in ["srcset", "sizes", "loading", "width", "height", "style"] {
                    img.remove_attr(a);
                }
                img.set_attr("src", &data);
            }
            None if img.attr("src").is_some_and(|s| s.starts_with("data:image/") && s.len() > 2000) => {}
            None => img.remove(),
        }
    }
    // Things that need a connection or a script to do anything.
    doc.select("iframe, video, audio, object, embed, form, button, input, source, script, style, link").remove();
    // The policy in the finished page blocks scripts anyway; this leaves none to block.
    for el in doc.select("body *").iter() {
        for attr in el.attrs() {
            let name = attr.name.local.to_string();
            let runs = attr.value.trim().to_ascii_lowercase().starts_with("javascript:");
            if name.to_ascii_lowercase().starts_with("on") || runs {
                el.remove_attr(&name);
            }
        }
    }
    doc.select("body").inner_html().to_string()
}

fn dom_smoothie_document(html: &str) -> dom_query::Document {
    dom_query::Document::from(html)
}

fn download_picture(agent: &ureq::Agent, url: &str) -> Option<String> {
    let resp = agent.get(url).call().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let kind = resp.headers().get("content-type")?.to_str().ok()?.split(';').next()?.trim().to_lowercase();
    if !kind.starts_with("image/") || !kind[6..].bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)) {
        return None;
    }
    let mut bytes = Vec::new();
    resp.into_body().into_reader().take(MAX_PICTURE + 1).read_to_end(&mut bytes).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_PICTURE {
        return None;
    }
    Some(format!("data:{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The finished file. The policy at the top stops anything in it from running or connecting.
fn page(title: &str, byline: Option<&str>, lang: Option<&str>, url: &str, content: &str) -> String {
    let title = escape(title);
    let by = byline.map(str::trim).filter(|b| !b.is_empty()).map(|b| format!("{} · ", escape(b))).unwrap_or_default();
    let date = chrono::Local::now().format("%B %-d, %Y");
    let site = escape(&crate::db::domain_of(url));
    let lang = lang.filter(|l| l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')).unwrap_or("");
    let url = escape(url);
    format!(
        r#"<!doctype html>
<html lang="{lang}">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
:root {{ color-scheme: light dark; --bg: #fff; --text: #1f1f1e; --soft: #6b6b68; --line: #e7e7e4; --link: #1d4fae; }}
@media (prefers-color-scheme: dark) {{ :root {{ --bg: #1e1f22; --text: #e8e8e5; --soft: #a8a8a4; --line: #333439; --link: #a8c8ff; }} }}
body {{ background: var(--bg); color: var(--text); font: 18px/1.65 Georgia, "Times New Roman", serif; max-width: 42rem; margin: 0 auto; padding: 2.5rem 1.25rem 5rem; overflow-wrap: break-word; }}
header {{ border-bottom: 1px solid var(--line); margin-bottom: 1.75rem; padding-bottom: 1rem; }}
header h1 {{ font: 700 1.9rem/1.25 "Segoe UI", system-ui, sans-serif; margin: 0 0 .5rem; }}
header p {{ font: .85rem/1.5 "Segoe UI", system-ui, sans-serif; color: var(--soft); margin: 0; }}
h2, h3, h4 {{ font-family: "Segoe UI", system-ui, sans-serif; line-height: 1.3; }}
a {{ color: var(--link); }}
img {{ max-width: 100%; height: auto; border-radius: 6px; }}
figure {{ margin: 1.5rem 0; }}
figcaption {{ font-size: .85rem; color: var(--soft); }}
pre {{ overflow-x: auto; padding: 1rem; border: 1px solid var(--line); border-radius: 8px; }}
pre, code {{ font: .88em/1.5 Consolas, monospace; }}
blockquote {{ margin-left: 0; padding-left: 1rem; border-left: 3px solid var(--line); color: var(--soft); }}
table {{ border-collapse: collapse; display: block; overflow-x: auto; }}
td, th {{ border: 1px solid var(--line); padding: .35rem .6rem; }}
</style>
</head>
<body>
<header>
<h1>{title}</h1>
<p>{by}Saved from <a href="{url}">{site}</a> on {date}</p>
</header>
{content}
</body>
</html>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn serve() -> String {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                let mut buf = [0; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let path = String::from_utf8_lossy(&buf[..n]).split_whitespace().nth(1).unwrap_or("").to_string();
                let text = "Un tr\u{e8}s long paragraphe sur l\u{2019}hiver, avec assez de mots pour ressembler \
                            \u{e0} un vrai article, et des virgules, beaucoup de virgules. "
                    .repeat(4);
                let article = format!(
                    "<html><head><meta charset=windows-1252><title>L\u{2019}hiver &lt;3</title></head><body>\
                     <nav>Menu Accueil Contact</nav><script>alert('no')</script><article><h1>L\u{2019}hiver</h1>\
                     <p onclick=\"alert(1)\">{text}</p><p>{text} <a href=\"/more\">Suite</a></p>\
                     <img src=\"/pic.png\" alt=\"Neige\"><img src=\"/missing.png\" alt=\"Rien\"><p>{text}</p>\
                     </article><footer>Copyright</footer></body></html>"
                );
                let (status, kind, body): (&str, &str, Vec<u8>) = match path.as_str() {
                    "/article" => ("200 OK", "text/html", encoding_rs::WINDOWS_1252.encode(&article).0.into_owned()),
                    "/pic.png" => ("200 OK", "image/png", b"not really a png".to_vec()),
                    "/empty" => ("200 OK", "text/html; charset=utf-8", b"<div id=app></div>".to_vec()),
                    "/file.pdf" => ("200 OK", "application/pdf", b"%PDF".to_vec()),
                    _ => ("404 Not Found", "text/html", Vec::new()),
                };
                let len = body.len();
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
                );
                let _ = s.write_all(head.as_bytes()).and_then(|_| s.write_all(&body));
            }
        });
        base
    }

    #[test]
    fn saves_the_article_with_its_pictures() {
        let base = serve();
        let dir = std::env::temp_dir().join(format!("mobe-offline-{}", std::process::id()));
        let mut saver = Saver::new(dir.clone());
        for (id, path) in [(1, "/article"), (2, "/empty"), (3, "/file.pdf"), (4, "/gone")] {
            saver.add(Job { id, url: format!("{base}{path}"), title: "x".into(), manual: false });
        }
        let mut copies: HashMap<Id, OfflineCopy> = HashMap::new();
        while saver.waiting > 0 {
            copies.extend(saver.poll());
            thread::sleep(Duration::from_millis(10));
        }
        assert!(copies[&2].error.as_ref().unwrap().contains("No article"));
        assert!(copies[&3].error.as_ref().unwrap().contains("Not a web page"));
        assert!(copies[&4].error.as_ref().unwrap().contains("404"));
        let file = copies[&1].file.clone().expect("saved");
        let html = std::fs::read_to_string(dir.join(&file)).unwrap();
        assert!(html.contains("tr\u{e8}s long paragraphe sur l\u{2019}hiver"), "old encoding read correctly");
        assert!(html.contains("<title>L\u{2019}hiver &lt;3</title>"), "title kept, and escaped");
        assert!(html.contains("src=\"data:image/png;base64,"), "picture inside the file");
        assert!(!html.contains("missing.png"), "missing picture left out");
        assert!(html.contains(&format!("href=\"{base}/more\"")), "links still lead to the site");
        assert!(!html.contains("alert(") && !html.contains("<script"), "nothing that runs");
        assert!(!html.contains("Accueil"), "no menu");

        // Cleaning keeps what is in use and what isn't ours.
        std::fs::write(dir.join("9-00000000.html"), "old").unwrap();
        std::fs::write(dir.join("my notes.html"), "mine").unwrap();
        clean(&dir, &copies);
        assert!(dir.join(&file).is_file() && dir.join("my notes.html").is_file());
        assert!(!dir.join("9-00000000.html").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
