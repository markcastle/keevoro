//! The headers every answer from a gallery carries.
//!
//! A copy of `GALLERY_HEADERS` in `crates/keevoro-plugin/src/template.rs`,
//! which is where they are decided. This plugin is built on its own and
//! cannot depend on that crate, so a test in Keevoro (`keevoro-api`, the
//! gallery module) reads this file and fails if the two differ.

pub const GALLERY_HEADERS: &[(&str, &str)] = &[
    (
        "content-security-policy",
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; media-src 'self'; font-src 'self'; connect-src 'self'; manifest-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
    ),
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "no-referrer"),
    ("permissions-policy", "camera=(), microphone=(), geolocation=()"),
    ("cross-origin-opener-policy", "same-origin"),
    ("cross-origin-resource-policy", "same-origin"),
];

/// The headers as a JavaScript module the Worker imports.
pub fn module() -> String {
    let mut out = String::from(
        "// Made by Keevoro's Cloudflare gallery publisher from GALLERY_HEADERS.\nexport const GALLERY_HEADERS = [\n",
    );
    for (name, value) in GALLERY_HEADERS {
        out.push_str(&format!(
            "  [{}, {}],\n",
            serde_json::to_string(name).unwrap_or_default(),
            serde_json::to_string(value).unwrap_or_default()
        ));
    }
    out.push_str("]\n");
    out
}

/// The same headers as a `_headers` rule for every static asset, which
/// Cloudflare adds to pages and lists it serves without running the Worker.
pub fn rules() -> String {
    let mut out = String::from("/*\n");
    for (name, value) in GALLERY_HEADERS {
        out.push_str(&format!("  {name}: {value}\n"));
    }
    out
}
