#!/bin/sh
# Spike T0: builds, signs and "publishes" one release to the local mock of the GitHub Releases API.
#   release/release.sh <version> <helper-version> [gui-binary]
# Without a GUI binary, the t0-app command-line stand-in is the GUI.
# Serve the mock with: python3 -m http.server -d build/mock 8765
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
version=$1 hv=$2 gui=${3:-}
keys=$here/build/keys
export PATH=$HOME/.cargo/bin:$PATH
[ -f "$keys/spike.pub" ] || cargo run -q --manifest-path "$here/Cargo.toml" -p t0-install --bin t0-release -- keygen "$keys"
export T0_VERSION=$version T0_HELPER_VERSION=$hv T0_PUBLIC_KEY=$(cat "$keys/spike.pub") T0_BUILD_HASH=h$hv
T0_GUIS=${T0_GUIS:-} "$here/build/build.sh"
podman run --rm -v "$here:/src:Z" -v "$here/build/cargo-registry:/opt/cargo/registry:Z" -e T0_VERSION -e T0_API -e T0_PUBLIC_KEY \
  -e CARGO_TARGET_DIR=/src/target/alma8 -w /src localhost/t0-build:alma8 cargo build -q --release -p t0-install --bin t0-app
t=$here/target/alma8
out=$here/build/out/$version
cargo run -q --release --manifest-path "$here/Cargo.toml" -p t0-install --bin t0-release -- pack "$keys/spike.key" "$out" "$version" "$hv" \
  "${gui:-$t/release/t0-app}" "$t/release/input-configurator-service" "$t/x86_64-unknown-linux-musl/release/input-configurator-helper" \
  "$here/release/70-input-configurator.rules" "$here/release/input-configurator.svg"
cargo run -q --release --manifest-path "$here/Cargo.toml" -p t0-install --bin t0-release -- publish "$here/build/mock" "$out" "$version" "Spike release $version."
