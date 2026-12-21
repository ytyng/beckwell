# License texts for the bundled RobotoMono Nerd Font Mono (Nerd Fonts 3.3.0)

`static/fonts/RobotoMonoNerdFontMono-*.ttf` are Roboto Mono patched by Nerd Fonts 3.3.0
(the version is in the fonts' name table: `Version 3.000;Nerd Fonts 3.3.0`). The patched
font is Roboto Mono (Apache-2.0, `static/fonts/LICENSE.txt`, identical to
`patched-fonts/RobotoMono/Regular/LICENSE.txt` at the v3.3.0 tag) plus the Nerd Fonts glyph
sets, each under the license of its source. The glyph sets and their licenses are listed in
`license-audit.md` of nerd-fonts at v3.3.0. The files here are copied unchanged from:

| File | Source |
| --- | --- |
| `LICENSE` | https://github.com/ryanoasis/nerd-fonts/blob/v3.3.0/LICENSE |
| `glyphs/codicons.txt` | https://github.com/ryanoasis/nerd-fonts/blob/v3.3.0/src/glyphs/codicons/LICENSE.txt |
| `glyphs/devicons.txt` | https://github.com/devicons/devicon/blob/v2.16.0/LICENSE (nerd-fonts ships Devicons 2.16.0 without a license file) |
| `glyphs/font-awesome.txt` | https://github.com/ryanoasis/nerd-fonts/blob/v3.3.0/src/glyphs/font-awesome/LICENSE.txt |
| `glyphs/font-awesome-extension.txt` | https://github.com/AndreLZGava/font-awesome-extension/blob/09d80249058ee8018a45da30add4339289dbb466/LICENCE |
| `glyphs/font-logos.txt` | https://github.com/Lukas-W/font-logos/blob/0b10f1ca42d323f27d0e41f2f38c695ff28f0eae/LICENSE |
| `glyphs/iec-power-symbols.txt` | https://github.com/jloughry/Unicode/blob/d50497815991a1e44563a99b8fbd52913bb33d46/LICENSE.txt |
| `glyphs/material-design-icons.txt` | https://github.com/ryanoasis/nerd-fonts/blob/v3.3.0/src/glyphs/materialdesign/LICENSE |
| `glyphs/octicons.txt` | https://github.com/ryanoasis/nerd-fonts/blob/v3.3.0/src/glyphs/octicons/LICENSE |
| `glyphs/pomicons.txt` | https://github.com/ryanoasis/nerd-fonts/blob/v3.3.0/src/glyphs/pomicons/LICENSE |
| `glyphs/seti-ui.txt` | https://github.com/jesseweed/seti-ui/blob/90214c965568022329405fc94d135a7419e544e2/LICENSE.md (the last commit that changed `LICENSE.md`; same text at master 2d6c5e68b4ded73c92dac291845ee44e1182d511) |
| `glyphs/powerline-extra-symbols.txt` | https://github.com/ryanoasis/nerd-fonts/blob/v3.3.0/src/glyphs/powerline-extra/LICENSE |
| `glyphs/powerline-symbols.txt` | https://github.com/ryanoasis/nerd-fonts/blob/v3.3.0/src/glyphs/powerline-symbols/LICENSE.txt |
| `glyphs/weather-icons.txt` | https://github.com/ryanoasis/nerd-fonts/blob/v3.3.0/src/glyphs/weather-icons/OFL.txt |

The Seti-UI glyphs (U+E5FA-U+E6B7) are taken from Seti-UI (MIT), so its copyright notice is
listed separately (`glyphs/seti-ui.txt`); Nerd Fonts' own glyphs are covered by `LICENSE`.
If the fonts are replaced with another Nerd Fonts version, take these files again from that
version and rename the directory (scripts/generate-third-party-notices.sh checks the version).
