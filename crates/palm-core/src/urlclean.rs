//! Removes tracking from a copied link: the query parameters that only say where a click came
//! from (utm_*, gclid, fbclid and the like), never the ones that decide what the page shows.

/// Parameters every site ignores, matched exactly.
const GLOBAL: &[&str] = &[
    "gclid", "gclsrc", "dclid", "gbraid", "wbraid", "fbclid", "msclkid", "mc_cid", "mc_eid", "igshid", "igsh", "yclid", "twclid", "ttclid",
    "li_fat_id", "_hsenc", "_hsmi", "__hssc", "__hstc", "__hsfp", "hsCtaTracking", "mkt_tok", "oly_anon_id", "oly_enc_id", "rb_clickid",
    "s_cid", "vero_conv", "vero_id", "wickedid", "_openstat", "spm", "scm", "ref_src", "ref_url",
];

/// Parameters dropped only on the named sites (a host matches itself and its subdomains).
/// An entry ending in `*` matches by prefix.
const PER_SITE: &[(&[&str], &[&str])] = &[
    (&["open.spotify.com", "spotify.com", "youtube.com", "youtu.be", "music.youtube.com"], &["si"]),
    (&["youtube.com", "youtu.be"], &["pp"]),
    (&["twitter.com", "x.com"], &["s", "t"]),
    (&["tiktok.com"], &["is_from_webapp", "sender_device", "_r", "_t"]),
    (&["reddit.com"], &["share_id"]),
    (&["linkedin.com"], &["trackingId", "refId", "trk", "lipi"]),
];

/// Amazon's tracking parameters (`pd_rd_*`, `pf_rd_*` by prefix).
const AMAZON: &[&str] = &["pd_rd_*", "pf_rd_*", "_encoding", "psc", "content-id", "ref", "ref_", "tag"];

/// Whether `host` is `site` or a subdomain of it.
fn on_site(host: &str, site: &str) -> bool {
    host == site || host.strip_suffix(site).is_some_and(|rest| rest.ends_with('.'))
}

/// Whether `host` is an Amazon store: amazon.com, amazon.co.uk, smile.amazon.de, ...
fn is_amazon(host: &str) -> bool {
    host.split('.').any(|label| label == "amazon") && host.split('.').next_back().is_some_and(|tld| tld != "amazon")
}

fn matches(list: &[&str], name: &str) -> bool {
    list.iter().any(|p| p.strip_suffix('*').map_or(*p == name, |prefix| name.starts_with(prefix)))
}

fn is_tracking(host: &str, name: &str) -> bool {
    if name.len() >= 4 && name.as_bytes()[..4].eq_ignore_ascii_case(b"utm_") {
        return true;
    }
    matches(GLOBAL, name)
        || PER_SITE.iter().any(|(sites, names)| sites.iter().any(|s| on_site(host, s)) && matches(names, name))
        || (is_amazon(host) && matches(AMAZON, name))
        || (on_site(host, "youtube.com") && name == "feature")
}

/// The part of `host:port` that names the host: no userinfo, port or brackets, lower case.
fn host_of(authority: &str) -> String {
    let after_user = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if after_user.starts_with('[') { after_user.split_once(']').map_or(after_user, |(h, _)| h) } else { after_user.split(':').next().unwrap_or(after_user) };
    host.trim_matches(['[', ']']).to_lowercase()
}

/// `text` with its tracking removed, when the whole of it is one http or https link that had
/// any; None for anything else and for a link that is already clean.
pub fn clean(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_whitespace) {
        return None;
    }
    let lower = text.get(..8).unwrap_or(text).to_ascii_lowercase();
    let scheme_len = if lower.starts_with("https://") { 8 } else if lower.starts_with("http://") { 7 } else { return None };
    let rest = &text[scheme_len..];
    let (before_fragment, fragment) = match rest.split_once('#') {
        Some((a, f)) => (a, Some(f)),
        None => (rest, None),
    };
    let (location, query) = match before_fragment.split_once('?') {
        Some((l, q)) => (l, Some(q)),
        None => (before_fragment, None),
    };
    let (authority, path) = location.split_at(location.find('/').unwrap_or(location.len()));
    let host = host_of(authority);
    if host.is_empty() {
        return None;
    }

    let mut path = path.to_string();
    if is_amazon(&host) {
        // A trailing `/ref=nav_logo_x` path segment (with or without a final slash).
        let trimmed = path.trim_end_matches('/');
        if let Some(i) = trimmed.rfind("/ref=")
            && !trimmed[i + 1..].contains('/')
        {
            path.truncate(i);
            if path.is_empty() {
                path.push('/');
            }
        }
    }

    let kept: Vec<&str> = query.map(|q| q.split('&').filter(|p| !p.is_empty() && !is_tracking(&host, p.split('=').next().unwrap_or(p))).collect()).unwrap_or_default();

    let mut out = format!("{}{authority}{path}", &text[..scheme_len]);
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    (out != text).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn clean_links_are_untouched() {
        assert_eq!(clean("https://example.com"), None);
        assert_eq!(clean("https://example.com/a/b?q=1&page=2#top"), None);
        assert_eq!(clean("https://example.com/?"), Some("https://example.com/".into()));
    }

    #[test]
    fn removes_tracking_and_keeps_the_rest_in_order() {
        assert_eq!(clean("https://example.com/a?id=7&utm_source=x&b=2&fbclid=abc&c=3"), Some("https://example.com/a?id=7&b=2&c=3".into()));
    }

    #[test]
    fn drops_the_question_mark_when_nothing_remains() {
        assert_eq!(clean("https://example.com/a?utm_source=x&gclid=1"), Some("https://example.com/a".into()));
        assert_eq!(clean("https://example.com?utm_source=x"), Some("https://example.com".into()));
    }

    #[test]
    fn keeps_the_fragment() {
        assert_eq!(clean("https://example.com/a?utm_medium=m#section-2"), Some("https://example.com/a#section-2".into()));
        assert_eq!(clean("https://example.com/a?x=1&utm_medium=m#a?b&utm_source=1"), Some("https://example.com/a?x=1#a?b&utm_source=1".into()));
    }

    #[test]
    fn keeps_remaining_encoding_exactly() {
        assert_eq!(clean("https://example.com/s?q=a%20b%26c&utm_term=x+y&r=%E2%9C%93"), Some("https://example.com/s?q=a%20b%26c&r=%E2%9C%93".into()));
    }

    #[test]
    fn utm_matches_any_case_but_others_are_exact() {
        assert_eq!(clean("https://example.com/?UTM_Source=a&Utm_Medium=b&k=1"), Some("https://example.com/?k=1".into()));
        assert_eq!(clean("https://example.com/?GCLID=1"), None);
    }

    #[test]
    fn only_a_single_link_counts() {
        assert_eq!(clean("hello utm_source=x"), None);
        assert_eq!(clean("see https://example.com/?utm_source=x"), None);
        assert_eq!(clean("https://example.com/?utm_source=x and more"), None);
        assert_eq!(clean("https://example.com/?utm_source=x\nhttps://b.com/"), None);
        assert_eq!(clean("ftp://example.com/?utm_source=x"), None);
        assert_eq!(clean("example.com/?utm_source=x"), None);
        assert_eq!(clean(""), None);
        assert_eq!(clean("https://"), None);
    }

    #[test]
    fn trims_surrounding_whitespace() {
        assert_eq!(clean("  https://example.com/?utm_source=x\n"), Some("https://example.com/".into()));
    }

    #[test]
    fn amazon_path_and_parameters() {
        assert_eq!(clean("https://www.amazon.com/Some-Item/dp/B000123/ref=sr_1_1?keywords=x&pd_rd_w=a&pf_rd_p=b&tag=aff-20&psc=1"), Some("https://www.amazon.com/Some-Item/dp/B000123?keywords=x".into()));
        assert_eq!(clean("https://www.amazon.co.uk/dp/B000123/ref=nav_logo/"), Some("https://www.amazon.co.uk/dp/B000123".into()));
        assert_eq!(clean("https://example.com/dp/B000123/ref=nav_logo"), None);
        assert_eq!(clean("https://example.com/?tag=rust&psc=1"), None);
    }

    #[test]
    fn per_site_parameters() {
        assert_eq!(clean("https://open.spotify.com/track/1?si=abc"), Some("https://open.spotify.com/track/1".into()));
        assert_eq!(clean("https://youtu.be/xyz?si=abc&t=30"), Some("https://youtu.be/xyz?t=30".into()));
        assert_eq!(clean("https://www.youtube.com/watch?v=1&feature=share&pp=x&si=y"), Some("https://www.youtube.com/watch?v=1".into()));
        assert_eq!(clean("https://example.com/?si=abc"), None);
        assert_eq!(clean("https://x.com/u/status/1?s=20&t=abc"), Some("https://x.com/u/status/1".into()));
        assert_eq!(clean("https://example.com/?s=search&t=1"), None);
        assert_eq!(clean("https://www.tiktok.com/@u/video/1?is_from_webapp=1&sender_device=pc&_t=1&_r=1&lang=en"), Some("https://www.tiktok.com/@u/video/1?lang=en".into()));
        assert_eq!(clean("https://www.reddit.com/r/a/?share_id=1&utm_name=x"), Some("https://www.reddit.com/r/a/".into()));
        assert_eq!(clean("https://www.linkedin.com/posts/x?trackingId=1&lipi=2&keep=3"), Some("https://www.linkedin.com/posts/x?keep=3".into()));
        assert_eq!(clean("https://notx.com/?s=1"), None);
    }

    #[test]
    fn hosts_ports_and_userinfo() {
        assert_eq!(clean("https://münchen.example/straße?utm_id=1&x=ü"), Some("https://münchen.example/straße?x=ü".into()));
        assert_eq!(clean("http://localhost:8080/a?fbclid=1"), Some("http://localhost:8080/a".into()));
        assert_eq!(clean("https://user:pw@example.com:8443/p?igsh=1&k=v"), Some("https://user:pw@example.com:8443/p?k=v".into()));
        assert_eq!(clean("HTTPS://Example.COM/A?utm_source=x"), Some("HTTPS://Example.COM/A".into()));
        assert_eq!(clean("http://[::1]:3000/?gclid=1"), Some("http://[::1]:3000/".into()));
    }

    #[test]
    fn empty_values_repeats_and_stray_ampersands() {
        assert_eq!(clean("https://example.com/?utm_source&a=&b"), Some("https://example.com/?a=&b".into()));
        assert_eq!(clean("https://example.com/?a=1&utm_source=x&a=2&utm_source=y"), Some("https://example.com/?a=1&a=2".into()));
        assert_eq!(clean("https://example.com/?a=1&&utm_source=x&&b=2&"), Some("https://example.com/?a=1&b=2".into()));
        assert_eq!(clean("https://example.com/?&&"), Some("https://example.com/".into()));
    }
}
