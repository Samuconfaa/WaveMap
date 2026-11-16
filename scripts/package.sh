#!/usr/bin/env bash
# Packages a release build of WaveMap RF into dist/.
#
# Usage: scripts/package.sh <target-triple> <version>
#   e.g. scripts/package.sh aarch64-apple-darwin 0.1.0
#
# Expects `cargo build --release --locked -p wavemap-app --target <target-triple>` to have run.
# Produces dist/wavemap-rf-<version>-<target>.{tar.gz|zip} and a matching .sha256 file.
# The archive holds the executable, the licences, README, CHANGELOG and docs/.
set -euo pipefail

target="${1:?target triple required}"
version="${2:?version required}"
root="$(cd "$(dirname "$0")/.." && pwd)"
name="wavemap-rf-${version}-${target}"
dist="${root}/dist"
stage="${dist}/${name}"

case "$target" in
  *windows*) exe_in="wavemap-app.exe"; exe_out="wavemap-rf.exe"; kind="zip" ;;
  *)         exe_in="wavemap-app";     exe_out="wavemap-rf";     kind="tar.gz" ;;
esac

bin="${root}/target/${target}/release/${exe_in}"
[ -f "$bin" ] || { echo "missing build: $bin" >&2; exit 1; }

rm -rf "$stage"
mkdir -p "$stage"
cp "$bin" "${stage}/${exe_out}"
cp "${root}/LICENSE-MIT" "${root}/LICENSE-APACHE" "${root}/README.md" "${root}/CHANGELOG.md" "$stage/"
cp -R "${root}/docs" "${stage}/docs"
# Finder metadata never belongs in a release.
find "$stage" -name .DS_Store -delete

cd "$dist"
archive="${name}.${kind}"
rm -f "$archive" "${archive}.sha256"
if [ "$kind" = "zip" ]; then
  7z a -tzip -bd "$archive" "$name" >/dev/null
else
  # No AppleDouble (._*) entries from macOS tar.
  COPYFILE_DISABLE=1 tar -czf "$archive" "$name"
fi
rm -rf "$stage"

if command -v sha256sum >/dev/null 2>&1; then
  sha256sum "$archive" > "${archive}.sha256"
else
  shasum -a 256 "$archive" > "${archive}.sha256"
fi
cat "${archive}.sha256"
