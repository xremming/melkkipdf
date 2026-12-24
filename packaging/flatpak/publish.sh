#!/usr/bin/env bash
# Lays out the static site that is published to GitHub Pages around the OSTree
# repo build.sh leaves, signing it on the way. Used by CI and runnable locally
# to preview the exact tree that gets deployed.
#
# Set GPG_KEY_ID (and optionally GPG_HOMEDIR) to sign the repo. Unsigned repos
# work over HTTPS but clients cannot verify the publisher.
set -euo pipefail

APP_ID=io.github.xremming.MelkkiPDF
BRANCH=stable
BASE_URL=${BASE_URL:-https://xremming.github.io/melkkipdf}

root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"

repo=${REPO_DIR:-packaging/flatpak/repo}
site=${SITE_DIR:-packaging/flatpak/site}

if [[ ! -d $repo ]]; then
    echo "There is no $repo; build it with build.sh first." >&2
    exit 1
fi

gpg_args=()
gpg_homedir_args=()
if [[ -n ${GPG_KEY_ID:-} ]]; then
    gpg_args+=(--gpg-sign="$GPG_KEY_ID")
    if [[ -n ${GPG_HOMEDIR:-} ]]; then
        gpg_args+=(--gpg-homedir="$GPG_HOMEDIR")
        gpg_homedir_args+=(--homedir "$GPG_HOMEDIR")
    fi
fi

# Before the static deltas are made, as each carries the signature its commit
# has at the time. The rest that needs signing, the appstream branches and the
# summary, build-update-repo makes and signs itself.
if [[ -n ${GPG_KEY_ID:-} ]]; then
    echo "Signing $repo."
    flatpak build-sign "${gpg_args[@]}" "$repo"
fi

echo "Updating the repo summary."
flatpak build-update-repo --generate-static-deltas --prune \
    "${gpg_args[@]}" "$repo"

echo "Laying out the site in $site."
rm -rf "$site"
mkdir -p "$site"
cp -a "$repo" "$site/repo"
# ostree takes this lock locally; no client ever fetches it, and Pages artifacts
# exclude dotfiles anyway, so drop it rather than depend on that.
rm -f "$site/repo/.lock"
cp "data/icons/hicolor/scalable/apps/$APP_ID.svg" "$site/icon.svg"

# Both ref files carry the public key inline so a user only needs the one URL.
gpg_key_line=""
if [[ -n ${GPG_KEY_ID:-} ]]; then
    key=$(gpg "${gpg_homedir_args[@]}" --export "$GPG_KEY_ID" | base64 -w0)
    gpg_key_line="GPGKey=$key"
fi

cat >"$site/melkkipdf.flatpakrepo" <<EOF
[Flatpak Repo]
Title=MelkkiPDF
Url=$BASE_URL/repo/
Homepage=https://github.com/xremming/melkkipdf
Comment=A fast, minimal PDF viewer for Linux
Description=A fast, minimal PDF viewer for Linux, inspired by SumatraPDF.
Icon=$BASE_URL/icon.svg
$gpg_key_line
EOF

cat >"$site/melkkipdf.flatpakref" <<EOF
[Flatpak Ref]
Name=$APP_ID
Branch=$BRANCH
Url=$BASE_URL/repo/
Title=MelkkiPDF
Homepage=https://github.com/xremming/melkkipdf
Comment=A fast, minimal PDF viewer for Linux
Description=A fast, minimal PDF viewer for Linux, inspired by SumatraPDF.
Icon=$BASE_URL/icon.svg
RuntimeRepo=https://dl.flathub.org/repo/flathub.flatpakrepo
IsRuntime=false
SuggestRemoteName=melkkipdf
$gpg_key_line
EOF

# The landing page is a real HTML file so it can be edited and opened as one;
# only the two values that follow the deployment are filled in here.
sed -e "s|@BASE_URL@|$BASE_URL|g" -e "s|@APP_ID@|$APP_ID|g" \
    packaging/flatpak/index.html >"$site/index.html"

echo "Site ready: $site"
