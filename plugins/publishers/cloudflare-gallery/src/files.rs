//! The gallery's files as Cloudflare is given them: static assets with a
//! hash each, the route files the Worker reads, and the multipart bodies
//! they travel in.
//!
//! Layout of the assets:
//!
//! - `/<link>/...`: the template's files, `gallery.json` and the list,
//!   served as they are, before the Worker runs, to anyone with the link.
//! - `/_keevoro/routes/<n>.json`: which addresses may be answered from the
//!   backup, and with which file. Never served to a visitor: the Worker is
//!   asked first for anything under `/_keevoro/`, and says "not found".

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// One static asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    /// Its address, from `/`.
    pub path: String,
    pub bytes: Vec<u8>,
    pub content_type: String,
    /// The name Cloudflare knows it by: see [`hash`].
    pub hash: String,
}

impl Asset {
    pub fn new(path: String, bytes: Vec<u8>) -> Asset {
        let content_type = content_type(&path).to_string();
        let hash = hash(&path, &bytes);
        Asset {
            path,
            bytes,
            content_type,
            hash,
        }
    }
}

/// A file's name for Cloudflare: the first 32 hexadecimal characters of the
/// BLAKE3 hash of its contents in base64 followed by its ending, as
/// Cloudflare's own `wrangler` names them. The same file always gets the
/// same name, so Cloudflare asks only for files it does not have yet.
pub fn hash(path: &str, bytes: &[u8]) -> String {
    let ending = path
        .rsplit_once('.')
        .map(|(_, e)| e)
        .filter(|e| !e.contains('/'))
        .unwrap_or("");
    let mut text = base64(bytes);
    text.push_str(ending);
    let hex = blake3::hash(text.as_bytes()).to_hex();
    hex[..32].to_string()
}

/// What a file is, from its ending, for the `Content-Type` it is served with.
pub fn content_type(path: &str) -> &'static str {
    let ending = path
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ending.as_str() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        "md" => "text/markdown; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// One address the Worker may answer from the backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub path: String,
    pub key: String,
    pub content_type: String,
    pub size: u64,
    /// Empty for a preview; the name to save an original as.
    pub name: String,
}

/// About this many routes go in each route file: a few tens of kilobytes,
/// quick for the Worker to read and keep.
pub const ROUTES_PER_FILE: usize = 200;
/// Never more route files than this, however big the gallery.
pub const MOST_ROUTE_FILES: usize = 256;

/// How many route files a gallery with this many routes has.
pub fn shard_count(routes: usize) -> usize {
    routes.div_ceil(ROUTES_PER_FILE).clamp(1, MOST_ROUTE_FILES)
}

/// Which route file an address is in. The Worker works out the same with
/// the SHA-256 built into every Worker: the hash's first four bytes, read
/// as one number, divided by the number of files.
pub fn shard_of(path: &str, shards: usize) -> usize {
    let digest = Sha256::digest(path.as_bytes());
    let n = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
    (n as usize) % shards.max(1)
}

/// The route files, as assets: `/_keevoro/routes/<n>.json`, each an object
/// from address to `[key, content type, size, name]`.
pub fn route_files(routes: &[Route]) -> (usize, Vec<Asset>) {
    let shards = shard_count(routes.len());
    let mut files: Vec<BTreeMap<&str, serde_json::Value>> = vec![BTreeMap::new(); shards];
    for r in routes {
        files[shard_of(&r.path, shards)].insert(
            r.path.as_str(),
            serde_json::json!([r.key, r.content_type, r.size, r.name]),
        );
    }
    let assets = files
        .into_iter()
        .enumerate()
        .map(|(n, routes)| {
            let bytes = serde_json::to_vec(&routes).unwrap_or_else(|_| b"{}".to_vec());
            Asset::new(format!("/_keevoro/routes/{n}.json"), bytes)
        })
        .collect();
    (shards, assets)
}

/// Standard base64, with padding.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Base64 for addresses and cookies: `-` and `_`, no padding.
pub fn base64_url(bytes: &[u8]) -> String {
    base64(bytes).trim_end_matches('=').replace('+', "-").replace('/', "_")
}

/// A `multipart/form-data` body, built a part at a time.
pub struct Multipart {
    boundary: String,
    body: Vec<u8>,
}

impl Multipart {
    pub fn new(boundary: String) -> Multipart {
        Multipart {
            boundary,
            body: Vec::new(),
        }
    }

    /// Adds one part. Names here are always Keevoro's own (hashes and
    /// module names), never anything a person typed.
    pub fn part(&mut self, name: &str, file_name: Option<&str>, content_type: &str, bytes: &[u8]) {
        self.body
            .extend_from_slice(format!("--{}\r\n", self.boundary).as_bytes());
        let file = file_name.map(|f| format!("; filename=\"{f}\"")).unwrap_or_default();
        self.body
            .extend_from_slice(format!("Content-Disposition: form-data; name=\"{name}\"{file}\r\n").as_bytes());
        self.body
            .extend_from_slice(format!("Content-Type: {content_type}\r\n\r\n").as_bytes());
        self.body.extend_from_slice(bytes);
        self.body.extend_from_slice(b"\r\n");
    }

    pub fn len(&self) -> usize {
        self.body.len()
    }

    /// The `Content-Type` header and the finished body.
    pub fn finish(mut self) -> (String, Vec<u8>) {
        self.body
            .extend_from_slice(format!("--{}--\r\n", self.boundary).as_bytes());
        (format!("multipart/form-data; boundary={}", self.boundary), self.body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard_examples() {
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
        assert_eq!(base64_url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn every_route_is_in_exactly_one_file_and_found_there() {
        let routes: Vec<Route> = (0..450)
            .map(|n| Route {
                path: format!("previews/thumb/{n:016x}.webp"),
                key: format!("renditions/thumb/{n:016x}.webp"),
                content_type: "image/webp".into(),
                size: 48_210,
                name: String::new(),
            })
            .collect();
        let (shards, files) = route_files(&routes);
        assert_eq!(shards, 3);
        assert_eq!(files.len(), 3);
        let mut seen = 0;
        for (n, file) in files.iter().enumerate() {
            let map: BTreeMap<String, serde_json::Value> = serde_json::from_slice(&file.bytes).unwrap();
            for path in map.keys() {
                assert_eq!(shard_of(path, shards), n);
            }
            seen += map.len();
        }
        assert_eq!(seen, 450);
        assert_eq!(shard_count(0), 1);
        assert_eq!(shard_count(1_000_000), MOST_ROUTE_FILES);
    }

    #[test]
    fn a_file_is_named_by_its_contents_and_its_ending() {
        assert_eq!(hash("/a/index.html", b"x"), hash("/b/other.html", b"x"));
        assert_ne!(hash("/a/index.html", b"x"), hash("/a/index.css", b"x"));
        assert_eq!(hash("/a.html", b"x").len(), 32);
    }

    #[test]
    fn a_multipart_body_is_well_formed() {
        let mut m = Multipart::new("b0und".into());
        m.part("abc", Some("abc"), "text/plain", b"hi");
        let (kind, body) = m.finish();
        assert_eq!(kind, "multipart/form-data; boundary=b0und");
        assert_eq!(
            String::from_utf8(body).unwrap(),
            "--b0und\r\nContent-Disposition: form-data; name=\"abc\"; filename=\"abc\"\r\nContent-Type: text/plain\r\n\r\nhi\r\n--b0und--\r\n"
        );
    }
}
