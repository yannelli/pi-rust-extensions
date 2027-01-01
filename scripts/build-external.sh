#!/usr/bin/env bash
# Builds one external extension and packs the archive that pi downloads.
# <external.json> is the output of `cargo xtask external`. With ZIG=true, builds with cargo-zigbuild.
set -euo pipefail

if [ $# -ne 4 ]; then
  echo "usage: scripts/build-external.sh <external.json> <name> <target> <out-dir>" >&2
  exit 2
fi
catalog="$1" name="$2" target="$3" out="$4"

field() {
  jq -er --arg name "$name" --arg field "$1" '.[] | select(.name == $name) | .[$field]' "$catalog" | tr -d '\r'
}
binary="$(field binary)"
package="$(field package)"
root="$(cd "$(dirname "$0")/.." && pwd)"
source="$root/external/$name"
mkdir -p "$out"
out="$(cd "$out" && pwd)"

build=(build)
[ "${ZIG:-}" != true ] || build=(zigbuild)
target_dir="$root/target/external"
cd "$root"
cargo "${build[@]}" --release --locked --manifest-path "external/$name/Cargo.toml" --package "$package" \
  --bin "$binary" --target "$target" --target-dir "$target_dir"

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
shopt -s nullglob nocaseglob
for file in "$source"/{license,licence,copying,notice,readme,third-party-licenses}*; do
  [ ! -f "$file" ] || cp "$file" "$stage/"
done
case "$target" in
  *-windows-*)
    cp "$target_dir/$target/release/$binary.exe" "$stage/"
    (cd "$stage" && 7z a -tzip -bso0 "$out/$binary-$target.zip" *)
    ;;
  *)
    cp "$target_dir/$target/release/$binary" "$stage/"
    chmod 755 "$stage/$binary"
    (cd "$stage" && tar -czf "$out/$binary-$target.tar.gz" *)
    ;;
esac
