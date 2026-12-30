#!/usr/bin/env bash
# Builds target/MelkkiPDF, the directory the installer installs: the viewer
# and everything it needs beside it. It runs from there as it is, too.
#
# Runs in Git Bash, on 64-bit Windows. Needs Visual Studio 2022 or its Build
# Tools with the C++ workload, which MuPDF is built with, and LLVM, whose
# libclang its bindings are generated with. Downloads the embedding model,
# half a gigabyte, the first time.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"

echo "Building the release binary."
cargo build --release --bins --example quantize_model

# The model for searching by meaning, shrunk to int8 from the download,
# which fetch-model.sh keeps in data/model.
packaging/common/fetch-model.sh

app=target/MelkkiPDF

echo "Assembling $app."
rm -rf "$app"
mkdir -p "$app"
cp target/release/melkkipdf.exe "$app/"
# Where the viewer looks for the model, beside its binary.
target/release/examples/quantize_model data/model "$app/model"
# Everything built into the viewer that is not its own, whose licences ask
# for their notices to travel with the binary.
cp LICENSE packaging/common/third-party-licenses.txt "$app/"

# The C++ runtime, which Windows does not come with. MuPDF's projects link it
# dynamically, so the Rust does as well, and Microsoft lets a program carry
# its own copy, which spares the reader a second installer that asks for an
# administrator. 42 is Windows' number for the 32-bit Program Files.
vswhere="$(cygpath -u -F 42)/Microsoft Visual Studio/Installer/vswhere.exe"
for dll in msvcp140.dll vcruntime140.dll vcruntime140_1.dll; do
    # vswhere is a Windows program, so its lines end in CRLF.
    found=$("$vswhere" -latest -products '*' \
        -find "VC\\Redist\\MSVC\\*\\x64\\Microsoft.VC*.CRT\\$dll" \
        | tr -d '\r' | sort -V | tail -n 1)
    if [[ -z $found ]]; then
        echo "Visual Studio has no $dll to ship; install its C++ workload." >&2
        exit 1
    fi
    cp "$(cygpath -u "$found")" "$app/"
done

echo "Done. Run it with: $app/melkkipdf.exe"
