# App icon

## Source artwork and export

- `icon.svg`: the source artwork. A rounded-corner background with no margin, and the glyph
- `small-glyph.svg`: the glyph for 16px / 32px. No background, with the eyes and the bow tie enlarged

After changing an SVG, run the following from the repository root (`rsvg-convert` comes from `brew install librsvg`).

```sh
cd resources/app-icons
rsvg-convert -w 820 -h 820 --page-width 1024 --page-height 1024 --left 102 --top 102 icon.svg -o mac-source.png
rsvg-convert -w 1024 -h 1024 icon.svg -o windows-source.png
rsvg-convert -h 1024 small-glyph.svg -o small-glyph.png
cd ../..

# icon.icns and Assets.car
swift scripts/macos-icon.swift --generate

# Everything else. Without -o, the macOS images in src-tauri/icons/ are overwritten
T=$(mktemp -d)
pnpm tauri icon "$PWD/resources/app-icons/mac-source.png" -o "$T/mac"
pnpm tauri icon "$PWD/resources/app-icons/windows-source.png" -o "$T/win"
cp "$T"/mac/{32x32,128x128,128x128@2x,icon}.png src-tauri/icons/
cp "$T"/win/{icon.ico,Square*.png,StoreLogo.png} src-tauri/icons/
cp "$T/win/icon.png" static/favicon.png
```

When you change the background color, also match the small-size background color in `scripts/macos-icon.swift`.

# macOS app icon

On macOS, the icon is registered with the `Beckwell` app icon in `Assets.car`.
`CFBundleIconName` in `src-tauri/Info.plist` and the resource mapping in `tauri.conf.json`
refer to `Contents/Resources/Assets.car`. The `.icns` is kept as well, for compatibility.

With only an ICNS registered, a whitish frame appears in the small lists of macOS 27.
We confirmed with NSWorkspace rendering that it does not go away when the transparent corners
are painted with the background color, and that it goes away when the icon is registered as
an asset catalog. It is not the glyph's margin or a frame inside the image file.

Comparing with apps installed locally: Bitdefender CoreSecurity has per-size images in `Assets.car`,
and Claude / ChatGPT have a layered structure in the same file, with the background color / gradient
and the glyph separated. This app adopts the same per-size image registration as Bitdefender.
It does not specify the background color with a separate Info.plist key.

`icon-16.png` / `icon-32.png` are generated images for small sizes at normal resolution.
Their outline uses the alpha of the fixed `small-background-16.png` / `small-background-32.png`.
The background is `#ffc94d`, and the rounded corners and alpha of the outline are kept.
`small-glyph.png` is placed in the center, keeping its aspect ratio, with its long side at 80% of the canvas.
This adjustment secures about 10% margin at both ends of the long side; it does not add a transparent margin outside the background.

A dedicated 16px image is not required; if it is left out, macOS scales down a larger image.
It is kept here to tune how the icon looks at small sizes.

### Small list views and the Dock

Only the normal-resolution `ic04` (16px) / `ic05` (32px) have a reduced outer margin.
Even at the same 32px, the Retina `ic11` (16pt @2x) is a different image.
Retina images and 128px and above have a transparent margin of about 10% on all four sides outside the background.
The original margin of `mac-source.png` is about 10%, so the ratio of background to glyph is used as is.
The sources are fixed, so repeated runs do not accumulate enlargement or quality loss.
However, in macOS 27 NSWorkspace rendering, with either a 10% or a 7% outer margin, the background
outline at 64pt @2x comes out as 104×104px. A temporary app with a different ID gives the same result,
so enlarging the source image does not translate directly into a larger display in the OS. Check the
asset dimensions and the actual rendered dimensions separately.
The asset catalog shows the background full-bleed and leaves a margin around the glyph.
Rendering at 48pt @2x / 64pt @2x / 128pt @1x and @2x is verified by comparing pixels with a comparison
app, built at the same time, that has only the ICNS.
ICNS has no distinction such as Dock-only or Settings-only, so this tuning also applies wherever the
normal-resolution 16px / 32px are used, such as an extremely small Dock.

[Apple's current HIG](https://developer.apple.com/design/human-interface-guidelines/app-icons)
recommends a full-bleed, opaque background with the rounded corners left to the OS mask.
That is guidance for the current design, including Icon Composer; it does not mean every size of an
existing ICNS should be changed to have no margin. This app tunes the small-size glyph margin and the
margin outside the background for the Dock separately.

### Storage format and verification

When PNG is stored in `icp4` / `icp5`, it reads fine in ImageIO but gets garbled colors in
IconServices. The normal-resolution 16px / 32px are stored as ARGB in `ic04` / `ic05`.
The Retina `ic11` / `ic12` and the large sizes can stay PNG.
[An example fix for the same bug](https://github.com/electron-userland/electron-builder-binaries/pull/220).

Run the following from the repository root (requires macOS / Xcode Command Line Tools):

```sh
# Regenerate all sizes from the fixed source images and background masks (no existing output needed). Small sizes: 10% at both ends of the glyph's long side; large sizes: 10% outside.
swift scripts/macos-icon.swift --generate

# Replace only the small sizes from the source images. The large sizes and the leading 1024px are kept.
# Assets.car is generated in sync as well (requires Xcode's actool).
swift scripts/macos-icon.swift --repair

# Generate only Assets.car when the ICNS is already up to date.
swift scripts/macos-icon.swift --catalog

# Verify the ICNS colors and the registration and rendering as an app. Also run in CI.
swift scripts/macos-icon.swift
```

Verification uses `GetIconRefFromIconFamilyPtr` / `PlotIconRefInContext`.
The former is deprecated, but it goes straight through the decoder that causes this color garbling.
Plain PNG extraction or loading with NSImage cannot detect it.
In a sandbox without access to IconServices, nothing can be rendered and verification fails.
On failure, the actual / expected PNGs are saved to a temporary directory (or the `ICON_ARTIFACTS`
environment variable). No need to launch the real app or change system settings.

It also builds a temporary `.app` and gets the icon from NSWorkspace, using the real Info.plist and
resource mapping. Normal display at 16 / 20 / 32pt is compared pixel by pixel with a comparison app that
registers the PNGs directly, and the large sizes at 48 / 64 / 128pt with a version that registers the same ICNS.
This catches not only the color garbling but also the frame coming back because the asset is not registered.

`Assets.car`, like the ICNS, is a generated file kept in the repository.
To generate it, the Retina and large-size PNGs in the ICNS and the small-size source images are expanded into
a temporary `.xcassets` and compiled with `actool`. The ICNS that actool generates along with it is not used.

For 1Password, the order with the large size first is kept.
If you rebuild the ICNS with `pnpm tauri icon` or the like, also update the source images and check the order and this verification.

The generated PNGs and the PNGs in the ICNS state sRGB explicitly. Verification also reads the PNG color
metadata independently and rejects a missing sRGB or contradictory gamma / ICC tags. This prevents
gAMA=2.2 from creeping in through a PNG reload → re-export, as happened in another app. The small-size
background masks use only alpha, so they are not included in the color metadata check.
