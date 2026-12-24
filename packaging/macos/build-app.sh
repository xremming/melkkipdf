#!/usr/bin/env bash
# Builds target/MelkkiPDF.app.
#
# The bundle is signed ad hoc, which is enough to run it on the machine that
# built it, and is by default for that machine's architecture. A release sets:
#
#   MACOS_ARCHS              The architectures to build, as Rust names them,
#                            such as "aarch64 x86_64" for a universal binary.
#                            Each needs its target: rustup target add
#                            x86_64-apple-darwin aarch64-apple-darwin.
#
# dmg.sh then signs the bundle for a release, packs it into a disk image and
# notarizes both, on its own so that a release can build without the signing
# certificate anywhere near the code it downloads and runs.
#
# Needs rsvg-convert (brew install librsvg) to render the icon, and downloads
# the embedding model, half a gigabyte, the first time.
set -euo pipefail

APP_ID=io.github.xremming.MelkkiPDF

root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"

# The C in MuPDF and the Rust alike are built for the oldest macOS the bundle
# declares in LSMinimumSystemVersion below, not for the one building it.
export MACOSX_DEPLOYMENT_TARGET=11.0

binaries=()
if [[ -n ${MACOS_ARCHS:-} ]]; then
    for arch in $MACOS_ARCHS; do
        echo "Building the release binary for $arch."
        cargo build --release --bins --target "$arch-apple-darwin"
        binaries+=("target/$arch-apple-darwin/release/melkkipdf")
    done
else
    echo "Building the release binary."
    cargo build --release --bins
    binaries+=(target/release/melkkipdf)
fi
# Runs here, at build time, so it is only ever built for the host.
cargo build --release --example quantize_model

# The model for searching by meaning, shrunk to int8 from the download,
# which fetch-model.sh keeps in data/model.
packaging/common/fetch-model.sh

version=$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[0].version')
app=target/MelkkiPDF.app

echo "Assembling $app."
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/melkkipdf" "${binaries[@]}"
# Where the viewer looks for the model, beside its binary's directory.
target/release/examples/quantize_model data/model "$app/Contents/Resources/model"
# Everything built into the viewer that is not its own, whose licences ask
# for their notices to travel with the binary.
cp LICENSE packaging/common/third-party-licenses.txt "$app/Contents/Resources/"

# iconutil only accepts a directory of PNGs at fixed sizes, not an SVG.
iconset=$(mktemp -d)/MelkkiPDF.iconset
trap 'rm -rf "$(dirname "$iconset")"' EXIT
mkdir "$iconset"
svg=data/icons/hicolor/scalable/apps/$APP_ID.svg
for size in 16 32 128 256 512; do
    rsvg-convert -w "$size" -h "$size" "$svg" -o "$iconset/icon_${size}x${size}.png"
    rsvg-convert -w $((size * 2)) -h $((size * 2)) "$svg" -o "$iconset/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/MelkkiPDF.icns"

# The document types are what DOCUMENT_KINDS in src/lib.rs offers in the open
# dialog; keep them equal. The Alternate rank lists the viewer under Open With
# without taking over as the default for any of them; the user can still choose
# it as the default in Finder. The imported types are the ones macOS has no name
# for, under the names other applications give them.
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>MelkkiPDF</string>
    <key>CFBundleDisplayName</key><string>MelkkiPDF</string>
    <key>CFBundleIdentifier</key><string>$APP_ID</string>
    <key>CFBundleExecutable</key><string>melkkipdf</string>
    <key>CFBundleIconFile</key><string>MelkkiPDF</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
    <key>NSHumanReadableCopyright</key><string>Copyright © 2026 Maximilian Remming. GNU AGPL 3.0 or later.</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>PDF Document</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>com.adobe.pdf</string>
                <string>com.adobe.illustrator.ai-image</string>
            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key><string>XPS Document</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>com.microsoft.xps</string>
            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key><string>E-book</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>org.idpf.epub-container</string>
                <string>org.mobipocket.mobi</string>
                <string>org.fictionbook.fb2</string>
            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key><string>Office Document</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>org.openxmlformats.wordprocessingml.document</string>
                <string>org.openxmlformats.spreadsheetml.sheet</string>
                <string>org.openxmlformats.presentationml.presentation</string>
                <string>com.hancom.hwpx</string>
            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key><string>Web Page</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.html</string>
                <string>public.xhtml</string>
            </array>
        </dict>
        <dict>
            <key>CFBundleTypeName</key><string>Plain Text</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSHandlerRank</key><string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.plain-text</string>
            </array>
        </dict>
    </array>
    <key>UTImportedTypeDeclarations</key>
    <array>
        <dict>
            <key>UTTypeIdentifier</key><string>com.microsoft.xps</string>
            <key>UTTypeDescription</key><string>XPS Document</string>
            <key>UTTypeConformsTo</key><array><string>public.data</string><string>public.composite-content</string></array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key><array><string>xps</string><string>oxps</string></array>
                <key>public.mime-type</key><array><string>application/vnd.ms-xpsdocument</string><string>application/oxps</string></array>
            </dict>
        </dict>
        <dict>
            <key>UTTypeIdentifier</key><string>org.mobipocket.mobi</string>
            <key>UTTypeDescription</key><string>Mobipocket E-book</string>
            <key>UTTypeConformsTo</key><array><string>public.data</string><string>public.composite-content</string></array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key><array><string>mobi</string><string>prc</string></array>
                <key>public.mime-type</key><array><string>application/x-mobipocket-ebook</string></array>
            </dict>
        </dict>
        <dict>
            <key>UTTypeIdentifier</key><string>org.fictionbook.fb2</string>
            <key>UTTypeDescription</key><string>FictionBook E-book</string>
            <key>UTTypeConformsTo</key><array><string>public.xml</string><string>public.composite-content</string></array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key><array><string>fb2</string></array>
                <key>public.mime-type</key><array><string>application/x-fictionbook+xml</string></array>
            </dict>
        </dict>
        <dict>
            <key>UTTypeIdentifier</key><string>com.hancom.hwpx</string>
            <key>UTTypeDescription</key><string>HWPX Document</string>
            <key>UTTypeConformsTo</key><array><string>public.data</string><string>public.composite-content</string></array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key><array><string>hwpx</string></array>
                <key>public.mime-type</key><array><string>application/x-hwpx</string></array>
            </dict>
        </dict>
    </array>
</dict>
</plist>
EOF

# The hardened runtime is what notarization requires; an ad hoc build runs
# under it too, so whatever it would stop shows up before a release does.
echo "Signing the bundle ad hoc."
codesign --force --options runtime --sign - "$app"

echo "Done. Run it with: open $app"
