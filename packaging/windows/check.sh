#!/usr/bin/env bash
# Checks target/MelkkiPDF-<version>-setup.exe by using it: installs it for the
# current user into a temporary directory, checks that the version, the model,
# the licences and the C++ runtime are there, that PDFs can be opened with the
# viewer and that it starts, then uninstalls it and checks nothing is left.
# Run after installer.sh, locally or in CI.
#
# Runs in Git Bash. Refuses when MelkkiPDF is already installed, as the
# installer would take that for the version to upgrade.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"

# Git Bash would otherwise take the options of the installer and of reg for
# paths, and rewrite them.
export MSYS_NO_PATHCONV=1

# jq is a Windows program here, so its line ends in CRLF.
version=$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[0].version' | tr -d '\r')
setup=target/MelkkiPDF-$version-setup.exe
if [[ ! -f $setup ]]; then
    echo "There is no $setup; build it with installer.sh first." >&2
    exit 1
fi

uninstall_key='Software\Microsoft\Windows\CurrentVersion\Uninstall\io.github.xremming.MelkkiPDF_is1'
open_key='Software\Classes\MelkkiPDF.pdf\shell\open\command'
for hive in HKCU HKLM; do
    if reg query "$hive\\$uninstall_key" > /dev/null 2>&1; then
        echo "MelkkiPDF is already installed; uninstall it first." >&2
        exit 1
    fi
done

scratch=$(mktemp -d)
app=$scratch/MelkkiPDF
silent=(/VERYSILENT /SUPPRESSMSGBOXES /NORESTART)

# Also on the way out of a failed check, so it can be run again.
cleanup() {
    if [[ -f $app/unins000.exe ]]; then
        "$app/unins000.exe" "${silent[@]}" || true
    fi
    rm -rf "$scratch" || true
}
trap cleanup EXIT

echo "Installing $setup."
if ! "$setup" "${silent[@]}" /CURRENTUSER "/DIR=$(cygpath -w "$app")" \
    "/LOG=$(cygpath -w "$scratch/install.log")"; then
    echo "The installer failed. Its log:" >&2
    cat "$scratch/install.log" >&2 || true
    exit 1
fi

echo "Checking version $version is installed."
installed=$(reg query "HKCU\\$uninstall_key" /v DisplayVersion | tr -d '\r' \
    | awk '$1 == "DisplayVersion" { print $3 }')
if [[ $installed != "$version" ]]; then
    echo "Windows lists the viewer at version ${installed:-none}, but Cargo.toml says $version." >&2
    exit 1
fi

# An installation missing any of these would still open, but could not search
# by meaning or would be distributed without the notices its licences ask for.
echo "Checking the model and the licences ship with the viewer."
for file in model/config.json model/tokenizer.json model/model.safetensors \
    LICENSE third-party-licenses.txt; do
    if [[ ! -s $app/$file ]]; then
        echo "The viewer ships without $file." >&2
        exit 1
    fi
done

# The machine building it has the C++ runtime installed, so a missing DLL
# would only show on one that has not. The names of the DLLs a binary loads
# are in it as plain text.
echo "Checking the C++ runtime ships with the viewer."
runtime=$(grep -a -o -i -E '(msvcp|vcruntime|concrt|vccorlib|vcomp)[0-9]+(_[0-9a-z_]+)?\.dll' \
    "$app/melkkipdf.exe" | tr '[:upper:]' '[:lower:]' | sort -u)
if [[ -z $runtime ]]; then
    echo "The viewer names no C++ runtime, though MuPDF links it." >&2
    exit 1
fi
for dll in $runtime; do
    if [[ ! -s $app/$dll ]]; then
        echo "The viewer needs $dll but ships without it." >&2
        exit 1
    fi
done

echo "Checking PDFs can be opened with the viewer."
command=$(reg query "HKCU\\$open_key" /ve)
if [[ $command != *'melkkipdf.exe" "%1"'* ]]; then
    echo "The viewer is not registered to open PDFs." >&2
    exit 1
fi

# With the software renderer, as a CI runner has no graphics card. Still
# running when the time is up, which timeout reports as 124, means it started.
echo "Checking the viewer starts."
status=0
SLINT_BACKEND=winit-software timeout --kill-after=5 10 "$app/melkkipdf.exe" || status=$?
if (( status != 124 )); then
    echo "The viewer exited with status $status instead of opening its window." >&2
    exit 1
fi

# The uninstaller carries on from a copy of itself, which may outlive it.
echo "Checking the viewer uninstalls."
"$app/unins000.exe" "${silent[@]}"
for (( waited = 0; waited < 30; waited++ )); do
    [[ -d $app ]] || break
    sleep 1
done
if [[ -d $app ]]; then
    echo "Uninstalling left these behind:" >&2
    ls -R "$app" >&2
    exit 1
fi
for key in "$uninstall_key" "$open_key"; do
    if reg query "HKCU\\$key" > /dev/null 2>&1; then
        echo "Uninstalling left $key in the registry." >&2
        exit 1
    fi
done

echo "The installer checks out."
