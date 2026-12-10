#!/bin/sh
# Quick install of Input Configurator (README, Install): downloads the latest release from
# GitHub, checks its signature when minisign is installed, and runs the app's own first run
# (`input-configurator --install`, SPEC §6.3), which asks for the password once.
# With the app already installed, it runs the app's update instead (`--update`).
# Usage: curl -fsSL https://raw.githubusercontent.com/erwanval/input-configurator/main/install.sh | sh
# IC_RELEASES_URL replaces the releases API's URL, as in the app (the VM test uses the mock).
set -eu

repo=erwanval/input-configurator
api=${IC_RELEASES_URL:-https://api.github.com/repos/$repo/releases/latest}
data=${XDG_DATA_HOME:-$HOME/.local/share}/input-configurator

say() { printf '%s\n' "$*"; }
die() { printf 'input-configurator install: %s\n' "$*" >&2; exit 1; }
# The string values of a JSON key, one per line (the releases API's JSON is simple enough).
values() { grep -o "\"$1\"[[:space:]]*:[[:space:]]*\"[^\"]*\"" | sed 's/.*"\([^"]*\)"$/\1/'; }

[ "$(id -u)" != 0 ] || die "run this as yourself, not as root: the app installs for your account"
[ "$(uname -s)" = Linux ] && [ "$(uname -m)" = x86_64 ] || die "releases are for x86_64 Linux only"
for tool in curl tar grep sed; do
  command -v "$tool" >/dev/null || die "$tool is needed"
done

if [ -x "$data/current/input-configurator" ]; then
  say "Input Configurator is already installed: checking for an update."
  exec "$data/current/input-configurator" --update
fi

release=$(curl -fsSL "$api") || die "couldn't read the latest release from $api"
tag=$(printf '%s\n' "$release" | values tag_name | head -n 1)
case $tag in
  v[0-9]*) version=${tag#v} ;;
  *) die "no release found at $api" ;;
esac
archive=input-configurator-$version.tar.gz
url=$(printf '%s\n' "$release" | values browser_download_url | grep "/$archive\$" | head -n 1)
[ -n "$url" ] || die "release $version has no $archive"
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

say "Downloading Input Configurator $version"
curl -fL --progress-bar -o "$dir/$archive" "$url"
curl -fsSL -o "$dir/$archive.minisig" "$url.minisig"

if command -v minisign >/dev/null; then
  # The release key's public half, as committed at that release's tag (ADR 0020).
  key=$(curl -fsSL "https://raw.githubusercontent.com/$repo/$tag/data/release/minisign.pub" |
    grep -v -e '^#' -e '^untrusted comment:' -e '^$' | tail -n 1) || key=
  [ -n "$key" ] || die "couldn't read the release's public key"
  out=$(minisign -V -m "$dir/$archive" -x "$dir/$archive.minisig" -P "$key") ||
    die "the signature check failed: nothing was installed"
  printf '%s\n' "$out" | grep -q "version=$version file=$archive" ||
    die "the signature is for another file or version: nothing was installed"
  say "Signature checked"
else
  say "minisign isn't installed: the download is trusted through HTTPS only (the app checks every update's signature itself)"
fi

tar xzf "$dir/$archive" -C "$dir"
say "Installing: a password prompt opens for the system parts"
"$dir/input-configurator-$version/input-configurator" --install
say "Done: Input Configurator is in the application menu."
