#!/bin/sh
# Installs the `scripture` CLI (and, where available, `scripture-desktop`) from a GitHub
# release. Usage:
#   curl -fsSL https://raw.githubusercontent.com/sghmk12/scripture/main/install.sh | sh -s -- [--version X.Y.Z] [--dir DIR]
# Verifies the SHA-256 checksum. For provenance, also run:
#   gh attestation verify <archive> --repo sghmk12/scripture
set -eu

repo="sghmk12/scripture"
version=""
dir="${SCRIPTURE_INSTALL_DIR:-$HOME/.local/bin}"
while [ $# -gt 0 ]; do
  case "$1" in
    --version) version="$2"; shift 2 ;;
    --dir) dir="$2"; shift 2 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

os=$(uname -s); arch=$(uname -m)
case "$os-$arch" in
  Linux-x86_64) target=x86_64-unknown-linux-gnu ;;
  Linux-aarch64|Linux-arm64) target=aarch64-unknown-linux-gnu ;;
  Darwin-arm64) target=aarch64-apple-darwin ;;
  Darwin-x86_64) target=x86_64-apple-darwin ;;
  *) echo "unsupported platform $os-$arch; build from source: cargo install --git https://github.com/$repo scripture-cli --locked" >&2; exit 1 ;;
esac

if [ -z "$version" ]; then
  version=$(curl -fsSL "https://api.github.com/repos/$repo/releases/latest" | sed -n 's/.*"tag_name": *"v\{0,1\}\([^"]*\)".*/\1/p' | head -1)
  [ -n "$version" ] || { echo "could not determine the latest version; pass --version" >&2; exit 1; }
fi
version=${version#v}

name="scripture-v$version-$target"
url="https://github.com/$repo/releases/download/v$version"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
echo "Downloading $name…"
curl -fsSL -o "$tmp/$name.tar.gz" "$url/$name.tar.gz"
curl -fsSL -o "$tmp/SHA256SUMS" "$url/SHA256SUMS"
expected=$(grep " $name.tar.gz\$" "$tmp/SHA256SUMS" | cut -d' ' -f1)
[ -n "$expected" ] || { echo "no checksum for $name.tar.gz" >&2; exit 1; }
if command -v sha256sum >/dev/null; then actual=$(sha256sum "$tmp/$name.tar.gz" | cut -d' ' -f1); else actual=$(shasum -a 256 "$tmp/$name.tar.gz" | cut -d' ' -f1); fi
[ "$expected" = "$actual" ] || { echo "checksum mismatch for $name.tar.gz" >&2; exit 1; }
tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
mkdir -p "$dir"
for bin in scripture scripture-desktop; do
  if [ -f "$tmp/$name/$bin" ]; then install -m 0755 "$tmp/$name/$bin" "$dir/$bin"; echo "installed $dir/$bin"; fi
done
case ":$PATH:" in *":$dir:"*) ;; *) echo "note: add $dir to your PATH" ;; esac
"$dir/scripture" --version
