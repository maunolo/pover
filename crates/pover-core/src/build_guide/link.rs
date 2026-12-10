//! What a pasted link or code is, and where its build is downloaded from. The download addresses are Path of
//! Building's own (its BuildSiteTools.lua), so a link Path of Building imports, Pover imports too.

use super::Site;

/// What was pasted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A Path of Building code.
    Code(String),
    /// A link whose download is a Path of Building code: the site, the download address, the link itself.
    Raw { site: Site, url: String, link: String },
    /// A Maxroll guide page: its planner is named in the page.
    MaxrollGuide { link: String },
    /// A Maxroll planner, by its id.
    MaxrollPlanner { id: String, link: String },
    /// A site whose pages Pover can't read (a browser check): its Path of Building export can be pasted instead.
    Blocked(Site),
    /// Nothing Pover knows.
    Unknown,
}

impl Target {
    /// The site it comes from.
    pub fn site(&self) -> Option<Site> {
        match self {
            Target::Code(_) => Some(Site::Code),
            Target::Raw { site, .. } => Some(*site),
            Target::MaxrollGuide { .. } | Target::MaxrollPlanner { .. } => Some(Site::Maxroll),
            Target::Blocked(site) => Some(*site),
            Target::Unknown => None,
        }
    }

    /// The link Update fetches again.
    pub fn link(&self) -> Option<&str> {
        match self {
            Target::Raw { link, .. } | Target::MaxrollGuide { link } | Target::MaxrollPlanner { link, .. } => {
                Some(link)
            }
            _ => None,
        }
    }
}

/// Maxroll planners, as JSON (its "data" is JSON text).
pub const MAXROLL_PLANNER_API: &str = "https://planners.maxroll.gg/profiles/poe2/";

/// What `input` is: a link of a site Pover knows, or a Path of Building code.
pub fn recognize(input: &str) -> Target {
    let text = input.trim();
    if text.is_empty() {
        return Target::Unknown;
    }
    let lower = text.to_ascii_lowercase();
    let looks_like_link = lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.contains(".com/")
        || lower.contains(".gg/")
        || lower.contains(".in/")
        || lower.contains(".tw/")
        || lower.contains(".co/")
        || lower.contains(".org/")
        || lower.contains(".ninja/");
    if !looks_like_link {
        return if super::code_xml(text).is_some() { Target::Code(text.to_string()) } else { Target::Unknown };
    }
    let link = if lower.starts_with("http") { text.to_string() } else { format!("https://{text}") };
    // The host and the path, without the scheme, "www.", the query or the fragment.
    let rest = link.split_once("://").map_or(link.as_str(), |(_, r)| r);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest).trim_end_matches('/');
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_ascii_lowercase();
    let host = host.trim_start_matches("www.");
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    fn id_ok(id: &str) -> bool {
        !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    }
    let raw = |site: Site, url: String| Target::Raw { site, url, link: link.clone() };
    match (host, parts.as_slice()) {
        ("pobb.in", [id]) | ("pobb.in", ["pob", id]) if id_ok(id) => {
            raw(Site::Pobbin, format!("https://pobb.in/pob/{id}"))
        }
        ("poe.ninja", ["poe2", "pob", id]) | ("poe.ninja", ["pob", id]) | ("poe2.ninja", ["pob", id]) if id_ok(id) => {
            raw(Site::Ninja, format!("https://poe.ninja/poe2/pob/raw/{id}"))
        }
        ("poe.ninja", ["poe2", "pob", "raw", id]) if id_ok(id) => {
            raw(Site::Ninja, format!("https://poe.ninja/poe2/pob/raw/{id}"))
        }
        ("poe.ninja", _) | ("poe2.ninja", _) => Target::Blocked(Site::Ninja),
        ("maxroll.gg", ["poe2", "pob", id]) if id_ok(id) => {
            raw(Site::Maxroll, format!("https://maxroll.gg/poe2/api/pob/{id}"))
        }
        ("maxroll.gg", ["poe2", "planner", id, ..]) if id_ok(id) => {
            Target::MaxrollPlanner { id: id.to_string(), link: link.clone() }
        }
        ("planners.maxroll.gg", ["profiles", "poe2", id]) if id_ok(id) => {
            Target::MaxrollPlanner { id: id.to_string(), link: link.clone() }
        }
        ("maxroll.gg", ["poe2", "build-guides", slug, ..]) if id_ok(slug) => {
            Target::MaxrollGuide { link: link.clone() }
        }
        ("poe2db.tw", ["pob", id]) | ("poe2db.tw", ["pob", id, "raw"]) if id_ok(id) => {
            raw(Site::Poe2db, format!("https://poe2db.tw/pob/{id}/raw"))
        }
        ("pastebin.com", [id]) | ("pastebin.com", ["raw", id]) if id_ok(id) => {
            raw(Site::Pastebin, format!("https://pastebin.com/raw/{id}"))
        }
        ("rentry.co", [id]) | ("rentry.org", [id]) | ("rentry.co", [id, "raw"]) | ("rentry.org", [id, "raw"])
            if id_ok(id) =>
        {
            raw(Site::Rentry, format!("https://rentry.co/paste/{id}/raw"))
        }
        ("mobalytics.gg", _) => Target::Blocked(Site::Mobalytics),
        _ => Target::Unknown,
    }
}

/// The planner a Maxroll guide page shows: the profile of its planner embeds (`data-poe2-id="planner"`); links to
/// items in the text can name other profiles, and come first.
pub fn maxroll_planner_id(html: &str) -> Option<String> {
    let mut first: Option<String> = None;
    let mut at = 0;
    while let Some(i) = html[at..].find("data-poe2-profile=") {
        let start = at + i;
        let tag_start = html[..start].rfind('<').unwrap_or(start);
        let tag_end = html[start..].find('>').map_or(html.len(), |e| start + e);
        let tag = &html[tag_start..tag_end];
        let value = &html[start + "data-poe2-profile=".len()..tag_end];
        let value = value.trim_start_matches(['"', '\'']);
        let id: String = value.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        if !id.is_empty() && id.len() <= 80 {
            if tag.contains("data-poe2-id=\"planner\"") || tag.contains("data-poe2-id='planner'") {
                return Some(id);
            }
            first.get_or_insert(id);
        }
        at = tag_end.max(start + 1);
    }
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_of_each_site() {
        let raw = |input: &str| match recognize(input) {
            Target::Raw { site, url, .. } => Some((site, url)),
            _ => None,
        };
        assert_eq!(raw("https://pobb.in/3fKq9xLm2"), Some((Site::Pobbin, "https://pobb.in/pob/3fKq9xLm2".into())));
        assert_eq!(raw("pobb.in/3fKq9xLm2/"), Some((Site::Pobbin, "https://pobb.in/pob/3fKq9xLm2".into())));
        assert_eq!(
            raw("https://poe.ninja/poe2/pob/1a2b3c"),
            Some((Site::Ninja, "https://poe.ninja/poe2/pob/raw/1a2b3c".into()))
        );
        assert_eq!(
            raw("https://maxroll.gg/poe2/pob/abc123"),
            Some((Site::Maxroll, "https://maxroll.gg/poe2/api/pob/abc123".into()))
        );
        assert_eq!(raw("https://poe2db.tw/pob/XyZ"), Some((Site::Poe2db, "https://poe2db.tw/pob/XyZ/raw".into())));
        assert_eq!(
            raw("https://pastebin.com/Ab12Cd"),
            Some((Site::Pastebin, "https://pastebin.com/raw/Ab12Cd".into()))
        );
        assert_eq!(
            raw("https://rentry.co/mybuild"),
            Some((Site::Rentry, "https://rentry.co/paste/mybuild/raw".into()))
        );
        assert_eq!(
            recognize("https://maxroll.gg/poe2/planner/5mmnx0qq#2"),
            Target::MaxrollPlanner { id: "5mmnx0qq".into(), link: "https://maxroll.gg/poe2/planner/5mmnx0qq#2".into() }
        );
        assert!(matches!(
            recognize("https://maxroll.gg/poe2/build-guides/lightning-spear-amazon-leveling-guide"),
            Target::MaxrollGuide { .. }
        ));
        assert_eq!(recognize("https://mobalytics.gg/poe-2/builds/some-build"), Target::Blocked(Site::Mobalytics));
        assert_eq!(recognize("https://poe.ninja/poe2/builds/char/someone/hero"), Target::Blocked(Site::Ninja));
        assert_eq!(recognize("https://example.com/build"), Target::Unknown);
        assert_eq!(recognize("not a code"), Target::Unknown);
    }

    #[test]
    fn a_code_is_a_code() {
        use std::io::Write;
        let xml = "<PathOfBuilding><Build level=\"1\"/></PathOfBuilding>";
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(xml.as_bytes()).unwrap();
        let code = crate::pob::code_text(&z.finish().unwrap());
        assert_eq!(recognize(&format!("  {code}\n")), Target::Code(code.clone()));
        assert_eq!(super::super::code_xml(&code).as_deref(), Some(xml));
    }

    #[test]
    fn the_planner_of_a_guide_page() {
        let html = r#"<a data-poe2-profile="item1" href="x">Ring</a>
            <div class="poe2-embed" data-poe2-profile="5mmnx0qq" data-poe2-id="planner" data-poe2-type="skills">"#;
        assert_eq!(maxroll_planner_id(html).as_deref(), Some("5mmnx0qq"));
        assert_eq!(maxroll_planner_id(r#"<div data-poe2-profile='abc'>"#).as_deref(), Some("abc"));
        assert_eq!(maxroll_planner_id("<div>"), None);
    }
}
