//! Git-compatible blob digests.
//!
//! Lock entries store the git blob id of the spec content they correspond to, so the
//! previous content can always be read back from history with `git cat-file`.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha1::{Digest as _, Sha1};

/// A 20-byte SHA-1 git blob id.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Digest([u8; 20]);

impl Digest {
    /// First 7 hex characters, as `git log --abbrev` would show.
    pub fn short(&self) -> String {
        self.to_string()[..7].to_string()
    }

    pub fn as_bytes(&self) -> &[u8; 20] {
        &self.0
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for b in &self.0 {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Digest({self})")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid digest {0:?}: expected 40 lowercase hex characters")]
pub struct ParseDigestError(pub String);

impl FromStr for Digest {
    type Err = ParseDigestError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bytes = s.as_bytes();
        if bytes.len() != 40 {
            return Err(ParseDigestError(s.to_string()));
        }
        let mut out = [0u8; 20];
        for (i, chunk) in bytes.chunks(2).enumerate() {
            let hi = hex_val(chunk[0]).ok_or_else(|| ParseDigestError(s.to_string()))?;
            let lo = hex_val(chunk[1]).ok_or_else(|| ParseDigestError(s.to_string()))?;
            out[i] = (hi << 4) | lo;
        }
        Ok(Digest(out))
    }
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    }
}

impl Serialize for Digest {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Digest {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// Converts CRLF line endings to LF. Lone CR characters are left untouched.
pub fn normalize_newlines(text: &str) -> Cow<'_, str> {
    if text.contains("\r\n") {
        Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// The git blob id of `text` after CRLF→LF normalisation:
/// `sha1("blob {len}\0{bytes}")`.
pub fn blob_digest(text: &str) -> Digest {
    let normalized = normalize_newlines(text);
    blob_digest_bytes(normalized.as_bytes())
}

/// The git blob id of raw bytes (no normalisation).
pub fn blob_digest_bytes(bytes: &[u8]) -> Digest {
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", bytes.len()).as_bytes());
    hasher.update(bytes);
    let out = hasher.finalize();
    let mut d = [0u8; 20];
    d.copy_from_slice(&out);
    Digest(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_blob_matches_git() {
        assert_eq!(
            blob_digest("").to_string(),
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        );
    }

    #[test]
    fn hello_matches_git() {
        assert_eq!(
            blob_digest("hello\n").to_string(),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
    }

    #[test]
    fn crlf_and_lf_hash_identically() {
        assert_eq!(blob_digest("a\r\nb\r\n"), blob_digest("a\nb\n"));
        assert_ne!(blob_digest("a\rb"), blob_digest("a\nb"));
    }

    #[test]
    fn round_trips_through_string() {
        let d = blob_digest("x");
        let parsed: Digest = d.to_string().parse().unwrap();
        assert_eq!(parsed, d);
        assert_eq!(d.short().len(), 7);
    }

    #[test]
    fn rejects_bad_digests() {
        assert!("abc".parse::<Digest>().is_err());
        assert!(
            "E69DE29BB2D1D6434B8B29AE775AD8C2E48C5391"
                .parse::<Digest>()
                .is_err()
        );
        assert!(
            "g69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
                .parse::<Digest>()
                .is_err()
        );
    }
}
