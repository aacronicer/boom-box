#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Builds the website (GitHub Pages) into one folder: the page, the fonts the app
# bundles (needs `bun install` first), the README screenshots and the app icons.
# The download links point at the newest *published* release, so a version that
# is still a draft never shows up as broken links.
#
#   site/build.sh [out-dir]                          (default: _site)
#   BOOMBOX_SITE_VERSION=0.10.2 site/build.sh        (offline: skip the GitHub lookup)
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-_site}

version=${BOOMBOX_SITE_VERSION:-}
if [ -z "$version" ]; then
    auth=()
    [ -n "${GH_TOKEN:-}" ] && auth=(-H "Authorization: Bearer $GH_TOKEN")
    tag=$(curl -fsSL "${auth[@]}" -H "User-Agent: boom-box-site" \
        "https://api.github.com/repos/aacronicer/boom-box/releases?per_page=1" |
        tr ',' '\n' | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
    [ -n "$tag" ] || { echo "no published release found" >&2; exit 1; }
    version=${tag#v}
fi

fonts=apps/web/node_modules/@fontsource
[ -d "$fonts" ] || { echo "run 'bun install' first: the site uses the app's bundled fonts" >&2; exit 1; }

rm -rf "$out"
mkdir -p "$out/fonts" "$out/images"
sed "s/{{VERSION}}/$version/g" site/index.html >"$out/index.html"
cp site/style.css site/main.js "$out/"
cp "$fonts/barlow-condensed/files/barlow-condensed-latin-600-normal.woff2" \
   "$fonts/barlow-condensed/files/barlow-condensed-latin-700-normal.woff2" \
   "$fonts/barlow-condensed/files/barlow-condensed-latin-700-italic.woff2" \
   "$fonts/jetbrains-mono/files/jetbrains-mono-latin-400-normal.woff2" \
   "$fonts/permanent-marker/files/permanent-marker-latin-400-normal.woff2" "$out/fonts/"
cp docs/images/boombox-desktop.png docs/images/boombox-phone.png "$out/images/"
cp apps/web/public/icon.svg apps/web/public/apple-touch-icon.png "$out/"
# Served as-is, not through Jekyll.
touch "$out/.nojekyll"

if grep -q '{{' "$out/index.html"; then
    echo "unfilled placeholder in index.html" >&2
    exit 1
fi
echo "built $out for v$version"
