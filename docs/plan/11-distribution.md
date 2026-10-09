# 11 — Distribution

A "portable dev dependency" here means one native binary per platform, pinned per
repository, that touches no manifest or build file.

## 1. The canonical path (v0.1)

1. **Install** a prebuilt binary:
   - `install.sh` / `install.ps1 --version X.Y.Z` puts it in `~/.local/bin` (or
     `$SCRIPTURE_INSTALL_DIR`); or
   - download a release archive; or
   - `cargo install --git … --tag vX.Y.Z scripture-cli --locked`.
2. **Pin** it with `requires = ">=0.1, <0.2"` in `scripture/scripture.toml`. The CLI
   refuses to run outside that range. CI pins the same version in the Action
   (`version:`).

This path writes nothing outside `scripture/` (I8). Ecosystem wrappers (npm, PyPI)
are **opt-in conveniences**. They add a dev-dependency entry to `package.json` /
`pyproject.toml`, which some teams prefer for pinning. They are never required.

## 2. Artefacts

The release workflow builds these on `v*` tags:

| Target | Archive contents |
|--------|------------------|
| `aarch64-apple-darwin`, `x86_64-apple-darwin` | `scripture`, `scripture-desktop` |
| `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` | `scripture`, `scripture-desktop` |
| `x86_64-unknown-linux-musl` | `scripture` (static; CI/containers) |
| `x86_64-pc-windows-msvc` | `scripture.exe`, `scripture-desktop.exe` (`.zip`) |

Every release also has `SHA256SUMS` and **build-provenance attestations**
(`actions/attest-build-provenance`). Users verify archives with `gh attestation verify
<file> --repo sghmk12/scripture`. Checksums alone only detect corruption, because
whoever can replace an archive can also replace the sums.

## 3. Channels

| Channel | Milestone | Notes |
|---------|-----------|-------|
| Release archives + `install.sh` / `install.ps1` | v0.1 | The installer is served from the tag, verifies the checksum, and prints the attestation command |
| `cargo install --git … --locked` | v0.1 | |
| GitHub Action | v0.1 | `version: source` (default) builds from the pinned action tree |
| crates.io | M6 | Crate names reserved before the first public release |
| npm `@scripture-dev/cli` (per-platform optional deps) | M6 | Opt-in; adds a dev-dependency |
| PyPI `scripture-cli` (maturin `bin`) | M6 | Opt-in |
| Homebrew tap | M6 | |
| Minisign-signed `install.sh` | M6 | Public key embedded in the script |

## 4. Versioning and releases

- SemVer, one version for the whole workspace. Before 1.0, minor bumps may break CLI
  flags. The **format version** is independent ([spec format §9](../../scripture/spec-format.md)).
- `CHANGELOG.md` follows Keep a Changelog.
- Process:
  1. A version-bump PR.
  2. Merge, then a maintainer tags `vX.Y.Z`.
  3. `release.yml` builds, attests and publishes the archives and notes.
  4. The floating `v0` action tag moves to the release.
