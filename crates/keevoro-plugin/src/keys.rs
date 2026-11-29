//! Signing keys: an author's, and the Keevoro team's.
//!
//! A key pair is Ed25519. The public half is the signer's identity: an
//! update must be signed by the same key as the version a person first
//! trusted, so nobody else can ship "version 2" of someone's plugin. People
//! are shown a short [`PublicKey::fingerprint`]; Keevoro itself always
//! compares whole keys.
//!
//! The secret half is precious and never shown. [`SecretKey`] has no
//! `Display`, its `Debug` says `[hidden]`, and it is written only to a new
//! file that only its owner can read, where the computer allows that.

use crate::error::Error;
use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use std::path::Path;
use zeroize::Zeroize;

/// The most a key file may hold. A real one is a few hundred bytes.
const KEY_FILE_LIMIT: usize = 4 * 1024;

/// The secret half of a signing key.
pub struct SecretKey(SigningKey);

/// The public half of a signing key: who signed something.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PublicKey(VerifyingKey);

/// An Ed25519 signature, as it is kept in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Signature(ed25519_dalek::Signature);

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretKey([hidden])")
    }
}

impl SecretKey {
    /// A new key, from the computer's own source of randomness.
    pub fn generate() -> Result<SecretKey, Error> {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed)
            .map_err(|e| Error::Signature(format!("Couldn't get random numbers to make a key ({e}).")))?;
        let key = SigningKey::from_bytes(&seed);
        seed.zeroize();
        Ok(SecretKey(key))
    }

    pub fn public(&self) -> PublicKey {
        PublicKey(self.0.verifying_key())
    }

    pub(crate) fn sign(&self, message: &[u8]) -> Signature {
        Signature(self.0.sign(message))
    }

    /// Writes the key to a new file. An existing file is never replaced,
    /// in case it is a key someone still needs: a lost key cannot sign an
    /// update. On Linux and macOS only the owner can read the file; on
    /// Windows it gets the folder's usual permissions, which for a
    /// person's own folders is already just them.
    pub fn write_new(&self, path: &Path) -> Result<(), Error> {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => Error::Signature(format!(
                "There's already a file at {}. Keevoro won't replace it, in case it is a key you still need.",
                crate::shown(&path.display().to_string())
            )),
            _ => Error::io("write the key to", path, &e),
        })?;
        let mut secret = hex(self.0.as_bytes());
        let mut text = format!(
            "# A Keevoro plugin signing key. Keep this file private: anyone who has it\n\
             # can sign plugins as you. Its fingerprint is {}.\n\
             format = 1\n\
             secret = \"{secret}\"\n",
            self.public().fingerprint()
        );
        let written = file.write_all(text.as_bytes()).and_then(|()| file.sync_all());
        secret.zeroize();
        text.zeroize();
        written.map_err(|e| Error::io("write the key to", path, &e))
    }

    /// Reads a key written by [`SecretKey::write_new`]. On Linux and macOS
    /// a key file other people can read is refused, as `ssh` does, since
    /// the key may already be someone else's.
    pub fn read(path: &Path) -> Result<SecretKey, Error> {
        // Asked on every system, so a key that is not there is said the same way everywhere.
        let meta = std::fs::metadata(path).map_err(|e| Error::io("read the key in", path, &e))?;
        #[cfg(not(unix))]
        let _ = &meta;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return Err(Error::Signature(format!(
                    "{} can be read by other people on this computer, so Keevoro won't sign with it. Make it private first (chmod 600).",
                    crate::shown(&path.display().to_string())
                )));
            }
        }
        let mut bytes = crate::package::read_limited(path, KEY_FILE_LIMIT, "The key file")?;
        let parsed = parse_secret(&bytes);
        bytes.zeroize();
        parsed
    }
}

fn parse_secret(bytes: &[u8]) -> Result<SecretKey, Error> {
    let not_a_key = || Error::Signature("That file isn't a Keevoro signing key.".into());
    let text = std::str::from_utf8(bytes).map_err(|_| not_a_key())?;
    let table: toml::Table = toml::from_str(text).map_err(|_| not_a_key())?;
    if table.len() != 2 || table.get("format").and_then(toml::Value::as_integer) != Some(1) {
        return Err(not_a_key());
    }
    let mut seed: [u8; 32] = table
        .get("secret")
        .and_then(toml::Value::as_str)
        .and_then(unhex)
        .ok_or_else(not_a_key)?;
    let key = SigningKey::from_bytes(&seed);
    seed.zeroize();
    Ok(SecretKey(key))
}

impl PublicKey {
    /// A key written as 64 hexadecimal digits.
    pub fn from_hex(text: &str) -> Result<PublicKey, Error> {
        let bytes: [u8; 32] =
            unhex(text).ok_or_else(|| Error::Signature("A public key must be 64 hexadecimal digits.".into()))?;
        let key = VerifyingKey::from_bytes(&bytes)
            .map_err(|_| Error::Signature("That isn't a public key Keevoro can use.".into()))?;
        // A key of small order would accept signatures it never made.
        if key.is_weak() {
            return Err(Error::Signature("That isn't a public key Keevoro can use.".into()));
        }
        Ok(PublicKey(key))
    }

    /// The short form shown to people: the first 16 hexadecimal digits of
    /// the BLAKE3 hash of the key's 32 bytes, in groups of four, such as
    /// `1a2b 3c4d 5e6f 7a8b`. Enough to tell keys apart by eye, and easy to
    /// read out over the phone; never used to decide anything.
    pub fn fingerprint(&self) -> String {
        let digest = hex(blake3::hash(self.0.as_bytes()).as_bytes());
        let short = digest.get(..16).unwrap_or_default();
        short
            .as_bytes()
            .chunks(4)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(crate) fn verify(&self, message: &[u8], signature: &Signature) -> bool {
        self.0.verify_strict(message, &signature.0).is_ok()
    }
}

/// The whole key, as 64 hexadecimal digits.
impl std::fmt::Display for PublicKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&hex(self.0.as_bytes()))
    }
}

impl std::fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PublicKey({})", self.fingerprint())
    }
}

impl Signature {
    pub(crate) fn from_hex(text: &str) -> Option<Signature> {
        let bytes: [u8; 64] = unhex(text)?;
        Some(Signature(ed25519_dalek::Signature::from_bytes(&bytes)))
    }

    pub(crate) fn to_hex(self) -> String {
        hex(&self.0.to_bytes())
    }
}

/// Lowercase hexadecimal.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Exactly `N` bytes from lowercase hexadecimal, or nothing.
pub(crate) fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 {
        return None;
    }
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; N];
    for (i, pair) in text.as_bytes().chunks(2).enumerate() {
        let (hi, lo) = (digit(*pair.first()?)?, digit(*pair.get(1)?)?);
        *out.get_mut(i)? = hi << 4 | lo;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_signs_and_only_its_own_signatures_check() {
        let key = SecretKey::generate().unwrap();
        let other = SecretKey::generate().unwrap();
        let signature = key.sign(b"keevoro");
        assert!(key.public().verify(b"keevoro", &signature));
        assert!(!key.public().verify(b"keevoro!", &signature));
        assert!(!other.public().verify(b"keevoro", &signature));
        let mut bent = signature.0.to_bytes();
        bent[10] ^= 1;
        let bent = Signature(ed25519_dalek::Signature::from_bytes(&bent));
        assert!(!key.public().verify(b"keevoro", &bent));
        assert_ne!(key.public(), other.public());
    }

    #[test]
    fn a_public_key_goes_to_text_and_back() {
        let key = SecretKey::generate().unwrap().public();
        let text = key.to_string();
        assert_eq!(text.len(), 64);
        assert_eq!(PublicKey::from_hex(&text).unwrap(), key);
        for bad in ["", "zz", &text[..62], &text.to_uppercase(), &format!("{text}00")] {
            assert!(PublicKey::from_hex(bad).is_err(), "{bad}");
        }
        // The identity point: a weak key that would accept forgeries.
        let weak = format!("01{}", "0".repeat(62));
        assert!(PublicKey::from_hex(&weak).is_err());
    }

    #[test]
    fn a_fingerprint_is_sixteen_digits_in_groups_of_four() {
        let key = SecretKey::generate().unwrap().public();
        let print = key.fingerprint();
        assert_eq!(print.len(), 19, "{print}");
        let groups: Vec<&str> = print.split(' ').collect();
        assert_eq!(groups.len(), 4);
        assert!(groups
            .iter()
            .all(|g| g.len() == 4 && g.chars().all(|c| c.is_ascii_hexdigit())));
        let whole = hex(blake3::hash(&unhex::<32>(&key.to_string()).unwrap()).as_bytes());
        assert_eq!(print.replace(' ', ""), whole[..16]);
        assert_eq!(format!("{key:?}"), format!("PublicKey({print})"));
    }

    #[test]
    fn a_secret_key_is_never_shown() {
        let key = SecretKey::generate().unwrap();
        let secret = hex(key.0.as_bytes());
        let debug = format!("{key:?} {:?}", vec![&key]);
        assert!(!debug.contains(&secret), "{debug}");
        assert!(debug.contains("[hidden]"));
    }

    #[test]
    fn a_key_file_is_new_private_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("author.key");
        let key = SecretKey::generate().unwrap();
        key.write_new(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{mode:o}");
        }
        let back = SecretKey::read(&path).unwrap();
        assert_eq!(back.public(), key.public());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(&key.public().fingerprint()));

        // Never over a file that is already there.
        let again = SecretKey::generate().unwrap().write_new(&path).unwrap_err();
        assert!(again.to_string().contains("won't replace it"), "{again}");
        assert_eq!(SecretKey::read(&path).unwrap().public(), key.public());
    }

    #[cfg(unix)]
    #[test]
    fn a_key_file_other_people_can_read_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("author.key");
        SecretKey::generate().unwrap().write_new(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let e = SecretKey::read(&path).unwrap_err();
        assert!(e.to_string().contains("chmod 600"), "{e}");
    }

    #[test]
    fn what_is_not_a_key_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        for (n, bad) in [
            &b""[..],
            b"\xff\xfe",
            b"format = 1\n",
            b"format = 2\nsecret = \"00\"\n",
            b"format = 1\nsecret = \"nothex\"\n",
            b"format = 1\nsecret = \"0000\"\nextra = 1\n",
        ]
        .iter()
        .enumerate()
        {
            let path = dir.path().join(format!("{n}.key"));
            std::fs::write(&path, bad).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            }
            let e = SecretKey::read(&path).unwrap_err();
            assert_eq!(e.to_string(), "That file isn't a Keevoro signing key.");
        }
        let missing = SecretKey::read(&dir.path().join("none.key")).unwrap_err();
        assert!(missing.to_string().starts_with("Couldn't read the key in"), "{missing}");
    }

    #[test]
    fn hex_is_lowercase_and_exact() {
        assert_eq!(hex(&[0, 15, 255]), "000fff");
        assert_eq!(unhex::<3>("000fff"), Some([0, 15, 255]));
        assert_eq!(unhex::<3>("000FFF"), None);
        assert_eq!(unhex::<3>("000ff"), None);
        assert_eq!(unhex::<2>("0g00"), None);
        assert_eq!(unhex::<1>("\u{e9}"), None);
    }
}
