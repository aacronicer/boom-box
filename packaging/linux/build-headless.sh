#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Builds the headless core tarball: boomboxd + the web UI, no desktop window.
# For machines without a screen (a Raspberry Pi next to the speakers, a media
# PC): run it as a user service and control it from a phone.
#
#   packaging/linux/build-headless.sh [out-dir]
#
# Output: <out-dir>/boomboxd-<version>-linux-<arch>.tar.gz
set -euo pipefail
cd "$(dirname "$0")/../.."
out=${1:-target/release/bundle/headless}

version=$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2)
arch=$(uname -m)
name="boomboxd-${version}-linux-${arch}"

(cd apps/web && bun run build)
cargo build --release --locked -p boomboxd

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name"
install -m 755 target/release/boomboxd "$stage/$name/boomboxd"
cp -r apps/web/dist "$stage/$name/web"
find "$stage/$name/web" -name '*.map' -delete
install -m 644 LICENSE NOTICE packaging/linux/boomboxd.service "$stage/$name/"
cat > "$stage/$name/README.txt" <<TXT
Boom Box ${version} — headless core (${arch})

Routes each app's audio to the speaker you pick; control it from a phone.
Needs PipeWire >= 0.3.65 with WirePlumber on this machine.

Run it:            ./boomboxd --pair          (prints a QR code for your phone)
As a user service: see boomboxd.service
Options:           ./boomboxd --help

https://github.com/aacronicer/boom-box — Apache-2.0, see LICENSE and NOTICE.
TXT

mkdir -p "$out"
tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
echo "$out/$name.tar.gz"
