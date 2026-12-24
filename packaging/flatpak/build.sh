#!/usr/bin/env bash
# Builds the flatpak into an OSTree repo, unsigned. publish.sh then signs it
# and lays out the site around it, on its own so that a release can build
# without the signing key anywhere near the code it downloads and runs.
set -euo pipefail

APP_ID=io.github.xremming.MelkkiPDF
BRANCH=stable

root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"

repo=${REPO_DIR:-packaging/flatpak/repo}

# Distributions increasingly ship flatpak-builder only as a flatpak.
if command -v flatpak-builder >/dev/null; then
    builder=(flatpak-builder)
else
    builder=(flatpak run org.flatpak.Builder)
fi

echo "Building $APP_ID."
"${builder[@]}" --force-clean --disable-rofiles-fuse \
    --repo="$repo" --default-branch="$BRANCH" \
    packaging/flatpak/build-dir "packaging/flatpak/$APP_ID.yml"

echo "The flatpak is in $repo."
