//! Leaves out the parts of an address that only tell a website where a visitor came from
//! (`?utm_source=…`, `?fbclid=…`). What a page may need to open, such as `?v=…`, stays.

/// Codes that mean the same on every website.
const ANYWHERE: &[&str] = &[
    // Campaigns, in newsletters and advertisements. A * stands for any ending.
    "utm_*",
    "mtm_*",
    "hsa_*",
    "itm_campaign",
    "itm_medium",
    "itm_source",
    "at_campaign",
    "at_medium",
    "cmpid",
    "s_cid",
    "sc_cid",
    "mkt_tok",
    "srsltid",
    "_openstat",
    "wickedid",
    "rb_clickid",
    "irclickid",
    "epik",
    // Clicks: Google, Facebook, Instagram, Microsoft, Yandex, X, TikTok, LinkedIn, Pinterest.
    "gclid",
    "gclsrc",
    "dclid",
    "gbraid",
    "wbraid",
    "_ga",
    "_gl",
    "fbclid",
    "fb_action_ids",
    "fb_action_types",
    "fb_source",
    "fb_ref",
    "igshid",
    "igsh",
    "msclkid",
    "yclid",
    "twclid",
    "ttclid",
    "li_fat_id",
    // Newsletter services: Mailchimp, HubSpot, Omeda, Vero, MailerLite.
    "mc_cid",
    "mc_eid",
    "mc_tc",
    "_hsenc",
    "_hsmi",
    "__hsfp",
    "__hssc",
    "__hstc",
    "hsctatracking",
    "oly_anon_id",
    "oly_enc_id",
    "vero_conv",
    "vero_id",
    "ml_subscriber",
    "ml_subscriber_hash",
    "_branch_match_id",
    // Yahoo and its other websites.
    "guccounter",
    "guce_referrer",
    "guce_referrer_sig",
];

/// Codes of one website. A name ending in a dot is for all its countries: "amazon." is amazon.ca too.
const ON_WEBSITES: &[(&[&str], &[&str])] = &[
    (&["youtube.com", "youtu.be"], &["si", "pp", "feature"]),
    (&["spotify.com"], &["si"]),
    (&["twitter.com", "x.com"], &["s", "t", "cn", "ref_src", "ref_url"]),
    (
        &["facebook.com"],
        &[
            "__cft__*",
            "__tn__",
            "__xts__*",
            "mibextid",
            "sfnsn",
            "ref",
            "refsrc",
            "refid",
            "fref",
            "hc_ref",
            "_rdr",
            "_rdc",
            "rdid",
            "share_url",
            "paipv",
            "eav",
            "wtsid",
            "comment_tracking",
        ],
    ),
    (
        &["tiktok.com"],
        &[
            "_r",
            "_t",
            "is_from_webapp",
            "is_copy_url",
            "sender_device",
            "sender_web_id",
            "web_id",
            "tt_from",
            "u_code",
            "share_app_id",
            "share_item_id",
            "share_link_id",
            "share_iid",
            "social_sharing",
        ],
    ),
    (
        &["reddit.com"],
        &["share_id", "rdt", "ref", "ref_source", "ref_campaign", "correlation_id", "$deep_link", "%24deep_link"],
    ),
    (&["linkedin.com"], &["trk", "trkinfo", "trackingid", "refid", "lipi", "rcm", "originalsubdomain"]),
    (
        &["amazon."],
        &[
            "ref",
            "ref_",
            "pd_rd_*",
            "pf_rd_*",
            "content-id",
            "qid",
            "sr",
            "sprefix",
            "crid",
            "dib",
            "dib_tag",
            "_encoding",
            "dchild",
            "linkcode",
            "linkid",
            "creative",
            "creativeasin",
            "camp",
            "ascsubtag",
            "tag",
            "cv_ct_*",
            "aaxitk",
            "hsa_cr_id",
            "social_share",
            "starsleft",
            "skiptwisterog",
            "refrid",
        ],
    ),
    (
        &["ebay."],
        &[
            "_trkparms",
            "_trksid",
            "_from",
            "mkevt",
            "mkcid",
            "mkrid",
            "campid",
            "toolid",
            "customid",
            "itmmeta",
            "itmprp",
            "amdata",
            "ssspo",
            "sssrc",
            "ssuid",
            "widget_ver",
            "media",
        ],
    ),
    (
        &["aliexpress.", "alibaba.com", "taobao.com", "tmall.com"],
        &[
            "spm",
            "scm",
            "scm_id",
            "scm-url",
            "algo_expid",
            "algo_pvid",
            "algo_exp_id",
            "pdp_npi",
            "pvid",
            "btsid",
            "ws_ab_test",
            "gps-id",
            "aff_*",
            "curpageloguid",
            "utparam-url",
            "utparam",
            "terminal_id",
            "afsmartredirect",
        ],
    ),
    (&["etsy.com"], &["click_key", "click_sum", "organic_search_click", "ref", "ga_*", "frs", "sts"]),
    (&["walmart.com", "walmart.ca"], &["ath*", "from", "sid"]),
    (&["imdb.com"], &["ref_", "pf_rd_*"]),
    (&["netflix.com"], &["trackid", "tctx", "trkid"]),
    (&["steampowered.com"], &["snr"]),
    (&["medium.com"], &["source"]),
    (&["substack.com"], &["r", "showwelcomeonshare", "triedredirect", "isfreemail"]),
    (&["nytimes.com"], &["smid", "smtyp", "partner", "emc"]),
    (&["cbc.ca"], &["cmp", "__vfz"]),
    (&["bbc.com", "bbc.co.uk"], &["ocid", "at_*", "xtor"]),
    (&["msn.com"], &["ocid", "cvid", "ei", "pc"]),
];

/// Searches keep what was searched for, and lose the rest.
const ON_SEARCHES: &[(&str, &[&str])] = &[
    (
        "google.",
        &[
            "ved", "ei", "oq", "gs_*", "sca_esv", "sca_upv", "sxsrf", "uact", "sclient", "source", "sourceid", "ie",
            "rlz", "aqs", "biw", "bih", "dpr", "iflsig", "fbs", "ictx", "cshid", "vet",
        ],
    ),
    ("bing.com", &["form", "cvid", "qs", "sp", "sc", "sk", "pq", "ghsh", "ghacc", "ghpl", "lq"]),
];

fn on_website(host: &str, site: &str) -> bool {
    let starts = |h: &str| if site.ends_with('.') { h.starts_with(site) } else { h == site };
    starts(host) || host.match_indices('.').any(|(i, _)| starts(&host[i + 1..]))
}

fn listed(name: &str, list: &[&str]) -> bool {
    list.iter().any(|l| l.strip_suffix('*').map_or(*l == name, |start| name.starts_with(start)))
}

/// An address in three parts: up to the "?", between it and the "#", and from the "#" on.
fn split(url: &str) -> (&str, Option<&str>, &str) {
    let (rest, hash) = url.split_at(url.find('#').unwrap_or(url.len()));
    match rest.split_once('?') {
        Some((page, query)) => (page, Some(query), hash),
        None => (rest, None, hash),
    }
}

fn is_web(url: &str) -> bool {
    let starts = |p: &str| url.get(..p.len()).is_some_and(|s| s.eq_ignore_ascii_case(p));
    starts("http://") || starts("https://")
}

/// Whether this address can be shortened at all. In a copy from the Wayback Machine, the codes
/// are part of the address of the copy.
fn may_change(url: &str) -> bool {
    is_web(url) && !crate::wayback::is_archived(url)
}

/// The address without its tracking codes, exactly as it was otherwise.
pub fn clean(url: &str) -> String {
    let (page, query, hash) = split(url);
    // Amazon also has them in the path, as in /dp/B000/ref=sr_1_1.
    let amazon = page.contains("/ref=");
    if (query.is_none() && !amazon) || !may_change(url) {
        return url.to_string();
    }
    let host = crate::db::domain_of(url);
    let mut page = page.to_string();
    if amazon
        && on_website(&host, "amazon.")
        && let Some(i) = page.rfind("/ref=")
        && !page[i + 1..].contains('/')
    {
        page.truncate(i);
    }
    let Some(query) = query else { return page + hash };

    let path = page.splitn(4, '/').nth(3).unwrap_or("");
    let mut lists: Vec<&[&str]> = vec![ANYWHERE];
    lists.extend(ON_WEBSITES.iter().filter(|(sites, _)| sites.iter().any(|s| on_website(&host, s))).map(|(_, l)| *l));
    // On a product's page, what was searched for to get there says nothing.
    if on_website(&host, "amazon.") && ["dp/", "gp/product/"].iter().any(|p| page.contains(&format!("/{p}"))) {
        lists.push(&["keywords"]);
    }
    if path == "search" {
        lists.extend(ON_SEARCHES.iter().filter(|(site, _)| on_website(&host, site)).map(|(_, l)| *l));
    }
    let parts: Vec<&str> = query.split('&').collect();
    let kept: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|p| {
            let name = p.split('=').next().unwrap_or("").to_ascii_lowercase();
            !lists.iter().any(|l| listed(&name, l))
        })
        .collect();
    if kept.len() == parts.len() {
        return format!("{page}?{query}{hash}");
    }
    let query = kept.join("&");
    if query.is_empty() { page + hash } else { format!("{page}?{query}{hash}") }
}

/// The address without anything from the "?" on (a "#section" stays). None if it has no "?".
pub fn without_query(url: &str) -> Option<String> {
    let (page, query, hash) = split(url);
    (query.is_some() && may_change(url)).then(|| format!("{page}{hash}"))
}

/// Whether what follows the "?" says which page this is, as far as can be told: a video, a
/// search, an article's number.
pub fn needs_query(url: &str) -> bool {
    const NAMES: &[&str] = &[
        "v",
        "q",
        "p",
        "id",
        "list",
        "query",
        "search",
        "s",
        "k",
        "page_id",
        "story_fbid",
        "fbid",
        "article",
        "tbm",
        "search_query",
        "keyword",
        "keywords",
        "item",
        "itemid",
        "product",
        "sku",
        "t",
        "topic",
        "f",
        "url",
    ];
    let query = split(url).1.unwrap_or("");
    query.split('&').any(|p| {
        let (name, value) = p.split_once('=').unwrap_or((p, ""));
        let name = name.to_ascii_lowercase();
        !value.is_empty() && (NAMES.contains(&name.as_str()) || name.ends_with("_id"))
    })
}

/// The names of the codes that `clean` leaves out, to show them.
pub fn dropped(url: &str) -> Vec<String> {
    let cleaned = clean(url);
    let kept: Vec<&str> = split(&cleaned).1.unwrap_or("").split('&').collect();
    let (page, query, _) = split(url);
    let mut names: Vec<String> = Vec::new();
    if split(&cleaned).0 != page {
        names.push("ref".into());
    }
    for part in query.unwrap_or("").split('&').filter(|p| !p.is_empty() && !kept.contains(p)) {
        let name = part.split('=').next().unwrap_or(part).to_string();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// What follows the "?".
pub fn query(url: &str) -> &str {
    split(url).1.unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_only_tracking() {
        for (from, to) in [
            ("https://a.example/x?utm_source=n&utm_medium=email", "https://a.example/x"),
            ("https://a.example/x?id=3&fbclid=abc&b=%20c#part", "https://a.example/x?id=3&b=%20c#part"),
            ("https://a.example/x?UTM_Source=n#top", "https://a.example/x#top"),
            ("https://www.youtube.com/watch?v=abc&si=xyz&t=42s", "https://www.youtube.com/watch?v=abc&t=42s"),
            ("https://youtu.be/abc?si=xyz", "https://youtu.be/abc"),
            ("https://x.com/a/status/1?s=20&t=abc", "https://x.com/a/status/1"),
            ("https://www.instagram.com/p/abc/?igsh=xyz==", "https://www.instagram.com/p/abc/"),
            (
                "https://www.facebook.com/permalink.php?story_fbid=1&id=2&__cft__[0]=x&__tn__=y",
                "https://www.facebook.com/permalink.php?story_fbid=1&id=2",
            ),
            (
                "https://www.amazon.ca/Thing/dp/B01/ref=sr_1_1?crid=1&keywords=k&qid=2&th=1",
                "https://www.amazon.ca/Thing/dp/B01?th=1",
            ),
            ("https://www.amazon.co.uk/dp/B01/ref=x", "https://www.amazon.co.uk/dp/B01"),
            (
                "https://www.google.com/search?q=rust&ved=1&sca_esv=2&udm=2",
                "https://www.google.com/search?q=rust&udm=2",
            ),
        ] {
            assert_eq!(clean(from), to);
            assert_eq!(clean(to), to, "nothing more to drop");
        }
        for same in [
            "https://a.example/x?",
            "https://a.example/x?s=20&si=1&ref=main",
            "https://notyoutube.com/watch?si=1",
            "https://a.example/#/page?utm_source=x",
            "https://web.archive.org/web/2020/https://a.example/?utm_source=x",
            "https://www.google.com/maps?source=x",
            "https://medium.com/p/1?sk=friend",
            "https://a.example/ref=x/y",
            "file:///C:/a?utm_source=x",
            "é",
            "",
        ] {
            assert_eq!(clean(same), same);
        }
    }

    #[test]
    fn everything_after_the_question_mark() {
        assert_eq!(without_query("https://a.example/x?a=1&b=2#c").as_deref(), Some("https://a.example/x#c"));
        assert_eq!(without_query("https://a.example/x#c?d"), None);
        assert_eq!(without_query("https://web.archive.org/web/2020/https://a.example/?a=1"), None);
        assert!(needs_query("https://www.youtube.com/watch?v=abc"));
        assert!(needs_query("https://a.example/?article_id=3"));
        assert!(!needs_query("https://a.example/story?lang=en&view=full"));
        assert_eq!(dropped("https://www.amazon.ca/dp/B01/ref=x?qid=1&th=1&sr=2"), ["ref", "qid", "sr"]);
    }
}
