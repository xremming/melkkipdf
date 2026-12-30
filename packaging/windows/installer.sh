#!/usr/bin/env bash
# Packs target/MelkkiPDF, as build-app.sh leaves it, into
# target/MelkkiPDF-<version>-setup.exe with Inno Setup.
#
# Neither the installer nor the viewer is signed, so SmartScreen warns about
# the download.
#
# Runs in Git Bash. Needs Inno Setup 6.3 or later.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"

app=target/MelkkiPDF
if [[ ! -d $app ]]; then
    echo "There is no $app; build it with build-app.sh first." >&2
    exit 1
fi

# Inno Setup does not put itself on the PATH. 42 is Windows' number for the
# 32-bit Program Files, where it installs.
iscc=$(command -v iscc || true)
if [[ -z $iscc ]]; then
    iscc="$(cygpath -u -F 42)/Inno Setup 6/ISCC.exe"
fi
if [[ ! -x $iscc ]]; then
    echo "Inno Setup is not installed; get it from https://jrsoftware.org/isinfo.php." >&2
    exit 1
fi

# jq is a Windows program here, so its line ends in CRLF.
version=$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[0].version' | tr -d '\r')
setup=target/MelkkiPDF-$version-setup.exe

echo "Packing $setup."
rm -f "$setup"
# Git Bash would otherwise take the options for paths, and rewrite them.
MSYS_NO_PATHCONV=1 "$iscc" /Q "/DAppVersion=$version" packaging/windows/melkkipdf.iss

echo "Done: $setup"
