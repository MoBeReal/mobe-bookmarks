//! Page pictures for the card view: the one a website offers for links to a page (`og:image`), as
//! seen in messages and on social media.
//!
//! They are fetched in the background the first time a card is shown, made small, and kept in the
//! "Page pictures" folder next to the database (not inside it, so the daily backups stay small).
//! The folder can be deleted; the pictures are fetched again when needed.

use std::collections::{HashSet, VecDeque};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use ureq::ResponseExt;

/// Kept pictures fit in this square.
const MAX_SIDE: u32 = 560;
/// Anything smaller is an icon or a tracking pixel.
const MIN_SIDE: u32 = 80;
const WORKERS: usize = 4;
const MAX_PAGE: u64 = 2 * 1024 * 1024;
const MAX_FILE: u64 = 10 * 1024 * 1024;
/// Pages without a picture are looked at again after this long.
const RETRY: Duration = Duration::from_secs(14 * 24 * 60 * 60);

pub fn folder(db_path: &Path) -> PathBuf {
    db_path.parent().unwrap_or(Path::new(".")).join("Page pictures")
}

/// Pixels ready to be shown.
pub struct Picture {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

type Queue = Arc<(Mutex<VecDeque<String>>, Condvar)>;

/// Finds the pictures of pages, in the folder or else on the web.
pub struct Finder {
    wanted: Sender<String>,
    results: Receiver<(String, Option<Picture>)>,
    /// Asked for and not answered yet.
    pub waiting: usize,
}

impl Finder {
    pub fn new(dir: PathBuf) -> Self {
        let (wanted, asked) = mpsc::channel::<String>();
        let (tx, results) = mpsc::channel();
        let queue: Queue = Arc::default();
        for _ in 0..WORKERS {
            let (queue, tx, dir) = (queue.clone(), tx.clone(), dir.clone());
            thread::spawn(move || worker(&queue, &tx, &dir));
        }
        // Those in the folder are read apart, so they don't wait for slow websites.
        thread::spawn(move || {
            for url in asked {
                let answer = match kept(&dir, &url) {
                    Kept::Picture(p) => Some(p),
                    Kept::None => None,
                    Kept::Unknown => {
                        if let Ok(mut q) = queue.0.lock() {
                            q.push_back(url);
                            queue.1.notify_one();
                        }
                        continue;
                    }
                };
                if tx.send((url, answer)).is_err() {
                    return;
                }
            }
        });
        Finder { wanted, results, waiting: 0 }
    }

    pub fn ask(&mut self, url: &str) {
        if self.wanted.send(url.to_string()).is_ok() {
            self.waiting += 1;
        }
    }

    /// What was found since the last call: (address of the page, its picture if it has one).
    pub fn poll(&mut self) -> Vec<(String, Option<Picture>)> {
        let found: Vec<_> = self.results.try_iter().collect();
        self.waiting -= found.len().min(self.waiting);
        found
    }
}

fn worker(queue: &(Mutex<VecDeque<String>>, Condvar), tx: &Sender<(String, Option<Picture>)>, dir: &Path) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36",
        )
        .build()
        .into();
    loop {
        let url = {
            let Ok(q) = queue.0.lock() else { return };
            let Ok(mut q) = queue.1.wait_while(q, |q| q.is_empty()) else { return };
            // The latest first: those are the cards in view.
            q.pop_back()
        };
        let Some(url) = url else { continue };
        // A strange page or picture must not take the worker down with it.
        let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fetch(&agent, &url))).unwrap_or(Ok(None));
        let picture = match found {
            Ok(jpeg) => {
                // If it can't be written, it is fetched again the next time the app runs.
                let _ = keep(dir, &url, jpeg.as_deref());
                jpeg.and_then(|j| decode(&j))
            }
            Err(Unreachable) => None,
        };
        if tx.send((url, picture)).is_err() {
            return;
        }
    }
}

// ---- the folder -------------------------------------------------------------

fn name(url: &str) -> String {
    let hash = url.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("{hash:016x}")
}

enum Kept {
    Picture(Picture),
    /// The page was looked at, and has no picture.
    None,
    Unknown,
}

fn kept(dir: &Path, url: &str) -> Kept {
    if let Some(p) = file(dir, url).and_then(|jpeg| decode(&jpeg)) {
        return Kept::Picture(p);
    }
    let looked = std::fs::metadata(dir.join(name(url)).with_extension("none")).and_then(|m| m.modified());
    match looked.ok().and_then(|t| t.elapsed().ok()) {
        Some(age) if age < RETRY => Kept::None,
        _ => Kept::Unknown,
    }
}

/// The picture of this page as a JPEG file, if there is one in the folder.
pub fn file(dir: &Path, url: &str) -> Option<Vec<u8>> {
    std::fs::read(dir.join(name(url)).with_extension("jpg")).ok()
}

/// Keeps a picture, or an empty file to remember that there is none.
fn keep(dir: &Path, url: &str, jpeg: Option<&[u8]>) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(name(url));
    match jpeg {
        Some(bytes) => {
            // Under another name first, so a half-written file is never taken for a picture.
            let part = path.with_extension("part");
            std::fs::write(&part, bytes)?;
            std::fs::rename(&part, path.with_extension("jpg"))?;
            let _ = std::fs::remove_file(path.with_extension("none"));
            Ok(())
        }
        None => std::fs::write(path.with_extension("none"), b""),
    }
}

/// Forgets what is known about a page, so that it is looked at again.
pub fn forget(dir: &Path, url: &str) {
    for kind in ["jpg", "none"] {
        let _ = std::fs::remove_file(dir.join(name(url)).with_extension(kind));
    }
}

/// Deletes the pictures of pages that aren't bookmarked any more.
pub fn clean<'a>(dir: &Path, urls: impl Iterator<Item = &'a str>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let used: HashSet<String> = urls.map(name).collect();
    for e in entries.flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        let Some((stem, kind)) = file.split_once('.') else { continue };
        // Only files this app wrote.
        let ours =
            stem.len() == 16 && stem.bytes().all(|b| b.is_ascii_hexdigit()) && matches!(kind, "jpg" | "none" | "part");
        if ours && (!used.contains(stem) || kind == "part") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

// ---- the web ----------------------------------------------------------------

/// The website couldn't be reached, so nothing is known about the page.
struct Unreachable;

/// Finds and downloads a page's picture, as a small JPEG. Ok(None): it has none that can be used.
fn fetch(agent: &ureq::Agent, url: &str) -> Result<Option<Vec<u8>>, Unreachable> {
    if !is_web(url) {
        return Ok(None);
    }
    let Some((bytes, kind, address)) = get(agent, url, MAX_PAGE, |kind| kind.contains("html") || is_image(kind))?
    else {
        return Ok(None);
    };
    if is_image(&kind) {
        // The bookmark is a picture itself; a big one was cut off above.
        let whole = if (bytes.len() as u64) < MAX_PAGE {
            Some(bytes)
        } else {
            get(agent, url, MAX_FILE, is_image)?.map(|(bytes, ..)| bytes)
        };
        return Ok(whole.and_then(|b| shrink(&b)));
    }
    let Ok(base) = url::Url::parse(&address) else { return Ok(None) };
    for link in picture_links(&String::from_utf8_lossy(&bytes)) {
        let Ok(link) = base.join(&link) else { continue };
        if is_web(link.as_str())
            && let Ok(Some((bytes, ..))) = get(agent, link.as_str(), MAX_FILE, is_image)
            && let Some(jpeg) = shrink(&bytes)
        {
            return Ok(Some(jpeg));
        }
    }
    Ok(None)
}

fn is_web(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn is_image(kind: &str) -> bool {
    // Drawings (SVG) can't be read here, and are nearly always logos.
    kind.starts_with("image/") && !kind.contains("svg")
}

/// Downloads at most `limit` bytes, if it is a kind of file that is `wanted`. Returns also what
/// kind it is, and the address it came from in the end.
#[allow(clippy::type_complexity)]
fn get(
    agent: &ureq::Agent,
    url: &str,
    limit: u64,
    wanted: impl Fn(&str) -> bool,
) -> Result<Option<(Vec<u8>, String, String)>, Unreachable> {
    let resp = agent.get(url).call().map_err(|_| Unreachable)?;
    // Such as "too many requests": it may answer another day.
    if matches!(resp.status().as_u16(), 429 | 500..) {
        return Err(Unreachable);
    }
    let kind = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("text/html").to_lowercase();
    if !resp.status().is_success() || !wanted(&kind) {
        return Ok(None);
    }
    let address = resp.get_uri().to_string();
    let mut bytes = Vec::new();
    resp.into_body().into_reader().take(limit).read_to_end(&mut bytes).map_err(|_| Unreachable)?;
    Ok(Some((bytes, kind, address)))
}

/// The pictures a page offers for links to it, best first.
fn picture_links(html: &str) -> Vec<String> {
    let doc = dom_query::Document::from(html);
    let mut links: Vec<String> = Vec::new();
    for (selector, attribute) in [
        (r#"meta[property="og:image:secure_url"], meta[property="og:image"], meta[name="og:image"]"#, "content"),
        (r#"meta[name="twitter:image"], meta[property="twitter:image"], meta[name="twitter:image:src"]"#, "content"),
        (r#"link[rel="image_src"]"#, "href"),
    ] {
        for el in doc.select(selector).iter() {
            let link = el.attr(attribute).map(|v| v.trim().to_string()).unwrap_or_default();
            if !link.is_empty() && !links.contains(&link) {
                links.push(link);
            }
        }
    }
    links.truncate(4);
    links
}

// ---- pictures ---------------------------------------------------------------

/// Reads a picture, but not one that would take up all the memory.
fn read(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().ok()
}

/// Any common picture as a small JPEG.
fn shrink(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut picture = read(bytes)?;
    if picture.width() < MIN_SIDE || picture.height() < MIN_SIDE {
        return None;
    }
    if picture.width() > MAX_SIDE || picture.height() > MAX_SIDE {
        picture = picture.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle);
    }
    // JPEG has no transparency: what is see-through becomes white.
    let rgba = picture.to_rgba8();
    let rgb = image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let on_white = |c: u8| ((c as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8;
        image::Rgb([on_white(r), on_white(g), on_white(b)])
    });
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 84).encode_image(&rgb).ok()?;
    Some(out)
}

fn decode(jpeg: &[u8]) -> Option<Picture> {
    let picture = read(jpeg)?.to_rgba8();
    Some(Picture { size: [picture.width() as usize, picture.height() as usize], rgba: picture.into_raw() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 30, 0]))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    fn serve(hits: Arc<AtomicUsize>) -> String {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                hits.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let path = String::from_utf8_lossy(&buf[..n]).split_whitespace().nth(1).unwrap_or("").to_string();
                let page = |head: &str| ("200 OK", "text/html", format!("<head>{head}</head><p>Hi</p>").into_bytes());
                let (status, kind, body) = match path.as_str() {
                    // The first one is gone, the second too small.
                    "/page" => page(
                        r#"<meta property="og:image" content="/gone.png"><meta property='og:image' content='tiny.png'>
                           <meta content="/big.png?a=1&amp;b=2" name="twitter:image">"#,
                    ),
                    "/big.png?a=1&b=2" => ("200 OK", "image/png", png(1200, 630)),
                    "/tiny.png" => ("200 OK", "image/png", png(16, 16)),
                    "/plain" => page("<title>No picture</title>"),
                    "/busy" => ("503 Service Unavailable", "text/html", Vec::new()),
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
    fn finds_keeps_and_forgets() {
        let hits = Arc::new(AtomicUsize::new(0));
        let base = serve(hits.clone());
        let dir = std::env::temp_dir().join(format!("mobe-pictures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pages = ["/page", "/big.png?a=1&b=2", "/plain", "/busy", "/file.pdf"].map(|p| format!("{base}{p}"));
        let ask = |pages: &[String]| {
            let mut finder = Finder::new(dir.clone());
            pages.iter().for_each(|p| finder.ask(p));
            let mut found = std::collections::HashMap::new();
            let started = std::time::Instant::now();
            while finder.waiting > 0 && started.elapsed().as_secs() < 30 {
                found.extend(finder.poll());
                thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(finder.waiting, 0);
            found
        };
        let found = ask(&pages);
        let picture = found[&pages[0]].as_ref().expect("the one that works is used");
        assert_eq!(picture.size, [560, 294]);
        assert!(picture.rgba[..3].iter().all(|c| *c > 250), "see-through becomes white");
        assert!(found[&pages[1]].is_some(), "a bookmarked picture is its own picture");
        assert!(pages[2..].iter().all(|p| found[p].is_none()));

        // The second time nothing is downloaded, except from the website that was busy.
        let before = hits.load(Ordering::SeqCst);
        let again = ask(&pages);
        assert!(again[&pages[0]].is_some() && again[&pages[2]].is_none());
        assert_eq!(hits.load(Ordering::SeqCst), before + 1);

        // A page that isn't bookmarked any more; other files are left alone.
        std::fs::write(dir.join("holiday.jpg"), "mine").unwrap();
        clean(&dir, pages[1..].iter().map(String::as_str));
        assert!(file(&dir, &pages[0]).is_none() && file(&dir, &pages[1]).is_some());
        assert!(dir.join("holiday.jpg").is_file());
        forget(&dir, &pages[1]);
        assert!(file(&dir, &pages[1]).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
