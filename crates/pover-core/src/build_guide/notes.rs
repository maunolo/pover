//! A build's notes as the author wrote them: Path of Building's colour codes (`^xRRGGBB`, `^0` to `^9`) read into
//! coloured runs, the lines that look like headings, and the part of the notes about a step (under the heading that
//! names it).

/// Text in one colour; `None` is the page's own text colour.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub text: String,
    pub color: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NoteLine {
    pub runs: Vec<Run>,
    pub heading: bool,
}

impl NoteLine {
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }

    pub fn is_blank(&self) -> bool {
        self.runs.iter().all(|r| r.text.trim().is_empty())
    }
}

/// Path of Building's numbered colours, as its text draws them (black and white are the page's text colour, the
/// blue made readable on a dark page).
fn digit_color(d: u8) -> Option<u32> {
    match d {
        1 => Some(0xff5050),
        2 => Some(0x50e050),
        3 => Some(0x7090ff),
        4 => Some(0xf0e050),
        5 => Some(0xe060e0),
        6 => Some(0x50e0e0),
        8 => Some(0xb3b3b3),
        9 => Some(0x8a8a8a),
        _ => None,
    }
}

/// A colour too dark to read on a dark page is left to the page's text colour.
fn readable(c: u32) -> Option<u32> {
    let (r, g, b) = ((c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff);
    (r.max(g).max(b) >= 0x50).then_some(c)
}

/// One line's runs.
fn runs(line: &str) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    let mut color = None;
    let mut text = String::new();
    let mut rest = line;
    let flush = |text: &mut String, color: Option<u32>, out: &mut Vec<Run>| {
        if !text.is_empty() {
            match out.last_mut() {
                Some(last) if last.color == color => last.text.push_str(text),
                _ => out.push(Run { text: std::mem::take(text), color }),
            }
            text.clear();
        }
    };
    while let Some(at) = rest.find('^') {
        text.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let hex = after
            .strip_prefix(['x', 'X'])
            .and_then(|h| h.get(..6))
            .filter(|h| h.chars().all(|c| c.is_ascii_hexdigit()))
            .and_then(|h| u32::from_str_radix(h, 16).ok());
        if let Some(c) = hex {
            flush(&mut text, color, &mut out);
            color = readable(c);
            rest = &after[7..];
        } else if let Some(d) = after.chars().next().filter(char::is_ascii_digit) {
            flush(&mut text, color, &mut out);
            color = digit_color(d as u8 - b'0');
            rest = &after[1..];
        } else {
            text.push('^');
            rest = after;
        }
    }
    text.push_str(rest);
    flush(&mut text, color, &mut out);
    out
}

/// A heading's text without its marks ("# Act 3", "== Act 3 ==", "Act 3:").
fn heading_text(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > 60 {
        return None;
    }
    if let Some(rest) = t.strip_prefix('#') {
        return Some(rest.trim_start_matches('#').trim().to_string()).filter(|s| !s.is_empty());
    }
    for mark in ["==", "--", "**", "__", "~~"] {
        if let Some(inner) = t.strip_prefix(mark).and_then(|r| r.strip_suffix(mark)) {
            let inner = inner.trim_matches(|c: char| c == '=' || c == '-' || c == '*' || c.is_whitespace());
            return (!inner.is_empty()).then(|| inner.to_string());
        }
    }
    if let Some(inner) = t.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return Some(inner.trim().to_string()).filter(|s| !s.is_empty());
    }
    None
}

/// Reads the notes into lines. A heading is a line marked as one (`#`, `== … ==`), or a short line in a colour of
/// its own that doesn't end a sentence.
pub fn parse(notes: &str) -> Vec<NoteLine> {
    let notes = notes.replace("\r\n", "\n");
    let mut out = Vec::new();
    for raw in notes.lines() {
        let mut runs = runs(raw.trim_end());
        let text: String = runs.iter().map(|r| r.text.as_str()).collect();
        let visible: Vec<&Run> = runs.iter().filter(|r| !r.text.trim().is_empty()).collect();
        let marked = heading_text(&text);
        let coloured = !visible.is_empty()
            && visible.iter().all(|r| r.color.is_some() && r.color == visible[0].color)
            && text.trim().chars().count() <= 48
            && !text.trim_end().ends_with(['.', ',', ';', '!', '?'])
            && !text.trim_start().starts_with(['-', '•', '*']);
        let colon = text.trim().chars().count() <= 40
            && text.trim_end().ends_with(':')
            && !text.trim_start().starts_with(['-', '•', '*']);
        let heading = marked.is_some() || coloured || colon;
        if let Some(inner) = marked {
            let color = visible.first().and_then(|r| r.color);
            runs = vec![Run { text: inner, color }];
        }
        out.push(NoteLine { runs, heading });
    }
    // Blank lines at either end, and runs of them, go.
    while out.first().is_some_and(NoteLine::is_blank) {
        out.remove(0);
    }
    while out.last().is_some_and(NoteLine::is_blank) {
        out.pop();
    }
    out.dedup_by(|a, b| a.is_blank() && b.is_blank());
    out
}

/// The headings: their line and text.
pub fn headings(lines: &[NoteLine]) -> Vec<(usize, String)> {
    lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.heading)
        .map(|(i, l)| (i, l.text().trim().trim_end_matches(':').trim().to_string()))
        .filter(|(_, t)| !t.is_empty())
        .collect()
}

/// Words to compare a title and a heading by: lowercase letters and digits, what's in brackets left out.
fn words(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth > 0 => {}
            c if c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => {
                if !out.ends_with(' ') && !out.is_empty() {
                    out.push(' ');
                }
            }
        }
    }
    out.trim().to_string()
}

/// The heading of a step's part of the notes: the one naming the step (the same words, or one naming the other
/// whole), and where its part ends (the next heading, or the end).
pub fn step_part(lines: &[NoteLine], title: &str) -> Option<(usize, usize)> {
    let t = words(title);
    if t.chars().count() < 2 {
        return None;
    }
    let list = headings(lines);
    let found = list.iter().position(|(_, h)| words(h) == t).or_else(|| {
        list.iter().position(|(_, h)| {
            let h = words(h);
            h.chars().count() >= 3
                && (format!(" {h} ").contains(&format!(" {t} ")) || format!(" {t} ").contains(&format!(" {h} ")))
        })
    })?;
    let start = list[found].0;
    let end = list.get(found + 1).map_or(lines.len(), |(i, _)| *i);
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_read_into_runs() {
        let l = &parse("^xE05030Leveling^7 starts here ^1now")[0];
        assert_eq!(
            l.runs,
            [
                Run { text: "Leveling".into(), color: Some(0xE05030) },
                Run { text: " starts here ".into(), color: None },
                Run { text: "now".into(), color: Some(0xff5050) },
            ]
        );
        // Too dark to read, and a caret that isn't a code.
        let l = &parse("^x101010dark ^ caret")[0];
        assert_eq!(l.runs, [Run { text: "dark ^ caret".into(), color: None }]);
    }

    #[test]
    fn headings_found() {
        let lines = parse(
            "^xE05030Act 3^7\nUse Fangs of Frost.\n\n\n# Act 4\n== Gear ==\nGems:\n- take Chain\n^1A red sentence.",
        );
        let h: Vec<String> = headings(&lines).into_iter().map(|(_, t)| t).collect();
        assert_eq!(h, ["Act 3", "Act 4", "Gear", "Gems"]);
        // Runs of blank lines are one.
        assert_eq!(lines.iter().filter(|l| l.is_blank()).count(), 1);
    }

    #[test]
    fn a_step_finds_its_part() {
        let lines = parse("Intro\n# Act 1\na\nb\n# Act 3\nc\n# Maps\nd");
        assert_eq!(step_part(&lines, "Act 1"), Some((1, 4)));
        assert_eq!(step_part(&lines, "Act 3 (lvl 24-35)"), Some((4, 6)));
        assert_eq!(step_part(&lines, "Early maps"), Some((6, 8)));
        assert_eq!(step_part(&lines, "Act 2"), None);
        // "Act 1" doesn't take "Act 10".
        let lines = parse("# Act 10\nx");
        assert_eq!(step_part(&lines, "Act 1"), None);
    }
}
