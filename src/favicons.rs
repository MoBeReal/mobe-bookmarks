//! Website icons ("favicons"), fetched in the background and kept in the database.
//!
//! For each website (by domain) the home page is read to find the icon it declares
//! (`<link rel="icon" …>`); if there is none, `/favicon.ico` is tried. The icon is shrunk to
//! 32×32 and saved as PNG, so each site is only fetched once. Sites without a usable icon
//! keep their letter tile and are tried again after a week.

use std::collections::{HashSet, VecDeque};
use std::io::Read;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use ureq::ResponseExt;

/// Icons are stored at this size.
pub const SIZE: u32 = 32;
const WORKERS: usize = 4;
const MAX_PAGE: u64 = 512 * 1024;
const MAX_ICON: u64 = 512 * 1024;

pub struct Fetcher {
    queue: Arc<(Mutex<VecDeque<String>>, Condvar)>,
    results: Receiver<(String, Option<Vec<u8>>)>,
    requested: HashSet<String>,
}

impl Default for Fetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Fetcher {
    pub fn new() -> Self {
        let queue: Arc<(Mutex<VecDeque<String>>, Condvar)> = Arc::new((Mutex::new(VecDeque::new()), Condvar::new()));
        let (tx, rx) = mpsc::channel();
        for _ in 0..WORKERS {
            let (queue, tx) = (queue.clone(), tx.clone());
            thread::spawn(move || worker(&queue, &tx));
        }
        Fetcher { queue, results: rx, requested: HashSet::new() }
    }

    /// Asks for a site's icon (only the first request for a domain does anything).
    pub fn request(&mut self, domain: &str) {
        if domain.is_empty() || !self.requested.insert(domain.to_string()) {
            return;
        }
        let (lock, cvar) = &*self.queue;
        if let Ok(mut q) = lock.lock() {
            q.push_back(domain.to_string());
            cvar.notify_one();
        }
    }

    /// Icons that arrived since the last call: (domain, PNG bytes or None if the site has none).
    pub fn poll(&mut self) -> Vec<(String, Option<Vec<u8>>)> {
        self.results.try_iter().collect()
    }

    pub fn busy(&self) -> bool {
        self.queue.0.lock().map(|q| !q.is_empty()).unwrap_or(false)
    }
}

fn worker(queue: &(Mutex<VecDeque<String>>, Condvar), tx: &Sender<(String, Option<Vec<u8>>)>) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) MoBeBookmarks/0.8")
        .build()
        .into();
    loop {
        let domain = {
            let (lock, cvar) = queue;
            let Ok(mut q) = lock.lock() else { return };
            loop {
                if let Some(d) = q.pop_front() {
                    break d;
                }
                q = match cvar.wait(q) {
                    Ok(q) => q,
                    Err(_) => return,
                };
            }
        };
        // Unreachable sites aren't reported, so they are tried again the next time.
        if let Ok(icon) = fetch(&agent, &format!("https://{domain}/"))
            && tx.send((domain, icon)).is_err()
        {
            return;
        }
    }
}

/// Err: the site couldn't be reached at all. Ok(None): it answered, but not with this file.
fn get(agent: &ureq::Agent, url: &str, limit: u64) -> Result<Option<(Vec<u8>, String)>, ()> {
    let resp = agent.get(url).call().map_err(|_| ())?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let final_url = resp.get_uri().to_string();
    let mut bytes = Vec::new();
    if resp.into_body().into_reader().take(limit).read_to_end(&mut bytes).is_err() {
        return Ok(None);
    }
    Ok(Some((bytes, final_url)))
}

/// Finds and downloads a site's icon, returned as a 32×32 PNG.
/// Ok(None): the site has no usable icon. Err: the site couldn't be reached (offline, gone…),
/// so nothing should be remembered and it is tried again next time.
/// The site couldn't be reached at all.
#[derive(Debug)]
pub struct Unreachable;

pub fn fetch(agent: &ureq::Agent, home: &str) -> Result<Option<Vec<u8>>, Unreachable> {
    let mut candidates: Vec<String> = Vec::new();
    let mut base = home.to_string();
    let mut reached = false;
    if let Ok(answer) = get(agent, home, MAX_PAGE) {
        reached = true;
        if let Some((page, final_url)) = answer {
            base = final_url;
            candidates.extend(icon_links(&String::from_utf8_lossy(&page)));
        }
    }
    candidates.push("/favicon.ico".into());
    let base = url::Url::parse(&base).map_err(|_| Unreachable)?;
    for href in candidates {
        let Ok(url) = base.join(&href) else { continue };
        match get(agent, url.as_str(), MAX_ICON) {
            Ok(Some((bytes, _))) => {
                reached = true;
                if let Some(png) = to_png(&bytes) {
                    return Ok(Some(png));
                }
            }
            Ok(None) => reached = true,
            Err(()) => {}
        }
    }
    if reached { Ok(None) } else { Err(Unreachable) }
}

/// Icon addresses declared in a page, best first (larger and PNG before others; SVG skipped).
pub fn icon_links(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let head_end = lower.find("</head").unwrap_or(lower.len().min(200_000));
    let mut found: Vec<(i32, String)> = Vec::new();
    let mut i = 0;
    while let Some(p) = lower[i..head_end].find("<link") {
        let start = i + p;
        let Some(end) = lower[start..head_end].find('>').map(|e| start + e) else { break };
        let tag = &html[start..end];
        let tag_lower = &lower[start..end];
        i = end;
        let rel = attr(tag, tag_lower, "rel").unwrap_or_default().to_ascii_lowercase();
        if !rel
            .split_whitespace()
            .any(|r| r == "icon" || r == "apple-touch-icon" || r == "apple-touch-icon-precomposed")
        {
            continue;
        }
        let Some(href) = attr(tag, tag_lower, "href") else { continue };
        let href = href.replace("&amp;", "&");
        if href.to_ascii_lowercase().contains(".svg") || attr(tag, tag_lower, "type").is_some_and(|t| t.contains("svg"))
        {
            continue; // can't draw SVG
        }
        let size: i32 = attr(tag, tag_lower, "sizes")
            .and_then(|s| s.split(['x', 'X']).next().and_then(|n| n.trim().parse().ok()))
            .unwrap_or(if rel.contains("apple") { 180 } else { 16 });
        // Prefer sizes close to 32–64 px, then bigger ones, then small ones.
        let score = match size {
            32..=96 => 300 - (size - 48).abs(),
            97.. => 200 - size / 10,
            _ => 100 + size,
        };
        found.push((score, href));
    }
    found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    found.into_iter().map(|(_, h)| h).collect()
}

fn attr(tag: &str, tag_lower: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(p) = tag_lower[from..].find(name) {
        let at = from + p;
        from = at + name.len();
        if at > 0 && !tag_lower.as_bytes()[at - 1].is_ascii_whitespace() {
            continue;
        }
        let rest = tag_lower[from..].trim_start();
        if !rest.starts_with('=') {
            continue;
        }
        let value = tag[tag.len() - rest.len() + 1..].trim_start();
        return Some(match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or("").to_string(),
            _ => {
                // Unquoted: up to the next space. A "/" right before the end of the tag is the
                // self-closing mark (<link href=x.png/>), not part of the address.
                let token = value.split(char::is_whitespace).next().unwrap_or("");
                let last = value[token.len()..].trim().is_empty();
                if last && token.len() > 1 { token.trim_end_matches('/').to_string() } else { token.to_string() }
            }
        });
    }
    None
}

/// Decodes any common image format and returns it as a 32×32 PNG.
pub fn to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    if img.width() < 8 || img.height() < 8 {
        return None;
    }
    let img = img.resize_exact(SIZE, SIZE, image::imageops::FilterType::Triangle).to_rgba8();
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// Decodes a stored PNG into RGBA pixels for display.
pub fn decode(png: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.to_rgba8();
    Some((img.width() as usize, img.height() as usize, img.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    fn png_bytes(size: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(size, size, image::Rgba([200, 30, 30, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn finds_icon_links() {
        let html = r#"<html><head>
            <link rel="stylesheet" href="/a.css">
            <link rel="icon" type="image/svg+xml" href="/icon.svg">
            <link rel="icon" sizes="16x16" href="/fav16.png">
            <link rel="shortcut icon" href="/favicon.ico">
            <link rel="icon" sizes="48x48" href="/fav48.png?v=1&amp;x=2">
            <link rel="apple-touch-icon" href="/apple.png">
        </head><body><link rel="icon" href="/ignored-in-body.png"></body></html>"#;
        let links = icon_links(html);
        assert_eq!(links[0], "/fav48.png?v=1&x=2");
        assert!(!links.iter().any(|l| l.contains("svg") || l.contains("ignored")));
        assert!(links.contains(&"/favicon.ico".to_string()));
    }

    #[test]
    fn fetches_and_shrinks() {
        let icon = png_bytes(64);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let icon = icon.clone();
                thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    loop {
                        let mut h = String::new();
                        if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                            break;
                        }
                    }
                    let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let (status, body): (&str, Vec<u8>) = match path.as_str() {
                        "/" => ("200 OK", b"<html><head><link rel=icon href=/img/i.png/></head></html>".to_vec()),
                        "/img/i.png" => ("200 OK", icon),
                        _ => ("404 Not Found", Vec::new()),
                    };
                    let mut s = stream;
                    let _ =
                        write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = s.write_all(&body);
                });
            }
        });
        let agent: ureq::Agent =
            ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).build().into();
        let png = fetch(&agent, &format!("http://{addr}/")).unwrap().expect("icon found");
        // Nothing listens on port 9: unreachable, not "no icon".
        assert!(fetch(&agent, "http://127.0.0.1:9/").is_err());
        let (w, h, _) = decode(&png).unwrap();
        assert_eq!((w, h), (32, 32));
    }
}
