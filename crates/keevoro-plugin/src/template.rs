//! Gallery templates, `template@1`: the rules a template's files must
//! follow, and the headers a gallery is served with.
//!
//! A template is a pack of HTML, CSS, JavaScript and pictures that runs
//! in the browser of someone looking at a gallery, never in Keevoro. The
//! publisher serves it with [`GALLERY_HEADERS`], whose content security
//! policy ([`CONTENT_SECURITY_POLICY`]) lets the page load only from the
//! gallery's own address: no scripts, styles, fonts or pictures from
//! anywhere else, no script or style written into the page, no `eval`.
//!
//! [`check_template`] reads every file and says, in plain words, what
//! would break under that policy or would let a visitor's details leave
//! the gallery. It is a help for honest authors, not the protection: it
//! reads text and can be fooled. The policy, set by the publisher on
//! every answer, is what holds. The contract is written for template
//! designers in `docs/gallery-templates.md`.

use crate::error::{shown, Error};
use crate::pack::{FileType, Pack};
use std::fmt;

/// The interface a gallery template is built for.
pub const TEMPLATE_INTERFACE: &str = "template@1";

/// The page a visitor opens first.
pub const ENTRY_PAGE: &str = "index.html";

/// The picture Keevoro shows when someone is choosing a look, one of
/// these, at the top of the template.
pub const PREVIEW_PICTURES: &[&str] = &["preview.png", "preview.webp"];

/// The content security policy every page of a gallery is served with.
///
/// Everything comes from the gallery's own address (`'self'`) and nowhere
/// else; nothing at all is allowed that the line does not name. No script
/// or style may be written into the page itself, and no code may be made
/// from text, because neither `'unsafe-inline'` nor `'unsafe-eval'` is
/// given. Forms cannot be sent, the page cannot be put inside another
/// site's page, and `<base>` cannot move where its addresses lead.
pub const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; media-src 'self'; font-src 'self'; connect-src 'self'; manifest-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Every header the publisher puts on every answer from a gallery, in
/// lowercase. Beside the policy: browsers must not guess a file's kind,
/// a visitor who follows a link takes no trace of the gallery's address
/// with them, the page has no use of the camera, microphone or location,
/// and other sites may not open it in a window they can reach into or
/// load its files.
pub const GALLERY_HEADERS: &[(&str, &str)] = &[
    ("content-security-policy", CONTENT_SECURITY_POLICY),
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "no-referrer"),
    ("permissions-policy", "camera=(), microphone=(), geolocation=()"),
    ("cross-origin-opener-policy", "same-origin"),
    ("cross-origin-resource-policy", "same-origin"),
];

/// Settings Keevoro always gives a template itself, so a template cannot
/// declare one of the same name.
pub const GIVEN_SETTINGS: &[&str] = &["title"];

/// How much a finding matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The template cannot be used until this is put right: it would
    /// break under the gallery's policy, or could send a visitor
    /// elsewhere.
    Refused,
    /// Probably a mistake, or something visitors would not want, but the
    /// policy keeps it harmless.
    Warning,
}

/// One thing the check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub level: Level,
    /// The file, with `/` between folders.
    pub path: String,
    /// Counted from 1, where it is known.
    pub line: Option<usize>,
    /// What is wrong and what to do, in a sentence or two.
    pub words: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "{}, line {line}: {}", self.path, self.words),
            None => write!(f, "{}: {}", self.path, self.words),
        }
    }
}

/// Everything the check found, in the order of the template's files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TemplateCheck {
    pub findings: Vec<Finding>,
}

impl TemplateCheck {
    /// What must be put right before the template can be used.
    pub fn refused(&self) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(|f| f.level == Level::Refused)
    }

    /// What is worth a look but does not stop the template.
    pub fn warnings(&self) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(|f| f.level == Level::Warning)
    }

    /// True when nothing needs putting right.
    pub fn passes(&self) -> bool {
        self.refused().next().is_none()
    }
}

/// The most findings kept for one file, so a file full of one mistake
/// says it a few times, not ten thousand.
const MOST_FINDINGS_PER_FILE: usize = 50;

/// Checks a template's files against the rules in this module's notes.
/// The pack has already been opened, so every file is a kind a template
/// may hold and is exactly what was packed.
pub fn check_template(pack: &Pack) -> Result<TemplateCheck, Error> {
    let mut check = TemplateCheck::default();
    let manifest = &pack.package().manifest;
    if manifest.interface.to_string() != TEMPLATE_INTERFACE {
        return Err(Error::Pack(format!(
            "{} is a pack for {}, not a gallery template ({TEMPLATE_INTERFACE}).",
            shown(&manifest.name),
            manifest.interface
        )));
    }
    let has = |path: &str| pack.files().iter().any(|e| e.path == path);
    if !has(ENTRY_PAGE) {
        check.findings.push(finding(
            Level::Refused,
            ENTRY_PAGE,
            None,
            "A template needs index.html at its top: it is the page visitors open first.".into(),
        ));
    }
    if !PREVIEW_PICTURES.iter().any(|p| has(p)) {
        check.findings.push(finding(
            Level::Refused,
            PREVIEW_PICTURES[0],
            None,
            "A template needs preview.png or preview.webp at its top: the picture Keevoro shows when someone is choosing how their gallery looks.".into(),
        ));
    }
    for setting in &manifest.settings {
        if GIVEN_SETTINGS.contains(&setting.name.as_str()) {
            check.findings.push(finding(
                Level::Refused,
                crate::package::MANIFEST_FILE,
                None,
                format!(
                    "settings.{} can't be a setting of the template's own: Keevoro always gives a gallery its {}.",
                    setting.name, setting.name
                ),
            ));
        }
    }
    let names: Vec<&str> = pack.files().iter().map(|e| e.path.as_str()).collect();
    for entry in pack.files() {
        let Some(kind) = pack.file_type(&entry.path) else {
            continue;
        };
        if !matches!(
            kind,
            FileType::Html | FileType::Css | FileType::JavaScript | FileType::Svg
        ) {
            continue;
        }
        let bytes = pack.read(&entry.path)?;
        let text = String::from_utf8_lossy(&bytes);
        let mut found = match kind {
            FileType::Html => check_markup(&entry.path, &text, false, &names),
            FileType::Svg => check_markup(&entry.path, &text, true, &names),
            FileType::Css => check_css(&entry.path, &text),
            _ => check_script(&entry.path, &text),
        };
        if found.len() > MOST_FINDINGS_PER_FILE {
            let more = found.len() - MOST_FINDINGS_PER_FILE;
            let worst = found.iter().map(|f| f.level).min().unwrap_or(Level::Warning);
            found.truncate(MOST_FINDINGS_PER_FILE);
            found.push(finding(
                worst,
                &entry.path,
                None,
                format!("and {more} more like these, not listed."),
            ));
        }
        check.findings.extend(found);
    }
    Ok(check)
}

fn finding(level: Level, path: &str, line: Option<usize>, words: String) -> Finding {
    Finding {
        level,
        path: path.to_string(),
        line,
        words,
    }
}

/// The line, counted from 1, that a byte of the text is on.
fn line_of(text: &str, at: usize) -> usize {
    text.as_bytes()[..at.min(text.len())]
        .iter()
        .filter(|b| **b == b'\n')
        .count()
        + 1
}

// ---- Where an address leads ----

/// What kind of place an address in a template leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leads {
    /// Somewhere other than the gallery: another site, or an address that
    /// starts with `//`.
    Elsewhere,
    /// An email address or a telephone number.
    Contact,
    /// `javascript:` and its kind: code, not a place.
    Script,
    /// `data:`: a file written into the address.
    Data,
}

/// Where an address leads, or nothing when it stays in the gallery. Tabs
/// and line breaks are dropped first, as browsers drop them.
fn leads(address: &str) -> Option<Leads> {
    let cleaned: String = address.chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    let a = cleaned.trim_matches(|c: char| c <= ' ');
    if a.starts_with("//") || a.starts_with("\\\\") || a.starts_with("/\\") || a.starts_with("\\/") {
        return Some(Leads::Elsewhere);
    }
    let end = a.find([':', '/', '?', '#'])?;
    if !a[end..].starts_with(':') {
        return None;
    }
    let scheme = a[..end].to_ascii_lowercase();
    let well_formed = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !well_formed {
        return None;
    }
    Some(match scheme.as_str() {
        "javascript" | "vbscript" | "livescript" => Leads::Script,
        "data" => Leads::Data,
        "mailto" | "tel" | "sms" => Leads::Contact,
        _ => Leads::Elsewhere,
    })
}

/// Turns the character references a browser would read in an attribute
/// back into characters, so `&#106;avascript:` is seen for what it is.
fn decode_references(value: &str) -> String {
    if !value.contains('&') {
        return value.to_string();
    }
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|e| *e <= 12);
        let decoded = end.and_then(|e| {
            let name = &rest[1..e];
            let number = |digits: &str, radix| u32::from_str_radix(digits, radix).ok().and_then(char::from_u32);
            let c = if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                number(hex, 16)
            } else if let Some(dec) = name.strip_prefix('#') {
                number(dec, 10)
            } else {
                match name.to_ascii_lowercase().as_str() {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "colon" => Some(':'),
                    "sol" => Some('/'),
                    "bsol" => Some('\\'),
                    "tab" => Some('\t'),
                    "newline" => Some('\n'),
                    "period" => Some('.'),
                    _ => None,
                }
            };
            c.map(|c| (c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// ---- HTML and SVG ----

/// One tag, as far as the check needs to read it.
#[derive(Debug)]
struct Tag {
    name: String,
    attributes: Vec<(String, Option<String>)>,
    line: usize,
    closing: bool,
}

impl Tag {
    fn get(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_deref().unwrap_or(""))
    }
}

/// Reads the tags of an HTML or SVG file. It is not a full HTML parser:
/// it reads tags and their attributes, passing over comments and what a
/// script or a style holds, which is what the checks need.
fn tags(text: &str) -> Vec<Tag> {
    let b = text.as_bytes();
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        if lower[i..].starts_with("<!--") {
            i = lower[i + 4..].find("-->").map_or(b.len(), |e| i + 4 + e + 3);
            continue;
        }
        let start = i;
        i += 1;
        let closing = b.get(i) == Some(&b'/');
        if closing {
            i += 1;
        }
        if !b.get(i).is_some_and(u8::is_ascii_alphabetic) {
            if matches!(b.get(i), Some(b'!' | b'?')) {
                i = lower[i..].find('>').map_or(b.len(), |e| i + e + 1);
            }
            continue;
        }
        let name_start = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b':' | b'_')) {
            i += 1;
        }
        let name = lower[name_start..i].to_string();
        let mut attributes = Vec::new();
        loop {
            while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
                i += 1;
            }
            if i >= b.len() {
                break;
            }
            if b[i] == b'>' {
                i += 1;
                break;
            }
            let attr_start = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
                i += 1;
            }
            if attr_start == i {
                i += 1;
                continue;
            }
            let attr = lower[attr_start..i].to_string();
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let mut value = None;
            if b.get(i) == Some(&b'=') {
                i += 1;
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                if let Some(&quote) = b.get(i).filter(|q| matches!(q, b'"' | b'\'')) {
                    i += 1;
                    let value_start = i;
                    while i < b.len() && b[i] != quote {
                        i += 1;
                    }
                    value = Some(decode_references(&text[value_start..i]));
                    i = (i + 1).min(b.len());
                } else {
                    let value_start = i;
                    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                        i += 1;
                    }
                    value = Some(decode_references(&text[value_start..i]));
                }
            }
            attributes.push((attr, value));
        }
        // What a script or a style holds is not markup, so it is passed over.
        if !closing && (name == "script" || name == "style") {
            i = lower[i..].find(&format!("</{name}")).map_or(b.len(), |e| i + e);
        }
        out.push(Tag {
            name,
            attributes,
            line: line_of(text, start),
            closing,
        });
    }
    out
}

/// Attributes whose values are addresses a browser would load or follow.
const ADDRESS_ATTRIBUTES: &[&str] = &[
    "src",
    "href",
    "xlink:href",
    "srcset",
    "imagesrcset",
    "poster",
    "data",
    "action",
    "formaction",
    "background",
    "ping",
    "manifest",
    "cite",
    "longdesc",
    "lowsrc",
    "codebase",
    "archive",
];

/// The kinds of `<script>` a browser runs, by their `type`.
fn runs_as_script(kind: Option<&str>) -> bool {
    match kind.map(|k| k.trim().to_ascii_lowercase()) {
        None => true,
        Some(k) => matches!(
            k.as_str(),
            "" | "module" | "importmap" | "text/javascript" | "application/javascript" | "text/ecmascript"
        ),
    }
}

fn check_markup(path: &str, text: &str, svg: bool, files: &[&str]) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut say = |level, line, words: String| found.push(finding(level, path, Some(line), words));
    for tag in tags(text).iter().filter(|t| !t.closing) {
        let name = tag.name.as_str();
        let line = tag.line;
        match name {
            "base" => say(
                Level::Refused,
                line,
                "<base> would change where every address in the page leads, so a template can't use it.".into(),
            ),
            "iframe" | "frame" | "frameset" | "portal" | "fencedframe" => say(
                Level::Refused,
                line,
                format!("<{name}> puts another page inside this one, which a gallery doesn't allow."),
            ),
            "object" | "embed" | "applet" => say(
                Level::Refused,
                line,
                format!("<{name}> runs content in a browser plugin, which a gallery doesn't allow."),
            ),
            "script" if svg => say(
                Level::Refused,
                line,
                "A picture (an SVG) can't hold script in a gallery. Keep script in the template's .js files.".into(),
            ),
            "script" if runs_as_script(tag.get("type")) && tag.get("src").is_none_or(|s| s.trim().is_empty()) => say(
                Level::Refused,
                line,
                "A <script> written into the page won't run: the gallery allows only script in the template's own .js files. Move it into one and load it with <script src=\"...\">.".into(),
            ),
            "style" if !svg => say(
                Level::Refused,
                line,
                "A <style> written into the page is blocked by the gallery's content security policy. Move it into a .css file and load it with <link rel=\"stylesheet\" href=\"...\">.".into(),
            ),
            "meta" if tag.get("http-equiv").is_some_and(|v| v.trim().eq_ignore_ascii_case("refresh")) => say(
                Level::Refused,
                line,
                "<meta http-equiv=\"refresh\"> moves visitors to another address by itself, which a template mustn't do.".into(),
            ),
            "img" if tag.get("alt").is_none() && !svg => say(
                Level::Warning,
                line,
                "<img> has no alt text, so someone using a screen reader is told nothing about it. Add alt=\"\" if it is only decoration.".into(),
            ),
            _ => {}
        }
        let mut form_sends_elsewhere = false;
        for (attr, value) in &tag.attributes {
            if attr.len() > 2 && attr.starts_with("on") {
                say(
                    Level::Refused,
                    line,
                    format!("{attr}= runs script written into the page, which the gallery's content security policy blocks. Add the listener in a .js file instead."),
                );
                continue;
            }
            if attr == "style" && !svg {
                say(
                    Level::Refused,
                    line,
                    "style=\"...\" written into the page is blocked by the gallery's content security policy. Use a class from a .css file, or set it from script with element.style.".into(),
                );
                continue;
            }
            if !ADDRESS_ATTRIBUTES.contains(&attr.as_str()) {
                continue;
            }
            let value = value.as_deref().unwrap_or("");
            let addresses: Vec<&str> = if attr.ends_with("srcset") {
                value
                    .split(',')
                    .filter_map(|part| part.split_whitespace().next())
                    .collect()
            } else {
                vec![value]
            };
            for address in addresses {
                let said = shown(address.trim());
                match leads(address) {
                    None => {}
                    Some(Leads::Script) => say(
                        Level::Refused,
                        line,
                        format!("{attr}= leads to {said}, which is script, not a place. A template can't use javascript: addresses."),
                    ),
                    Some(Leads::Data) => say(
                        Level::Refused,
                        line,
                        format!("{attr}= holds a data: address, which the gallery's content security policy blocks. Put the file in the template and point to it."),
                    ),
                    Some(Leads::Elsewhere | Leads::Contact) if (name == "a" || name == "area") && attr == "href" => say(
                        Level::Warning,
                        line,
                        format!("links to {said}. A visitor who follows it leaves the gallery. Keevoro tells that site nothing about where they came from."),
                    ),
                    Some(_) if attr == "action" || attr == "formaction" => {
                        form_sends_elsewhere = true;
                        say(
                            Level::Refused,
                            line,
                            format!("this form would send what a visitor types to {said}, somewhere other than the gallery."),
                        );
                    }
                    Some(_) => say(
                        Level::Refused,
                        line,
                        format!("<{name}> loads {said} from somewhere other than the gallery, which its content security policy blocks. Put the file in the template and point to it."),
                    ),
                }
            }
        }
        if name == "form" && !form_sends_elsewhere {
            say(
                Level::Warning,
                line,
                "A gallery can't send forms anywhere: its content security policy stops them. Use a button and script instead.".into(),
            );
        }
        let loads = match name {
            "script" if !svg => tag.get("src"),
            "link"
                if tag
                    .get("rel")
                    .is_some_and(|r| r.split_whitespace().any(|w| w.eq_ignore_ascii_case("stylesheet"))) =>
            {
                tag.get("href")
            }
            _ => None,
        };
        if let Some(address) = loads.filter(|a| leads(a).is_none() && !a.trim().is_empty()) {
            if !files.contains(&resolve(path, address).as_str()) {
                say(
                    Level::Warning,
                    line,
                    format!(
                        "loads {}, which isn't one of the template's files.",
                        shown(address.trim())
                    ),
                );
            }
        }
    }
    found
}

/// Where a relative address in a file leads inside the template.
fn resolve(from: &str, address: &str) -> String {
    let address = address.trim();
    let address = address.split(['?', '#']).next().unwrap_or(address);
    let mut parts: Vec<&str> = if address.starts_with('/') {
        Vec::new()
    } else {
        from.split('/').collect()
    };
    if !address.starts_with('/') {
        parts.pop();
    }
    for part in address.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

// ---- CSS ----

/// The text with its comments blanked out, keeping line breaks so line
/// numbers stay true.
fn without_css_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("/*") {
        out.push_str(&rest[..at]);
        let end = rest[at + 2..].find("*/").map_or(rest.len(), |e| at + 2 + e + 2);
        out.extend(rest[at..end].chars().map(|c| if c == '\n' { '\n' } else { ' ' }));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn check_css(path: &str, text: &str) -> Vec<Finding> {
    let css = without_css_comments(text);
    let lower = css.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut said_at = Vec::new();
    let mut addresses: Vec<(usize, String)> = Vec::new();
    // url(...), quoted or not.
    let mut from = 0;
    while let Some(at) = lower[from..].find("url(") {
        let start = from + at + 4;
        let end = lower[start..].find(')').map_or(css.len(), |e| start + e);
        let inside = css[start..end].trim().trim_matches(['"', '\'']);
        addresses.push((from + at, inside.to_string()));
        said_at.push(from + at..end);
        from = end.max(start);
    }
    // @import "..." without url().
    let mut from = 0;
    while let Some(at) = lower[from..].find("@import") {
        let start = from + at + 7;
        let rest = css[start..].trim_start();
        if let Some(quote) = rest.chars().next().filter(|q| matches!(q, '"' | '\'')) {
            let value = rest[1..].split(quote).next().unwrap_or("");
            let skipped = css[start..].len() - rest.len();
            addresses.push((from + at, value.to_string()));
            said_at.push(from + at..start + skipped + value.len() + 2);
        }
        from = start;
    }
    addresses.sort_by_key(|(at, _)| *at);
    for (at, address) in addresses {
        let line = Some(line_of(&css, at));
        let said = shown(&address);
        match leads(&address) {
            None => {}
            Some(Leads::Data) => found.push(finding(
                Level::Refused,
                path,
                line,
                "holds a data: address, which the gallery's content security policy blocks. Put the file in the template and point to it.".into(),
            )),
            Some(_) => found.push(finding(
                Level::Refused,
                path,
                line,
                format!("loads {said} from somewhere other than the gallery, which its content security policy blocks. Put the file in the template and point to it."),
            )),
        }
    }
    for word in ["expression(", "-moz-binding"] {
        let mut from = 0;
        while let Some(at) = lower[from..].find(word) {
            found.push(finding(
                Level::Refused,
                path,
                Some(line_of(&css, from + at)),
                format!(
                    "{} is script hidden in CSS, from old browsers, and no gallery may use it.",
                    word.trim_end_matches('(')
                ),
            ));
            from += at + word.len();
        }
    }
    for (at, address) in mentions(&css) {
        if !said_at.iter().any(|r| r.contains(&at)) {
            found.push(finding(
                Level::Warning,
                path,
                Some(line_of(&css, at)),
                format!(
                    "mentions {}. A gallery can't load anything from anywhere but its own address.",
                    shown(&address)
                ),
            ));
        }
    }
    found
}

// ---- JavaScript ----

/// Namespaces that look like web addresses but are only names, which SVG
/// written from script needs. Nothing is ever fetched from them.
const NAMESPACES: &[&str] = &[
    "http://www.w3.org/2000/svg",
    "http://www.w3.org/1999/xhtml",
    "http://www.w3.org/1999/xlink",
    "http://www.w3.org/XML/1998/namespace",
    "http://www.w3.org/2000/xmlns/",
];

/// Every `http://`, `https://` and quoted `//host` in a text, with where
/// it starts, leaving out the namespaces above.
fn mentions(text: &str) -> Vec<(usize, String)> {
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    let end_of = |from: usize| {
        text[from..]
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ')' | '<' | '>' | ','))
            .map_or(text.len(), |e| from + e)
    };
    for scheme in ["http://", "https://"] {
        let mut from = 0;
        while let Some(at) = lower[from..].find(scheme) {
            let start = from + at;
            let end = end_of(start + scheme.len());
            let address = &text[start..end];
            if !NAMESPACES.iter().any(|n| address.starts_with(n)) {
                out.push((start, address.to_string()));
            }
            from = end.max(start + scheme.len());
        }
    }
    for quote in ["\"//", "'//", "`//"] {
        let mut from = 0;
        while let Some(at) = text[from..].find(quote) {
            let start = from + at + 1;
            if text[start + 2..].starts_with(|c: char| c.is_ascii_alphanumeric()) {
                let end = end_of(start + 2);
                out.push((start, text[start..end].to_string()));
            }
            from = start + 2;
        }
    }
    out.sort();
    out
}

/// Where a word begins, but only where it starts a name of its own: so
/// `eval(` but not `retrieval(`.
fn find_names(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(word) {
        let start = from + at;
        let before = start.checked_sub(1).map(|i| b[i]);
        if !before.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$')) {
            out.push(start);
        }
        from = start + word.len();
    }
    out
}

fn check_script(path: &str, text: &str) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut at_each = |words: &[&str], level: Level, say: &dyn Fn(&str) -> String| {
        for word in words {
            for at in find_names(text, word) {
                found.push(finding(level, path, Some(line_of(text, at)), say(word)));
            }
        }
    };
    at_each(&["eval(", "Function("], Level::Refused, &|w| {
        format!(
            "{}) makes code from text, which the gallery's content security policy blocks.",
            if w == "Function(" { "new Function(" } else { w }
        )
    });
    at_each(
        &[
            "setTimeout(\"",
            "setTimeout('",
            "setTimeout(`",
            "setInterval(\"",
            "setInterval('",
            "setInterval(`",
        ],
        Level::Refused,
        &|w| {
            format!(
                "{}) is given code as text, which the gallery's content security policy blocks. Give it a function.",
                &w[..w.len() - 1]
            )
        },
    );
    at_each(
        &["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write"],
        Level::Warning,
        &|w| {
            format!("{w} turns text into page content. Names of pictures and collections come from the owner's folders and could hold anything, so set them with textContent.")
        },
    );
    at_each(
        &["localStorage", "sessionStorage", "document.cookie", "indexedDB"],
        Level::Warning,
        &|w| {
            format!("{w} remembers something about a visitor. A gallery remembers nothing about the people who look at it beyond the open page.")
        },
    );
    at_each(&["sendBeacon"], Level::Warning, &|_| {
        "sendBeacon sends word of a visit somewhere. A gallery doesn't tell anyone who looked at it.".into()
    });
    for (at, address) in mentions(text) {
        found.push(finding(
            Level::Warning,
            path,
            Some(line_of(text, at)),
            format!("mentions {}. A gallery can't reach anywhere but its own address, so anything fetched from there is blocked, and a link to it takes visitors away.", shown(&address)),
        ));
    }
    found.sort_by_key(|f| f.line);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::tests::{template, INDEX};
    use crate::package::pack;
    use std::path::Path;

    /// The findings for a template made by `change`, as their sentences.
    fn check_with(change: impl FnOnce(&Path)) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        let root = template(dir.path());
        change(&root);
        pack(&root).unwrap();
        let pack = Pack::open(&root).unwrap();
        check_template(&pack)
            .unwrap()
            .findings
            .iter()
            .map(|f| format!("{:?} {f}", f.level))
            .collect()
    }

    fn html(body: &str) -> impl FnOnce(&Path) + '_ {
        move |root| {
            std::fs::write(
                root.join("index.html"),
                INDEX.replace("<main id=\"pictures\"></main>", body),
            )
            .unwrap()
        }
    }

    fn file(name: &'static str, text: &'static str) -> impl FnOnce(&Path) {
        move |root| std::fs::write(root.join(name), text).unwrap()
    }

    #[test]
    fn a_good_template_passes_with_nothing_to_say() {
        assert_eq!(check_with(|_| {}), Vec::<String>::new());
    }

    #[test]
    fn a_template_needs_its_page_and_its_preview() {
        let said = check_with(|root| {
            std::fs::remove_file(root.join("index.html")).unwrap();
            std::fs::remove_file(root.join("preview.png")).unwrap();
            std::fs::write(root.join("page.html"), "<p>Hello</p>").unwrap();
        });
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(
            said[0].starts_with("Refused index.html: A template needs index.html"),
            "{said:?}"
        );
        assert!(
            said[1].starts_with("Refused preview.png: A template needs preview.png or preview.webp"),
            "{said:?}"
        );
        // A webp preview is as good.
        let said = check_with(|root| {
            std::fs::remove_file(root.join("preview.png")).unwrap();
            std::fs::write(root.join("preview.webp"), b"RIFF\x04\x00\x00\x00WEBPVP8 ").unwrap();
        });
        assert_eq!(said, Vec::<String>::new());
    }

    #[test]
    fn the_title_is_given_so_it_cannot_be_a_setting() {
        let said = check_with(|root| {
            let manifest = crate::pack::tests::TEMPLATE_MANIFEST.to_string()
                + "title = { label = \"Title\", kind = \"text\", default = \"Ours\" }\n";
            std::fs::write(root.join("plugin.toml"), manifest).unwrap();
        });
        assert_eq!(
            said,
            ["Refused plugin.toml: settings.title can't be a setting of the template's own: Keevoro always gives a gallery its title."]
        );
    }

    #[test]
    fn script_and_style_written_into_the_page_are_refused() {
        let said = check_with(html(
            "<script>alert(1)</script>\n<style>p{}</style>\n<p style=\"color:red\" onclick=\"go()\">Hi</p>\n\
             <SCRIPT type=module>x</SCRIPT>\n<script type=\"application/json\">{\"a\":1}</script>\n\
             <script src=\"\"></script>",
        ));
        let line = |n: usize| format!("index.html, line {n}:");
        assert_eq!(said.len(), 6, "{said:#?}");
        assert!(
            said[0].contains(&line(9)) && said[0].contains("A <script> written into the page won't run"),
            "{said:#?}"
        );
        assert!(
            said[1].contains(&line(10)) && said[1].contains("A <style> written"),
            "{said:#?}"
        );
        assert!(
            said[2].contains("style=\"...\" written") && said[2].contains(&line(11)),
            "{said:#?}"
        );
        assert!(said[3].contains("onclick= runs script"), "{said:#?}");
        assert!(said[4].contains(&line(12)) && said[4].contains("<script>"), "{said:#?}");
        assert!(said[5].contains(&line(14)), "an empty src is no src: {said:#?}");
        assert!(said.iter().all(|s| s.starts_with("Refused")), "{said:#?}");
    }

    #[test]
    fn anything_loaded_from_elsewhere_is_refused() {
        let said = check_with(html(
            "<img alt=\"\" src=\"https://cdn.example.com/a.png\">\n\
             <link rel=\"stylesheet\" href=\"//fonts.example.com/a.css\">\n\
             <script src=\"HTTP://example.com/x.js\"></script>\n\
             <img alt=\"\" srcset=\"a.png 1x, https://example.com/b.png 2x\">\n\
             <video poster=\"\\\\example.com\\p.jpg\"></video>\n\
             <img alt=\"\" src=\"data:image/png;base64,AAAA\">\n\
             <a href=\"&#106;avascript:go()\">Go</a>\n\
             <img alt=\"\" src=\"java\tscript:go()\">\n\
             <svg><use xlink:href=\"https://example.com/s.svg#a\"></use></svg>",
        ));
        assert_eq!(said.len(), 9, "{said:#?}");
        assert!(
            said[0].contains("<img> loads \"https://cdn.example.com/a.png\" from somewhere other than the gallery"),
            "{said:#?}"
        );
        assert!(
            said[1].contains("<link> loads \"//fonts.example.com/a.css\""),
            "{said:#?}"
        );
        assert!(
            said[2].contains("<script> loads \"HTTP://example.com/x.js\""),
            "{said:#?}"
        );
        assert!(said[3].contains("\"https://example.com/b.png\""), "{said:#?}");
        assert!(said[4].contains("<video> loads"), "{said:#?}");
        assert!(said[5].contains("data: address"), "{said:#?}");
        assert!(
            said[6].contains("javascript:") && said[6].contains("\"javascript:go()\""),
            "{said:#?}"
        );
        assert!(said[7].contains("which is script, not a place"), "{said:#?}");
        assert!(said[8].contains("<use> loads"), "{said:#?}");
        assert!(said.iter().all(|s| s.starts_with("Refused")), "{said:#?}");
    }

    #[test]
    fn pages_inside_pages_plugins_and_base_are_refused() {
        let said = check_with(html(
            "<base href=\"/\"><iframe src=\"a.html\"></iframe><object data=\"a.svg\"></object><embed src=\"a.svg\">\
             <meta http-equiv=\"Refresh\" content=\"0; url=elsewhere.html\">",
        ));
        assert_eq!(said.len(), 5, "{said:#?}");
        assert!(said[0].contains("<base> would change where every address"), "{said:#?}");
        assert!(
            said[1].contains("<iframe> puts another page inside this one"),
            "{said:#?}"
        );
        assert!(
            said[2].contains("<object> runs content in a browser plugin"),
            "{said:#?}"
        );
        assert!(said[3].contains("<embed>"), "{said:#?}");
        assert!(said[4].contains("http-equiv=\"refresh\""), "{said:#?}");
    }

    #[test]
    fn forms_and_links_elsewhere_are_said() {
        let said = check_with(html(
            "<form action=\"https://example.com/collect\"><input name=\"email\"></form>\n\
             <form><button formaction=\"//example.com\">Send</button></form>\n<form></form>\n\
             <a href=\"https://example.com\">Made by Example Ltd</a> <a href=\"mailto:you@example.com\">Write</a>\n\
             <a href=\"#top\">Top</a> <a href=\"about.html\">About</a>",
        ));
        assert_eq!(said.len(), 6, "{said:#?}");
        assert!(
            said[0].starts_with("Refused")
                && said[0].contains("send what a visitor types to \"https://example.com/collect\""),
            "{said:#?}"
        );
        assert!(
            said[1].starts_with("Warning") && said[1].contains("can't send forms"),
            "{said:#?}"
        );
        assert!(
            said[2].starts_with("Refused") && said[2].contains("\"//example.com\""),
            "{said:#?}"
        );
        assert!(
            said[3].starts_with("Warning") && said[3].contains("can't send forms"),
            "{said:#?}"
        );
        assert!(
            said[4].starts_with("Warning")
                && said[4].contains("links to \"https://example.com\". A visitor who follows it leaves the gallery"),
            "{said:#?}"
        );
        assert!(
            said[5].starts_with("Warning") && said[5].contains("mailto:"),
            "{said:#?}"
        );
    }

    #[test]
    fn missing_alt_text_and_missing_files_are_warned_about() {
        let said = check_with(html(
            "<img src=\"preview.png\">\n<script src=\"gone.js\"></script>\n<link rel=\"stylesheet\" href=\"./calm.css?v=2\">\n\
             <!-- <iframe src=\"https://example.com\"></iframe> is only a comment -->",
        ));
        assert_eq!(said.len(), 2, "{said:#?}");
        assert!(
            said[0].starts_with("Warning index.html, line 9: <img> has no alt text"),
            "{said:#?}"
        );
        assert!(
            said[1].contains("loads \"gone.js\", which isn't one of the template's files."),
            "{said:#?}"
        );
    }

    #[test]
    fn script_in_an_svg_is_refused_but_its_namespace_is_not() {
        let said = check_with(file(
            "icon.svg",
            "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\">\n\
             <style>path { fill: red }</style><path d=\"M0 0\"/>\n<script>go()</script>\n\
             <image href=\"https://example.com/a.png\"/><rect onload=\"go()\"/></svg>",
        ));
        assert_eq!(said.len(), 3, "{said:#?}");
        assert!(
            said[0].contains("icon.svg, line 3: A picture (an SVG) can't hold script"),
            "{said:#?}"
        );
        assert!(said[1].contains("<image> loads"), "{said:#?}");
        assert!(said[2].contains("onload= runs script"), "{said:#?}");
    }

    #[test]
    fn css_from_elsewhere_is_refused_and_its_comments_are_not_read() {
        let said = check_with(file(
            "calm.css",
            "/* Made with https://example.com\n   url(https://example.com/x.png) */\n\
             @import url(\"https://fonts.example.com/a.css\");\n@import '//example.com/b.css';\n@import \"local.css\";\n\
             body { background: url(paper.png); }\n.a { background-image: URL( 'https://example.com/a.png' ) }\n\
             .b { background: url(data:image/png;base64,AAAA) }\n.c { width: expression(go()) }\n\
             .d::after { content: \"see https://example.com\" }",
        ));
        assert_eq!(said.len(), 6, "{said:#?}");
        assert!(
            said[0].contains("calm.css, line 3: loads \"https://fonts.example.com/a.css\""),
            "{said:#?}"
        );
        assert!(said[1].contains("line 4: loads \"//example.com/b.css\""), "{said:#?}");
        assert!(
            said[2].contains("line 7: loads \"https://example.com/a.png\""),
            "{said:#?}"
        );
        assert!(said[3].contains("line 8: holds a data: address"), "{said:#?}");
        assert!(
            said[4].contains("line 9: expression is script hidden in CSS"),
            "{said:#?}"
        );
        assert!(
            said[5].starts_with("Warning calm.css, line 10: mentions \"https://example.com\""),
            "{said:#?}"
        );
    }

    #[test]
    fn script_that_makes_code_from_text_is_refused_and_habits_are_warned_about() {
        let said = check_with(file(
            "calm.js",
            "const retrieval = (x) => x\neval('1')\nwindow.eval(x)\nnew Function('a', 'return a')\n\
             setTimeout('go()', 10)\nsetTimeout(go, 10)\nel.innerHTML = name\nlocalStorage.setItem('seen', 1)\n\
             document.cookie = 'a=1'\nnavigator.sendBeacon('/x')\nfetch('https://example.com/track')\n\
             const a = '//cdn.example.com/x.js'\nconst svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg')\n\
             const note = 'a // b'\n",
        ));
        let lines: Vec<&str> = said.iter().map(|s| s.split(':').next().unwrap()).collect();
        assert_eq!(
            lines,
            [
                "Refused calm.js, line 2",
                "Refused calm.js, line 3",
                "Refused calm.js, line 4",
                "Refused calm.js, line 5",
                "Warning calm.js, line 7",
                "Warning calm.js, line 8",
                "Warning calm.js, line 9",
                "Warning calm.js, line 10",
                "Warning calm.js, line 11",
                "Warning calm.js, line 12",
            ],
            "{said:#?}"
        );
        assert!(said[0].contains("eval() makes code from text"), "{said:#?}");
        assert!(said[2].contains("new Function() makes code from text"), "{said:#?}");
        assert!(said[3].contains("setTimeout() is given code as text"), "{said:#?}");
        assert!(said[4].contains("innerHTML turns text into page content"), "{said:#?}");
        assert!(
            said[5].contains("localStorage remembers something about a visitor"),
            "{said:#?}"
        );
        assert!(said[8].contains("mentions \"https://example.com/track\""), "{said:#?}");
        assert!(said[9].contains("\"//cdn.example.com/x.js\""), "{said:#?}");
    }

    #[test]
    fn a_file_full_of_one_mistake_says_it_a_few_times() {
        let said = check_with(file("calm.js", Box::leak("eval(x)\n".repeat(80).into_boxed_str())));
        assert_eq!(said.len(), MOST_FINDINGS_PER_FILE + 1);
        assert_eq!(
            said.last().unwrap(),
            "Refused calm.js: and 30 more like these, not listed."
        );
    }

    /// The Plain template that comes with Keevoro keeps every rule, with
    /// nothing even worth a look, and its list of files is up to date.
    #[test]
    fn the_plain_template_passes_with_nothing_to_say() {
        let plain = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/templates/plain");
        let pack = Pack::open(&plain).unwrap();
        assert_eq!(pack.package().manifest.interface.to_string(), TEMPLATE_INTERFACE);
        assert_eq!(check_template(&pack).unwrap(), TemplateCheck::default());
    }

    /// The browser test (`scripts/template-sample.mjs`) reads the headers
    /// from this file's source, so it serves exactly what a gallery is
    /// served with. This keeps the source in the shape it reads: the
    /// policy on one line, and each header a `("name", value)` pair.
    #[test]
    fn the_browser_test_can_read_the_headers_from_here() {
        let source = include_str!("template.rs");
        assert!(
            source.contains(&format!(
                "pub const CONTENT_SECURITY_POLICY: &str = \"{CONTENT_SECURITY_POLICY}\";"
            )),
            "keep the policy on one line: scripts/template-sample.mjs reads it"
        );
        for (name, value) in GALLERY_HEADERS {
            let written = if *value == CONTENT_SECURITY_POLICY {
                format!("(\"{name}\", CONTENT_SECURITY_POLICY)")
            } else {
                format!("(\"{name}\", \"{value}\")")
            };
            assert!(
                source.contains(&written),
                "{written}: scripts/template-sample.mjs reads it so"
            );
        }
    }

    #[test]
    fn where_addresses_lead() {
        for (address, expected) in [
            ("a.png", None),
            ("fonts/a.woff2", None),
            ("#top", None),
            ("?x=https://example.com", None),
            ("/index.html", None),
            ("a:b/c", Some(Leads::Elsewhere)),
            ("https://example.com", Some(Leads::Elsewhere)),
            (" //example.com", Some(Leads::Elsewhere)),
            ("/\\example.com", Some(Leads::Elsewhere)),
            ("ftp://example.com", Some(Leads::Elsewhere)),
            ("JavaScript:go()", Some(Leads::Script)),
            ("java\nscript:go()", Some(Leads::Script)),
            ("data:,x", Some(Leads::Data)),
            ("mailto:you@example.com", Some(Leads::Contact)),
            ("1a:b", None),
        ] {
            assert_eq!(leads(address), expected, "{address:?}");
        }
        assert_eq!(
            decode_references("&#106;ava&#X73;cript&colon;x &amp; &bogus; &"),
            "javascript:x & &bogus; &"
        );
        assert_eq!(resolve("pages/a.html", "../calm.css"), "calm.css");
        assert_eq!(resolve("pages/a.html", "/calm.css#x"), "calm.css");
        assert_eq!(resolve("index.html", "./js/a.js?v=1"), "js/a.js");
    }

    #[test]
    fn a_pack_for_something_else_is_not_checked_as_a_template() {
        // Only template@1 packs open today, so this is the guard for later.
        let dir = tempfile::tempdir().unwrap();
        let root = template(dir.path());
        pack(&root).unwrap();
        let pack = Pack::open(&root).unwrap();
        assert!(check_template(&pack).is_ok());
    }

    #[test]
    fn every_sentence_is_plain() {
        let said = check_with(html(
            "<script>x</script><style></style><p style=\"\" onclick=\"\"></p><base><iframe></iframe><object></object>\
             <img src=\"https://example.com\"><img alt=\"\" src=\"data:,\"><a href=\"https://example.com\"></a><form></form>\
             <meta http-equiv=\"refresh\"><img alt=\"\" src=\"javascript:x\">",
        ));
        assert!(said.len() >= 12, "{said:#?}");
        for s in said {
            assert!(!s.contains('\u{2014}') && !s.contains('\u{2013}'), "{s}");
            assert!(s.ends_with('.'), "{s}");
        }
    }

    #[test]
    fn the_policy_allows_only_the_gallery_itself() {
        let parts: Vec<&str> = CONTENT_SECURITY_POLICY.split("; ").collect();
        assert_eq!(parts[0], "default-src 'none'");
        for part in &parts {
            assert!(
                !part.contains("unsafe") && !part.contains('*') && !part.contains("http") && !part.contains("data:"),
                "{part}"
            );
            let mut words = part.split(' ');
            let directive = words.next().unwrap();
            assert!(words.all(|w| w == "'self'" || w == "'none'"), "{part}");
            assert!(
                directive.ends_with("-src") || ["base-uri", "form-action", "frame-ancestors"].contains(&directive),
                "{part}"
            );
        }
        for (name, value) in GALLERY_HEADERS {
            assert_eq!(*name, name.to_ascii_lowercase());
            assert!(!value.is_empty() && !value.contains('\n'));
        }
    }
}
