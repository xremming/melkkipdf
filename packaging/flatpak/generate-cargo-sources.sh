#!/usr/bin/env bash
# Regenerates packaging/flatpak/cargo-sources.json from Cargo.lock.
#
# The flatpak build has no network access, so every crate has to be declared as
# a source in the manifest. Run this after any change to Cargo.lock and commit
# the result. `mise run flatpak:sources` does so only when the lock file is
# newer than the list.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"

# The generator is pinned to a commit, so the same Cargo.lock always gives the
# same sources and a change upstream cannot slip into the build unreviewed.
# Bump it deliberately, and check the regenerated file's diff when you do.
generator_commit=41c20aa10819cdb2a4f3ca171758a96d1955c018
generator_hash=0a2db6be87d75910facef28ab46d4d6460802e8419ab850d0caa6a364d26b380
generator_url=https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/$generator_commit/cargo/flatpak-cargo-generator.py
cache=${XDG_CACHE_HOME:-$HOME/.cache}/melkkipdf-packaging
# Named after the commit, so bumping the pin fetches the new version.
generator=$cache/flatpak-cargo-generator-$generator_commit.py

# Checked even when it is already here, and moved into place only once it is
# whole, so a download cut short is fetched again rather than run.
mkdir -p "$cache"
if ! echo "$generator_hash  $generator" | shasum -a 256 --check --status 2>/dev/null; then
    echo "Fetching flatpak-cargo-generator.py at $generator_commit."
    curl -sSfL -o "$generator.part" "$generator_url"
    echo "$generator_hash  $generator.part" | shasum -a 256 --check --status || {
        echo "flatpak-cargo-generator.py did not match its hash; the download is kept as $generator.part." >&2
        exit 1
    }
    mv "$generator.part" "$generator"
fi

# uv brings the generator's two dependencies along, and a Python if there is
# none, without a virtualenv to keep. They are pinned like the generator: the
# date holds back what they in turn depend on, as uv then takes nothing
# uploaded to PyPI after it. Move it along with the versions.
echo "Generating packaging/flatpak/cargo-sources.json."
uv run --quiet --no-project --exclude-newer 2026-12-01T00:00:00Z \
    --with aiohttp==3.14.5 --with tomlkit==0.15.3 \
    "$generator" Cargo.lock -o packaging/flatpak/cargo-sources.json

echo "Done. Remember to commit packaging/flatpak/cargo-sources.json."
