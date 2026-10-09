//! `scripture.lock`: which spec content the code implements (04 §7.2).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::hash::Digest;
use crate::model::group_of;

pub const LOCK_FILE: &str = "scripture.lock";
pub const LOCK_VERSION: u32 = 1;
const HEADER: &str =
    "# scripture.lock — managed by Scripture. Do not edit by hand; use `scripture lock`.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockEntry {
    pub digest: Digest,
    pub path: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub code: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lockfile {
    pub version: u32,
    pub entries: BTreeMap<String, LockEntry>,
}

impl Default for Lockfile {
    fn default() -> Self {
        Lockfile {
            version: LOCK_VERSION,
            entries: BTreeMap::new(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LockError {
    #[error("could not read {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid scripture.lock: {0}")]
    Parse(String),
    #[error("scripture.lock has version {0}, but this Scripture supports version {LOCK_VERSION}")]
    UnsupportedVersion(u32),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLock {
    version: u32,
    #[serde(default)]
    entities: BTreeMap<String, LockEntry>,
}

impl Lockfile {
    /// Parses any valid TOML with the lock schema (the reader is lenient about layout).
    pub fn parse(text: &str) -> Result<Lockfile, LockError> {
        let raw: RawLock = toml::from_str(text).map_err(|e| LockError::Parse(e.to_string()))?;
        if raw.version != LOCK_VERSION {
            return Err(LockError::UnsupportedVersion(raw.version));
        }
        Ok(Lockfile {
            version: raw.version,
            entries: raw.entities,
        })
    }

    /// Loads the lock at `path`. A missing file is an empty lock.
    pub fn load(path: &Path) -> Result<Lockfile, LockError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Lockfile::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Lockfile::default()),
            Err(source) => Err(LockError::Io {
                path: path.display().to_string(),
                source,
            }),
        }
    }

    /// The normative layout: header, version, blank line, `[entities]`, then one inline
    /// table per entity sorted by (group, id), with a blank line between groups so
    /// that concurrent PRs for different groups never touch adjacent lines.
    pub fn to_canonical_string(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "{HEADER}");
        let _ = writeln!(out, "version = {}", self.version);
        out.push('\n');
        out.push_str("[entities]\n");
        let mut rows: Vec<(String, &String, &LockEntry)> = self
            .entries
            .iter()
            .map(|(id, e)| (group_of(id, &e.path), id, e))
            .collect();
        rows.sort_by(|a, b| (a.0.as_str(), a.1.as_str()).cmp(&(b.0.as_str(), b.1.as_str())));
        let mut prev_group: Option<&str> = None;
        for (group, id, entry) in &rows {
            if prev_group.is_some_and(|g| g != group.as_str()) {
                out.push('\n');
            }
            prev_group = Some(group.as_str());
            let _ = write!(
                out,
                "{} = {{ digest = {}, path = {}",
                quote(id),
                quote(&entry.digest.to_string()),
                quote(&entry.path)
            );
            if !entry.code.is_empty() {
                let code: Vec<String> = entry.code.iter().map(|c| quote(c)).collect();
                let _ = write!(out, ", code = [{}]", code.join(", "));
            }
            out.push_str(" }\n");
        }
        out
    }

    /// Writes the canonical form atomically (temp file + rename).
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("lock.tmp");
        std::fs::write(&tmp, self.to_canonical_string())?;
        std::fs::rename(&tmp, path)
    }

    pub fn get(&self, id: &str) -> Option<&LockEntry> {
        self.entries.get(id)
    }

    pub fn set(&mut self, id: &str, entry: LockEntry) {
        self.entries.insert(id.to_string(), entry);
    }

    pub fn remove(&mut self, id: &str) -> Option<LockEntry> {
        self.entries.remove(id)
    }
}

/// A TOML basic string.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::blob_digest;

    fn entry(text: &str, path: &str, code: &[&str]) -> LockEntry {
        LockEntry {
            digest: blob_digest(text),
            path: path.into(),
            code: code.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn sample() -> Lockfile {
        let mut l = Lockfile::default();
        l.set(
            "billing/invoice",
            entry("a", "billing/invoice.md", &["src/billing/invoice.rs"]),
        );
        l.set("billing", entry("b", "billing/README.md", &[]));
        l.set("root", entry("c", "README.md", &[]));
        l.set("weird \"id\"", entry("d", "w.md", &[]));
        l.set("glossary", entry("e", "glossary.md", &[]));
        l
    }

    #[test]
    fn canonical_layout() {
        let text = sample().to_canonical_string();
        let expected = format!(
            "{HEADER}\nversion = 1\n\n[entities]\n\
             \"billing\" = {{ digest = \"{b}\", path = \"billing/README.md\" }}\n\
             \"billing/invoice\" = {{ digest = \"{a}\", path = \"billing/invoice.md\", code = [\"src/billing/invoice.rs\"] }}\n\
             \n\
             \"glossary\" = {{ digest = \"{e}\", path = \"glossary.md\" }}\n\
             \"root\" = {{ digest = \"{c}\", path = \"README.md\" }}\n\
             \"weird \\\"id\\\"\" = {{ digest = \"{d}\", path = \"w.md\" }}\n",
            a = blob_digest("a"),
            b = blob_digest("b"),
            c = blob_digest("c"),
            d = blob_digest("d"),
            e = blob_digest("e"),
        );
        assert_eq!(text, expected);
    }

    #[test]
    fn round_trips_and_is_idempotent() {
        let l = sample();
        let text = l.to_canonical_string();
        let parsed = Lockfile::parse(&text).unwrap();
        assert_eq!(parsed, l);
        assert_eq!(parsed.to_canonical_string(), text);
    }

    #[test]
    fn reader_is_lenient_about_layout() {
        let d = blob_digest("x");
        let text =
            format!("version = 1\n[entities.\"a/b\"]\ndigest = \"{d}\"\npath = \"a/b.md\"\n");
        let l = Lockfile::parse(&text).unwrap();
        assert_eq!(l.get("a/b").unwrap().digest, d);
    }

    #[test]
    fn rejects_bad_digests_and_versions() {
        assert!(
            Lockfile::parse("version = 1\n[entities]\na = { digest = \"zz\", path = \"a.md\" }\n")
                .is_err()
        );
        assert!(matches!(
            Lockfile::parse("version = 2\n"),
            Err(LockError::UnsupportedVersion(2))
        ));
        assert!(Lockfile::parse("version = 1\nextra = 1\n").is_err());
    }

    #[test]
    fn concurrent_group_edits_merge_cleanly() {
        // Two branches change entries of different groups; `git merge-file` must not conflict.
        let mut base = Lockfile::default();
        for g in ["a", "b"] {
            for i in 0..3 {
                base.set(
                    &format!("{g}/e{i}"),
                    entry(&format!("{g}{i}"), &format!("{g}/e{i}.md"), &[]),
                );
            }
        }
        let mut ours = base.clone();
        ours.set("a/e2", entry("changed-a", "a/e2.md", &[]));
        let mut theirs = base.clone();
        theirs.set("b/e0", entry("changed-b", "b/e0.md", &[]));
        let dir = tempfile::tempdir().unwrap();
        let w = |n: &str, l: &Lockfile| {
            let p = dir.path().join(n);
            std::fs::write(&p, l.to_canonical_string()).unwrap();
            p
        };
        let (o, b, t) = (w("ours", &ours), w("base", &base), w("theirs", &theirs));
        let status = std::process::Command::new("git")
            .args(["merge-file", "-p"])
            .arg(&o)
            .arg(&b)
            .arg(&t)
            .output()
            .unwrap();
        assert!(
            status.status.success(),
            "{}",
            String::from_utf8_lossy(&status.stdout)
        );
        let merged = Lockfile::parse(&String::from_utf8(status.stdout).unwrap()).unwrap();
        assert_eq!(merged.get("a/e2"), ours.get("a/e2"));
        assert_eq!(merged.get("b/e0"), theirs.get("b/e0"));
    }

    #[test]
    fn empty_lock_round_trips() {
        let text = Lockfile::default().to_canonical_string();
        assert_eq!(Lockfile::parse(&text).unwrap(), Lockfile::default());
    }

    #[test]
    fn large_lock_round_trips() {
        let mut l = Lockfile::default();
        for i in 0..10_000 {
            l.set(
                &format!("g{}/e{i}", i % 37),
                entry(&i.to_string(), &format!("e{i}.md"), &[]),
            );
        }
        assert_eq!(Lockfile::parse(&l.to_canonical_string()).unwrap(), l);
    }

    #[test]
    fn write_is_atomic_and_loads_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LOCK_FILE);
        assert_eq!(Lockfile::load(&path).unwrap(), Lockfile::default());
        sample().write(&path).unwrap();
        assert_eq!(Lockfile::load(&path).unwrap(), sample());
        assert!(!dir.path().join("scripture.lock.tmp").exists());
    }
}
