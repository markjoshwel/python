#!/usr/bin/env bash
# builds a release into dist/: the sdist, and wheels for macos (arm64, x86_64), linux
# (x86_64, aarch64; manylinux2014, linked with zig) and windows (x86_64, gnu, with zig).
# it uploads nothing: that's `uv publish dist/*`, by hand, once the wheels are looked at
#
# run it on a mac. it refuses to build when the five versions disagree
set -euo pipefail

cd "$(dirname "$0")"

maturin() {
    uvx --from 'maturin[zig]>=1.7,<2' maturin "$@"
}

# the first `version = "..."` line of a file
version_in() {
    sed -n 's/^[[:space:]]*version = "\(.*\)"[;]*$/\1/p' "$1" | head -n 1
}

# cargo's 2026.12.9-beta.1 is python's 2026.12.9b1
as_python() {
    echo "$1" | sed -e 's/-alpha\./a/' -e 's/-beta\./b/' -e 's/-rc\./rc/'
}

version=$(version_in pyproject.toml)
tag=raiseattention-$(version_in crates/raiseattention/Cargo.toml)
disagree=0
for file in crates/raiseattention/Cargo.toml editors/zed/Cargo.toml editors/zed/extension.toml flake.nix; do
    theirs=$(version_in "$file")
    if [ "$(as_python "$theirs")" != "$version" ]; then
        echo "error: $file says $theirs, pyproject.toml says $version" >&2
        disagree=1
    fi
done
if [ "$disagree" -ne 0 ]; then
    echo "error: bump all five to the same version first (see AGENTS.md), nothing was built" >&2
    exit 1
fi

if [ "$(uname -s)" != "Darwin" ]; then
    echo "error: the macos wheels need a mac to build on, nothing was built" >&2
    exit 1
fi

echo "building RaiseAttention $version into dist/"
rm -rf dist
rustup target add aarch64-apple-darwin x86_64-apple-darwin \
    x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu x86_64-pc-windows-gnu

maturin sdist --out dist
maturin build --release --out dist --target aarch64-apple-darwin
maturin build --release --out dist --target x86_64-apple-darwin
maturin build --release --out dist --zig --target x86_64-unknown-linux-gnu --compatibility manylinux2014
maturin build --release --out dist --zig --target aarch64-unknown-linux-gnu --compatibility manylinux2014
maturin build --release --out dist --zig --target x86_64-pc-windows-gnu

echo
ls -l dist
echo
echo "to publish: uv publish dist/*, then tag $tag"
