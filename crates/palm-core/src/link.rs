//! The window's pages, and the `palm://` links that open them.

/// The window's pages, by the names used in `palm://` links and `--tab`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageId {
    Overview,
    Apps,
    Cpu,
    Memory,
    Gpu,
    Disk,
    Network,
    Power,
    Sensors,
    Specs,
    Developer,
    Background,
    Tweaks,
    Settings,
}

impl PageId {
    /// Every page with the name it goes by in settings and links.
    const NAMES: [(PageId, &'static str); 14] = [
        (PageId::Overview, "overview"),
        (PageId::Apps, "apps"),
        (PageId::Cpu, "cpu"),
        (PageId::Memory, "memory"),
        (PageId::Gpu, "gpu"),
        (PageId::Disk, "disk"),
        (PageId::Network, "network"),
        (PageId::Power, "power"),
        (PageId::Sensors, "sensors"),
        (PageId::Specs, "specs"),
        (PageId::Developer, "developer"),
        (PageId::Background, "background"),
        (PageId::Tweaks, "tweaks"),
        (PageId::Settings, "settings"),
    ];

    /// Every page, in the sidebar's order.
    pub const ALL: [PageId; 14] = {
        let mut all = [PageId::Overview; 14];
        let mut i = 0;
        while i < all.len() {
            all[i] = Self::NAMES[i].0;
            i += 1;
        }
        all
    };

    pub fn raw(self) -> &'static str {
        Self::NAMES.iter().find(|(p, _)| *p == self).map_or("", |(_, name)| name)
    }

    /// A page by name, or by a name it also goes by: its title, or a page since folded into it.
    pub fn parse(s: &str) -> Option<PageId> {
        let s = match s {
            "energy" | "battery" => "power",
            "toggles" => "tweaks",
            "code" => "developer",
            "login-items" => "background",
            other => other,
        };
        Self::NAMES.iter().find(|(_, name)| *name == s).map(|(p, _)| *p)
    }
}

/// What a `palm://open` link asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PalmLink {
    pub page: Option<PageId>,
    pub filter: Option<String>,
    pub select_top: bool,
}

pub(crate) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        // Read as bytes: the two after a % need not be characters on their own.
        if bytes[i] == b'%' && i + 2 < bytes.len() && bytes[i + 1].is_ascii_hexdigit() && bytes[i + 2].is_ascii_hexdigit() {
            let hex = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
            out.push(hex(bytes[i + 1]) << 4 | hex(bytes[i + 2]));
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl PalmLink {
    pub fn parse(url: &str) -> Option<PalmLink> {
        // A fragment is not part of the query.
        let rest = url.strip_prefix("palm://")?.split('#').next().unwrap_or("");
        let (host, query) = match rest.find(['/', '?']) {
            Some(i) => {
                let q = rest[i..].find('?').map_or("", |j| &rest[i + j + 1..]);
                (&rest[..i], q)
            }
            None => (rest, ""),
        };
        if host != "open" {
            return None;
        }
        let items: Vec<(String, String)> = query
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|p| match p.split_once('=') {
                Some((k, v)) => (percent_decode(k), percent_decode(v)),
                None => (percent_decode(p), String::new()),
            })
            .collect();
        let value = |name: &str| items.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        Some(PalmLink {
            page: value("tab").and_then(|t| PageId::parse(&t)),
            filter: value("filter"),
            select_top: value("select").as_deref() == Some("top"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fragment_is_not_part_of_the_filter() {
        let link = PalmLink::parse("palm://open?tab=apps&filter=chrome#top").unwrap();
        assert_eq!(link.filter.as_deref(), Some("chrome"));
        assert_eq!(link.page, Some(PageId::Apps));
    }
}
