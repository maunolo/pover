//! The player's pathofexile.com sign-in as Path of Building keeps it (Import/Export Build › Authorize), and the
//! characters read with it. Pover reads the tokens from PoB's `Settings.xml` and writes renewed ones back, so PoB
//! and Pover stay signed in with the same login. The tokens only ever go to pathofexile.com.

use serde::Deserialize;

/// PoB's OAuth client: Pover uses PoB's sign-in, so it renews it as PoB does.
pub const CLIENT_ID: &str = "pob";
pub const TOKEN_URL: &str = "https://www.pathofexile.com/oauth/token";
/// The characters of the account signed in (PoE2).
pub const CHARACTERS_URL: &str = "https://api.pathofexile.com/character/poe2";

/// PoB's sign-in. Never logged or shown: `Debug` prints only when it expires.
#[derive(Clone, PartialEq)]
pub struct Login {
    pub token: String,
    pub refresh: String,
    /// When the token expires, in seconds since 1970.
    pub expiry: i64,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login").field("expiry", &self.expiry).finish_non_exhaustive()
    }
}

impl Login {
    /// The token is good for a minute more at least.
    pub fn fresh(&self, now: i64) -> bool {
        !self.token.is_empty() && self.expiry > now + 60
    }
}

/// The `<Accounts ...>` start tag in PoB's settings: where it starts and ends (the `>` excluded).
fn accounts_tag(settings: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    while let Some(i) = settings[from..].find("<Accounts") {
        let start = from + i;
        let after = settings.as_bytes().get(start + "<Accounts".len()).copied();
        if matches!(after, Some(b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>')) {
            let end = start + settings[start..].find('>')?;
            return Some((start, end));
        }
        from = start + 1;
    }
    None
}

/// Where the value of `name` is in `tag`.
fn value_span(tag: &str, name: &str) -> Option<(usize, usize)> {
    let key = format!("{name}=\"");
    let mut from = 0;
    while let Some(i) = tag[from..].find(&key) {
        let at = from + i;
        if at > 0 && tag.as_bytes()[at - 1].is_ascii_whitespace() {
            let start = at + key.len();
            return Some((start, start + tag[start..].find('"')?));
        }
        from = at + key.len();
    }
    None
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// PoB's sign-in in its settings (`<Accounts lastToken lastRefreshToken tokenExpiry>`), if it has one.
pub fn read_login(settings: &str) -> Option<Login> {
    let (start, end) = accounts_tag(settings)?;
    let tag = &settings[start..end];
    let get =
        |name: &str| value_span(tag, name).map(|(a, b)| unescape(&tag[a..b])).filter(|v| !v.is_empty() && v != "nil");
    let token = get("lastToken").unwrap_or_default();
    let refresh = get("lastRefreshToken").unwrap_or_default();
    if token.is_empty() && refresh.is_empty() {
        return None;
    }
    let expiry = get("tokenExpiry").and_then(|v| v.parse::<f64>().ok()).map(|v| v as i64).unwrap_or(0);
    Some(Login { token, refresh, expiry })
}

/// PoB's settings with a renewed sign-in: only the three values change, everything else stays as PoB wrote it.
pub fn write_login(settings: &str, login: &Login) -> Option<String> {
    let (start, end) = accounts_tag(settings)?;
    let mut tag = settings[start..end].to_string();
    let values = [
        ("lastToken", escape(&login.token)),
        ("lastRefreshToken", escape(&login.refresh)),
        ("tokenExpiry", login.expiry.to_string()),
    ];
    for (name, value) in values {
        match value_span(&tag, name) {
            Some((a, b)) => tag.replace_range(a..b, &value),
            None => {
                // A new attribute, before the tag's end ("/>" or ">").
                let at = if tag.ends_with('/') { tag.len() - 1 } else { tag.len() };
                let at = tag[..at].trim_end().len();
                tag.insert_str(at, &format!(" {name}=\"{value}\""));
            }
        }
    }
    Some(format!("{}{}{}", &settings[..start], tag, &settings[end..]))
}

/// The form that renews the sign-in.
pub fn refresh_form(login: &Login) -> String {
    format!("client_id={CLIENT_ID}&grant_type=refresh_token&refresh_token={}", url_encode(&login.refresh))
}

/// The renewed sign-in in the token answer, `now` being when it was asked for.
pub fn refreshed(body: &str, old: &Login, now: i64) -> Option<Login> {
    #[derive(Deserialize)]
    struct Answer {
        access_token: String,
        #[serde(default)]
        refresh_token: Option<String>,
        expires_in: f64,
    }
    let a: Answer = serde_json::from_str(body).ok()?;
    if a.access_token.is_empty() {
        return None;
    }
    Some(Login {
        token: a.access_token,
        refresh: a.refresh_token.filter(|r| !r.is_empty()).unwrap_or_else(|| old.refresh.clone()),
        expiry: now + a.expires_in as i64,
    })
}

/// A character of the account, as the character list gives it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Character {
    pub name: String,
    /// The game's own name for the class or ascendancy (PoB's names come from the worker).
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub league: Option<String>,
    #[serde(default)]
    pub level: Option<u32>,
}

/// The characters in the list's answer, highest level first.
pub fn characters(body: &str) -> Result<Vec<Character>, String> {
    #[derive(Deserialize)]
    struct List {
        #[serde(default)]
        characters: Vec<Character>,
    }
    let mut list = serde_json::from_str::<List>(body).map_err(|e| e.to_string())?.characters;
    list.sort_by(|a, b| b.level.cmp(&a.level).then_with(|| a.name.cmp(&b.name)));
    Ok(list)
}

/// The URL of one character.
pub fn character_url(name: &str) -> String {
    format!("{CHARACTERS_URL}/{}", url_encode(name))
}

/// The character in the answer for one character (`{"character": {...}}`).
pub fn character(body: &str) -> Result<serde_json::Value, String> {
    let mut v: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let c = v.get_mut("character").map(serde_json::Value::take).unwrap_or_default();
    if !c.get("name").is_some_and(|n| n.is_string()) || !c.get("passives").is_some_and(|p| p.is_object()) {
        return Err("no character in the answer".into());
    }
    Ok(c)
}

/// How PoB links a build to the character it was imported from (`<Import lastCharacterHash>`).
pub fn character_hash(name: &str) -> String {
    sha1_smol::Sha1::from(name).digest().to_string()
}

/// The character a build was last imported from, as PoB saved it.
pub fn build_character(xml: &str) -> Option<String> {
    crate::pob::attr(xml, "Import", "lastCharacterHash").filter(|h| !h.is_empty())
}

/// A file name for a character's build: its name, without what Windows doesn't take in file names.
pub fn file_name(name: &str) -> String {
    let clean: String =
        name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    let clean = clean.trim().trim_end_matches('.');
    if clean.is_empty() { "Character".into() } else { clean.into() }
}

/// The text as a URL part: letters, digits and `-_.~` as they are, the rest percent-encoded.
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A build's XML as PoB writes it on Windows (Lua's text mode: CRLF lines).
pub fn crlf(xml: &str) -> String {
    xml.replace("\r\n", "\n").replace('\n', "\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PathOfBuilding2>\n\t<Mode mode=\"LIST\"/>\n\t<Accounts lastAccountName=\"someone#1234\" lastRealm=\"PoE2\" lastToken=\"aaa\" lastRefreshToken=\"bbb\" tokenExpiry=\"1700000000\"/>\n\t<Misc buildPath=\"\"/>\n</PathOfBuilding2>\n";

    #[test]
    fn reads_and_writes_pobs_login() {
        let login = read_login(SETTINGS).unwrap();
        assert_eq!(login, Login { token: "aaa".into(), refresh: "bbb".into(), expiry: 1_700_000_000 });
        assert!(login.fresh(1_699_000_000));
        assert!(!login.fresh(1_700_000_000));
        // Debug never shows the tokens.
        assert!(!format!("{login:?}").contains("aaa"));

        let new = Login { token: "ccc".into(), refresh: "d&d".into(), expiry: 1_800_000_000 };
        let written = write_login(SETTINGS, &new).unwrap();
        assert_eq!(read_login(&written).unwrap(), new);
        assert_eq!(
            written,
            SETTINGS
                .replace("lastToken=\"aaa\"", "lastToken=\"ccc\"")
                .replace("lastRefreshToken=\"bbb\"", "lastRefreshToken=\"d&amp;d\"")
                .replace("1700000000", "1800000000")
        );

        // Signed out: PoB writes no tokens and "nil" for the expiry.
        let out = "<PathOfBuilding2>\n\t<Accounts lastRealm=\"PoE2\" tokenExpiry=\"nil\"/>\n</PathOfBuilding2>";
        assert_eq!(read_login(out), None);
        let written = write_login(out, &new).unwrap();
        assert!(written.contains(
            "<Accounts lastRealm=\"PoE2\" tokenExpiry=\"1800000000\" lastToken=\"ccc\" lastRefreshToken=\"d&amp;d\"/>"
        ));
        assert_eq!(read_login("<PathOfBuilding2/>"), None);
        assert_eq!(write_login("<PathOfBuilding2><AccountsX a=\"1\"/></PathOfBuilding2>", &new), None);
    }

    #[test]
    fn renews_and_lists() {
        let old = Login { token: "a".into(), refresh: "r/1+".into(), expiry: 0 };
        assert_eq!(refresh_form(&old), "client_id=pob&grant_type=refresh_token&refresh_token=r%2F1%2B");
        let body = r#"{"access_token":"t2","expires_in":36000,"token_type":"bearer","refresh_token":"r2"}"#;
        assert_eq!(refreshed(body, &old, 100), Some(Login { token: "t2".into(), refresh: "r2".into(), expiry: 36100 }));
        let no_refresh = r#"{"access_token":"t3","expires_in":10}"#;
        assert_eq!(refreshed(no_refresh, &old, 0).unwrap().refresh, "r/1+");
        assert_eq!(refreshed(r#"{"error":"invalid_grant"}"#, &old, 0), None);

        let list = characters(
            r#"{"characters":[{"id":"1","name":"Low","class":"Witch1","league":"Standard","level":12},{"id":"2","name":"High","class":"Ranger3","league":"Rise","level":90,"current":true}]}"#,
        )
        .unwrap();
        assert_eq!(list.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["High", "Low"]);
        assert_eq!(list[0].league.as_deref(), Some("Rise"));
        assert_eq!(character_url("A b"), "https://api.pathofexile.com/character/poe2/A%20b");
        assert!(character(r#"{"character":{"name":"High","passives":{}}}"#).is_ok());
        assert!(character(r#"{"error":{"code":1}}"#).is_err());
    }

    #[test]
    fn links_builds_to_characters() {
        // PoB's sha1: lowercase hex.
        assert_eq!(character_hash("abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        let xml = "<PathOfBuilding2>\n\t<Build level=\"1\"/>\n\t<Import lastRealm=\"PoE2\" lastCharacterHash=\"a9993e\" exportParty=\"false\"/>\n</PathOfBuilding2>";
        assert_eq!(build_character(xml).as_deref(), Some("a9993e"));
        assert_eq!(build_character("<PathOfBuilding2><Import exportParty=\"false\"/></PathOfBuilding2>"), None);
        assert_eq!(file_name("My:Char?"), "My_Char_");
        assert_eq!(file_name(" .. "), "Character");
        assert_eq!(crlf("a\nb\r\nc"), "a\r\nb\r\nc");
    }
}
