//! A gallery's shared password, scrambled, and its unguessable link.
//!
//! Keevoro never keeps a gallery's password, and the Worker is never given
//! it. What both keep is its scrambled form:
//!
//! ```text
//! pbkdf2-sha256$30000$<salt>$<hash>
//! ```
//!
//! PBKDF2 with HMAC-SHA-256, 30,000 rounds, a salt of 16 random bytes made
//! fresh each time a password is set, and a 32-byte result; salt and hash
//! in base64url without padding. The Worker checks a visitor's guess with
//! the Web Crypto built into every Worker and compares in constant time.
//! 30,000 rounds take a few milliseconds there, well inside the 10 ms of
//! work Cloudflare's free plan allows each request; more would risk
//! signing in failing on that plan. The scrambled form is never public
//! (it is a secret of the Worker), so the rounds matter only if it leaked,
//! and then they slow guessing, not stop it: a long password is what
//! protects a gallery. See `docs/gallery-cloudflare.md`.

use hmac::{KeyInit, Mac};
use sha2::Sha256;

/// Rounds of PBKDF2 for a new password.
pub const ROUNDS: u32 = 30_000;
/// The shortest password Keevoro will set.
pub const SHORTEST: usize = 8;
/// The longest the Worker will check.
pub const LONGEST: usize = 1024;

type HmacSha256 = hmac::Hmac<Sha256>;

/// PBKDF2-HMAC-SHA-256 for one 32-byte block, as RFC 8018 defines it.
pub fn pbkdf2_sha256(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
    let mut out = [0u8; 32];
    let Ok(keyed) = HmacSha256::new_from_slice(password) else {
        return out;
    };
    let mut first = keyed.clone();
    first.update(salt);
    first.update(&1u32.to_be_bytes());
    let mut u: [u8; 32] = first.finalize().into_bytes().into();
    out = u;
    for _ in 1..rounds {
        let mut next = keyed.clone();
        next.update(&u);
        u = next.finalize().into_bytes().into();
        for (o, b) in out.iter_mut().zip(u.iter()) {
            *o ^= b;
        }
    }
    out
}

/// Scrambles a new password with a fresh salt.
pub fn scramble(password: &str) -> crate::Result<String> {
    let length = password.chars().count();
    if length < SHORTEST {
        return Err(crate::Error {
            kind: crate::Kind::Refused,
            message: format!(
                "A gallery's password needs at least {SHORTEST} characters. A few ordinary words together are easy to \
                 share and hard to guess."
            ),
        });
    }
    if password.len() > LONGEST {
        return Err(crate::Error {
            kind: crate::Kind::Refused,
            message: "That password is too long for a gallery.".into(),
        });
    }
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|e| crate::Error {
        kind: crate::Kind::Failed,
        message: format!("This computer gave Keevoro no random numbers ({e})."),
    })?;
    Ok(scramble_with(password, &salt, ROUNDS))
}

/// The scrambled form, from a given salt and number of rounds.
pub fn scramble_with(password: &str, salt: &[u8], rounds: u32) -> String {
    let hash = pbkdf2_sha256(password.as_bytes(), salt, rounds);
    format!(
        "pbkdf2-sha256${rounds}${}${}",
        to_base64_url(salt),
        to_base64_url(&hash)
    )
}

/// Whether a password matches a scrambled form, in constant time.
pub fn matches(password: &str, scrambled: &str) -> bool {
    let parts: Vec<&str> = scrambled.split('$').collect();
    let [kind, rounds, salt, hash] = parts.as_slice() else {
        return false;
    };
    let (Ok(rounds), Some(salt), Some(hash)) = (rounds.parse::<u32>(), from_base64(salt), from_base64(hash)) else {
        return false;
    };
    if *kind != "pbkdf2-sha256" || hash.len() != 32 {
        return false;
    }
    let made = pbkdf2_sha256(password.as_bytes(), &salt, rounds);
    made.iter().zip(hash.iter()).fold(0u8, |d, (a, b)| d | (a ^ b)) == 0
}

/// A gallery's link: 22 letters and digits holding 128 random bits, the
/// same width as a backup's private index name.
pub fn new_link() -> crate::Result<String> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|e| crate::Error {
        kind: crate::Kind::Failed,
        message: format!("This computer gave Keevoro no random numbers ({e})."),
    })?;
    Ok(link_from(random))
}

pub fn link_from(random: [u8; 16]) -> String {
    const ALPHABET: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let mut n = u128::from_be_bytes(random);
    let mut out = String::with_capacity(22);
    for _ in 0..22 {
        out.push(char::from(ALPHABET[usize::try_from(n % 62).unwrap_or(0)]));
        n /= 62;
    }
    out
}

const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn to_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(STANDARD[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn to_base64_url(bytes: &[u8]) -> String {
    to_base64(bytes)
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

/// Reads base64, standard or for addresses, padded or not.
pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut bits = 0u32;
    let mut held = 0u8;
    for c in text.bytes().filter(|c| *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(v);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push(((bits >> held) & 0xff) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn pbkdf2_gives_the_published_test_values() {
        // RFC 7914, section 11, and the widely used SHA-256 vectors.
        assert_eq!(
            hex(&pbkdf2_sha256(b"password", b"salt", 1)),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        assert_eq!(
            hex(&pbkdf2_sha256(b"password", b"salt", 4096)),
            "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a"
        );
    }

    #[test]
    fn a_scrambled_password_says_how_it_was_made_and_matches_only_itself() {
        let scrambled = scramble("blue kettle garden").unwrap();
        let parts: Vec<&str> = scrambled.split('$').collect();
        assert_eq!(parts[0], "pbkdf2-sha256");
        assert_eq!(parts[1], "30000");
        assert_eq!(from_base64(parts[2]).unwrap().len(), 16);
        assert_eq!(from_base64(parts[3]).unwrap().len(), 32);
        assert!(!scrambled.contains("kettle"));
        assert!(matches("blue kettle garden", &scrambled));
        assert!(!matches("blue kettle garde", &scrambled));
        // A fresh salt every time, so the same password never looks the same.
        assert_ne!(scramble("blue kettle garden").unwrap(), scrambled);
    }

    #[test]
    fn a_short_password_is_refused_in_plain_words() {
        let e = scramble("kettle").unwrap_err();
        assert_eq!(e.kind, crate::Kind::Refused);
        assert!(e.message.contains("at least 8 characters"), "{}", e.message);
    }

    #[test]
    fn a_link_holds_128_bits_in_22_letters_and_digits() {
        let link = new_link().unwrap();
        assert_eq!(link.len(), 22);
        assert!(link.chars().all(|c| c.is_ascii_alphanumeric()));
        assert_ne!(new_link().unwrap(), link);
        assert_ne!(link_from([0; 16]), link_from([1; 16]));
    }

    #[test]
    fn base64_reads_back_what_it_wrote() {
        for bytes in [&b""[..], b"f", b"fo", b"foo", &[0xfb, 0xff, 0x00, 0x10]] {
            assert_eq!(from_base64(&to_base64(bytes)).unwrap(), bytes);
            assert_eq!(from_base64(&to_base64_url(bytes)).unwrap(), bytes);
        }
        assert!(from_base64("not base64!").is_none());
    }
}
