//! Per-run artefact directories outside the working tree (sync model §7.2).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct RunDir {
    pub id: String,
    pub path: PathBuf,
}

impl RunDir {
    /// Creates `$RUNNER_TEMP/scripture/runs/<id>` or `<state dir>/scripture/runs/<repo>/<id>`
    /// with mode 0700.
    pub fn create(repo_root: &Path) -> std::io::Result<RunDir> {
        let base = match std::env::var_os("RUNNER_TEMP") {
            Some(t) if !t.is_empty() => PathBuf::from(t).join("scripture").join("runs"),
            _ => state_dir()
                .join("scripture")
                .join("runs")
                .join(repo_key(repo_root)),
        };
        std::fs::create_dir_all(&base)?;
        restrict(&base)?;
        let id = new_run_id();
        let path = base.join(&id);
        std::fs::create_dir(&path)?;
        restrict(&path)?;
        Ok(RunDir { id, path })
    }

    /// Creates a new file in the run directory; fails if it exists (no clobbering, no
    /// following planted symlinks).
    pub fn create_file(&self, name: &str) -> std::io::Result<File> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.custom_flags(libc::O_NOFOLLOW).mode(0o600);
        }
        opts.open(self.path.join(name))
    }

    pub fn write_new(&self, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
        let mut f = self.create_file(name)?;
        f.write_all(bytes)?;
        Ok(self.path.join(name))
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    pub fn reverted_dir(&self) -> PathBuf {
        self.path.join("reverted")
    }
}

fn restrict(p: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700))?;
    }
    let _ = p;
    Ok(())
}

fn state_dir() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(x);
    }
    if cfg!(windows)
        && let Some(l) = std::env::var_os("LOCALAPPDATA")
    {
        return PathBuf::from(l);
    }
    match std::env::var_os("HOME") {
        Some(h) => PathBuf::from(h).join(".local").join("state"),
        None => std::env::temp_dir(),
    }
}

/// `<dir name>-<12 hex of the path's sha1>`.
fn repo_key(repo_root: &Path) -> String {
    let name = repo_root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".into());
    let digest =
        scripture_core::hash::blob_digest_bytes(repo_root.to_string_lossy().as_bytes()).to_string();
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{safe}-{}", &digest[..12])
}

/// `YYYYMMDDTHHMMSSZ-<8 hex>`.
pub fn new_run_id() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let (y, mo, d, h, mi, s) = civil(now.as_secs() as i64);
    let entropy = format!(
        "{}-{}-{:?}",
        now.as_nanos(),
        std::process::id(),
        std::thread::current().id()
    );
    let hex = scripture_core::hash::blob_digest_bytes(entropy.as_bytes()).to_string();
    format!("{y:04}{mo:02}{d:02}T{h:02}{mi:02}{s:02}Z-{}", &hex[..8])
}

/// RFC 3339 UTC timestamp, e.g. `2026-10-08T12:00:00Z`.
pub fn rfc3339_now() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let (y, mo, d, h, mi, s) = civil(now.as_secs() as i64);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// Unix seconds → (year, month, day, hour, minute, second), proleptic Gregorian UTC.
fn civil(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant's days-from-civil inverse.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (
        y,
        m,
        d,
        (rem / 3600) as u32,
        ((rem % 3600) / 60) as u32,
        (rem % 60) as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(civil(1_791_460_800), (2026, 10, 8, 12, 0, 0));
        assert_eq!(civil(951_782_400), (2000, 2, 29, 0, 0, 0));
    }

    #[test]
    fn run_ids_have_the_documented_shape() {
        let id = new_run_id();
        assert_eq!(id.len(), "20261008T120000Z-1a2b3c4d".len());
        assert_eq!(&id[8..9], "T");
        assert_ne!(new_run_id(), id);
    }

    #[test]
    fn files_are_created_exclusively() {
        let tmp = tempfile::tempdir().unwrap();
        // SAFETY: test-only override of RUNNER_TEMP.
        unsafe { std::env::set_var("RUNNER_TEMP", tmp.path()) };
        let run = RunDir::create(tmp.path()).unwrap();
        run.write_new("prompt-1.md", b"x").unwrap();
        assert!(run.write_new("prompt-1.md", b"y").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc/hosts", run.file("planted")).unwrap();
            assert!(run.create_file("planted").is_err());
        }
    }
}
