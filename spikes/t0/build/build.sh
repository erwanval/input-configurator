#!/bin/sh
# Builds the spike's release binaries: service and GUIs on the old glibc baseline (in podman),
# the helper as a static musl binary. Version and key come from the environment:
#   T0_VERSION=0.2.0 T0_HELPER_VERSION=1 T0_PUBLIC_KEY=<base64> ./build/build.sh
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
img=localhost/t0-build:alma8
podman image exists $img || podman build -t $img "$here/build"
mkdir -p "$here/build/cargo-registry"
run() {
  podman run --rm -v "$here:/src:Z" -v "$here/build/cargo-registry:/opt/cargo/registry:Z" \
    -e T0_VERSION -e T0_API -e T0_BROKEN -e T0_HELPER_VERSION -e T0_BUILD_HASH -e T0_PUBLIC_KEY -e CARGO_TARGET_DIR=/src/target/alma8 \
    -w "/src/$1" $img sh -c "$2"
}
run . "cargo build --release -p t0-service && cargo build --release -p t0-helper --target x86_64-unknown-linux-musl"
for gui in ${T0_GUIS:-}; do run "$gui" "CARGO_TARGET_DIR=/src/target/alma8-$gui cargo build --release"; done
