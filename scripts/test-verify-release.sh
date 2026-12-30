#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
verify="$root/scripts/verify-release.sh"
timeout_command="$(command -v timeout || command -v gtimeout || true)"
if [ -z "$timeout_command" ]; then
  command -v perl >/dev/null || { echo "test-verify-release: timeout, gtimeout, or perl is necessary" >&2; exit 1; }
  perl_timeout() { perl -e 'alarm shift; exec @ARGV or die "exec: $!"' "$@"; }
  timeout_command=perl_timeout
fi

if ! openssl version 2> /dev/null | grep -q '^OpenSSL 3'; then
  for prefix in /opt/homebrew/opt/openssl@3 /usr/local/opt/openssl@3; do
    if [ -x "$prefix/bin/openssl" ]; then
      PATH="$prefix/bin:$PATH"
      break
    fi
  done
fi
openssl version | grep -q '^OpenSSL 3' || { echo "test-verify-release: OpenSSL 3 is necessary" >&2; exit 1; }

version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$root/Cargo.toml")"
tag="v$version"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

release="$work/release"
mkdir "$release"
targets="aarch64-apple-darwin x86_64-apple-darwin x86_64-unknown-linux-musl aarch64-unknown-linux-musl x86_64-pc-windows-msvc"
for binary in pi-rust-ext pi-rust-ext-extra; do
  for target in $targets; do
    case "$target" in
      *-windows-*) name="$binary-$target.zip" ;;
      *) name="$binary-$target.tar.gz" ;;
    esac
    printf 'placeholder archive for %s\n' "$binary-$target" > "$release/$name"
  done
done
# One external extension next to the extensions of this workspace. No submodule is necessary.
external="pi-ext-outside-x86_64-unknown-linux-musl.tar.gz"
jq '.extensions |= map(select(.external | not)) + [{name: "outside", displayName: "Outside",
  description: "An external extension", external: true, binary: "pi-ext-outside",
  author: {name: "Acme", handle: "acme"}, website: "https://acme.dev",
  platforms: ["x86_64-unknown-linux-musl"]}]' "$root/marketplace.json" > "$work/marketplace.json"
jq -n '[{name: "outside", binary: "pi-ext-outside", args: [], package: "outside", version: "2.3.4",
  repository: "https://github.com/acme/outside", commit: ("0123456789" * 4),
  platforms: ["x86_64-unknown-linux-musl"]}]' > "$work/external.json"

artifact="$work/artifacts/external-outside-x86_64-unknown-linux-musl"
mkdir -p "$artifact"
printf 'placeholder archive for pi-ext-outside\n' > "$artifact/$external"
printf 'replaced\n' > "$artifact/pi-rust-ext-x86_64-apple-darwin.tar.gz"
bash "$root/scripts/collect-external.sh" "$work/external.json" "$work/artifacts" "$release"
if grep -q replaced "$release/pi-rust-ext-x86_64-apple-darwin.tar.gz"; then
  echo "test-verify-release: an external artifact replaced a shared archive" >&2
  exit 1
fi
(cd "$release" && shasum -a 256 -- *.tar.gz *.zip > SHA256SUMS)

(cd "$root" && "$timeout_command" 300 cargo run --quiet --offline --locked -p marketplace-index -- \
  "$work/marketplace.json" "$work/external.json" "$tag" "$release" "$release/index.json")
# The publish job downloads only the archives, index.json, and index.json.sig.
rm "$release/SHA256SUMS"

openssl genpkey -algorithm ed25519 -out "$work/key.pem" 2> /dev/null
public_key="$(openssl pkey -in "$work/key.pem" -pubout -outform DER | tail -c 32 | openssl base64 -A)"

sign() {
  openssl pkeyutl -sign -rawin -inkey "$work/key.pem" -in "$1/index.json" | openssl base64 -A > "$1/index.json.sig"
}
sign "$release"

failures=0
fresh() {
  local dir
  dir="$(mktemp -d "$work/case.XXXXXX")"
  cp "$release"/* "$dir"
  echo "$dir"
}
edit_index() {
  jq "$2" "$1/index.json" > "$1/index.tmp"
  mv "$1/index.tmp" "$1/index.json"
}
expect_pass() {
  local label="$1"
  shift
  if out="$("$timeout_command" 60 bash "$verify" "$@" 2>&1)"; then
    echo "pass: $label"
  else
    echo "FAIL: $label: expected success" >&2
    echo "$out" >&2
    failures=$((failures + 1))
  fi
}
expect_fail() {
  local label="$1" message="$2"
  shift 2
  if out="$("$timeout_command" 60 bash "$verify" "$@" 2>&1)"; then
    echo "FAIL: $label: expected rejection" >&2
    failures=$((failures + 1))
  elif ! grep -qF -- "$message" <<< "$out"; then
    echo "FAIL: $label: expected \"$message\"" >&2
    echo "$out" >&2
    failures=$((failures + 1))
  else
    echo "pass: $label"
  fi
}

expect_pass "valid release with an external binary" --public-key "$public_key" "$tag" "$release"
expect_fail "default key rejects throwaway signature" "signature is not valid" "$tag" "$release"

dir="$(fresh)"
edit_index "$dir" '.binaries |= {"pi-rust-ext"} | .extensions |= map(select(.source == null) | .binary = "pi-rust-ext")'
rm "$dir"/pi-rust-ext-extra-* "$dir/$external"
sign "$dir"
expect_pass "legacy single-binary release" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
edit_index "$dir" '.binaries["../pi-rust-ext-extra"] = .binaries["pi-rust-ext-extra"]'
sign "$dir"
expect_fail "unsafe binary name" "invalid binary name" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
edit_index "$dir" 'del(.extensions[] | select(.name == "outside"))'
sign "$dir"
expect_fail "external binary without an extension" "invalid binary name" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
edit_index "$dir" '(.extensions[] | select(.name == "outside")).source.commit = "main"'
sign "$dir"
expect_fail "external source without a commit" "invalid source" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
edit_index "$dir" '(.extensions[] | select(.name == "outside")).platforms += ["aarch64-apple-darwin"]'
sign "$dir"
expect_fail "missing external target" "pi-ext-outside: index does not list 2 targets" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
printf 'other archive for pi-ext-outside!!!!!!\n' > "$dir/$external"
expect_fail "changed external archive" "$external: SHA-256" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
edit_index "$dir" 'del(.binaries["pi-rust-ext-extra"])'
sign "$dir"
expect_fail "dangling extension binary" "extension references a missing" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
edit_index "$dir" 'del(.binaries["pi-rust-ext-extra"]["x86_64-unknown-linux-musl"])'
sign "$dir"
expect_fail "missing secondary target" "pi-rust-ext-extra: index does not list 5 targets" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
edit_index "$dir" '.minPiVersion = "1.2.3-rc.1"'
sign "$dir"
expect_pass "prerelease minPiVersion" --public-key "$public_key" "$tag" "$dir"

protocol_cases=('del(.protocolVersion)' '.protocolVersion = 0' '.protocolVersion = 2' '.protocolVersion = "1"')
for filter in "${protocol_cases[@]}"; do
  dir="$(fresh)"
  edit_index "$dir" "$filter"
  sign "$dir"
  expect_fail "protocolVersion: $filter" "protocolVersion is not the number 1" --public-key "$public_key" "$tag" "$dir"
done

min_pi_cases=(
  'del(.minPiVersion)'
  '.minPiVersion = null'
  '.minPiVersion = ""'
  '.minPiVersion = "1.2"'
  '.minPiVersion = 123'
  '.minPiVersion = "01.2.3"'
  '.minPiVersion = "1.2.3-01"'
  '.minPiVersion = "1.2.3+build"'
  '.minPiVersion = "1.2.3\n"'
  '.minPiVersion = "1.2.3\u0000"'
)
for filter in "${min_pi_cases[@]}"; do
  dir="$(fresh)"
  edit_index "$dir" "$filter"
  sign "$dir"
  expect_fail "minPiVersion: $filter" "minPiVersion is not a SemVer string" --public-key "$public_key" "$tag" "$dir"
done

dir="$(fresh)"
edit_index "$dir" '.minPiVersion = "9.9.9"'
expect_fail "index edited after signing" "signature is not valid" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
head -c 64 /dev/zero | openssl base64 -A > "$dir/index.json.sig"
expect_fail "replaced signature" "signature is not valid" --public-key "$public_key" "$tag" "$dir"

first="pi-rust-ext-aarch64-apple-darwin.tar.gz"
dir="$(fresh)"
printf 'placeholder archive for pi-rust-ext-aarch64-apple-darwiX\n' > "$dir/$first"
expect_fail "archive content changed" "$first: SHA-256" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
edit_index "$dir" '.binaries["pi-rust-ext"]["aarch64-apple-darwin"].sha256 = ("0" * 64)'
sign "$dir"
expect_fail "re-signed wrong checksum" "$first: SHA-256" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
edit_index "$dir" '.binaries["pi-rust-ext"]["aarch64-apple-darwin"].size += 1'
sign "$dir"
expect_fail "re-signed wrong size" "$first: size" --public-key "$public_key" "$tag" "$dir"

extra="pi-rust-ext-extra-x86_64-pc-windows-msvc.zip"
dir="$(fresh)"
rm "$dir/$extra"
expect_fail "missing secondary archive" "missing archive: $extra" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
cp "$dir/pi-rust-ext-x86_64-pc-windows-msvc.zip" "$dir/$extra"
expect_fail "swapped secondary archive" "$extra: SHA-256" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
edit_index "$dir" '.binaries["pi-rust-ext-extra"]["x86_64-pc-windows-msvc"].url = .binaries["pi-rust-ext"]["x86_64-pc-windows-msvc"].url'
sign "$dir"
expect_fail "wrong secondary URL" "$extra: unexpected URL" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
edit_index "$dir" '.binaries["pi-rust-ext-extra"]["x86_64-pc-windows-msvc"].size += 1'
sign "$dir"
expect_fail "wrong secondary size" "$extra: size" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
rm "$dir/index.json.sig"
expect_fail "missing signature" "missing index.json.sig" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
printf 'unsigned\n' > "$dir/pi-ext-planted-x86_64-unknown-linux-musl.tar.gz"
expect_fail "unlisted archive" "unlisted file: pi-ext-planted-x86_64-unknown-linux-musl.tar.gz" \
  --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
printf 'unsigned\n' > "$dir/.planted.zip"
expect_fail "unlisted hidden file" "unlisted file: .planted.zip" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
mkdir "$dir/nested"
expect_fail "unlisted directory" "unlisted file: nested" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
rm "$dir/index.json"
expect_fail "missing index" "missing index.json" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
printf 'unsigned\n' > "$dir/pi-rust-ext x86_64-unknown-linux-musl.tar.gz"
expect_fail "unlisted file with a space" "unlisted file: pi-rust-ext x86_64-unknown-linux-musl.tar.gz" \
  --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
mv "$dir/$external" "$work/outside-copy"
ln -s "$work/outside-copy" "$dir/$external"
expect_fail "symlinked archive" "not a regular file: $external" --public-key "$public_key" "$tag" "$dir"

dir="$(fresh)"
mv "$dir/index.json" "$work/index-copy.json"
ln -s "$work/index-copy.json" "$dir/index.json"
expect_fail "symlinked index" "not a regular file: index.json" --public-key "$public_key" "$tag" "$dir"

dir="$work/release with space"
mkdir "$dir"
cp "$release"/* "$dir"
expect_pass "release directory with a space" --public-key "$public_key" "$tag" "$dir"

if [ "$failures" -ne 0 ]; then
  echo "test-verify-release: $failures case(s) failed" >&2
  exit 1
fi
echo "test-verify-release: all cases passed"
