# License texts that the packages themselves do not ship

Read by scripts/generate-third-party-notices.sh. Each directory is named `<package>@<version>`,
so upgrading the package makes the script stop until the text is taken again from the new version.
Every directory must have a non-empty `LICENSE*` / `LICENCE*` / `COPYING*` file (`NOTICE*` files are
appended after it).

| Directory | Source |
| --- | --- |
| `@tauri-apps/plugin-opener@2.7.3` | https://github.com/tauri-apps/plugins-workspace/tree/opener-js-v2.7.3/plugins/opener (`LICENSE_MIT`, `LICENSE_APACHE-2.0`) |
| `webview2-com-sys@0.39.1` | `LICENSE.txt` and `NOTICE.txt` of the NuGet package Microsoft.Web.WebView2 1.0.3800.47, the SDK whose `WebView2LoaderStatic.lib` the crate ships (the package's `build/native/x64/WebView2LoaderStatic.lib` has the same sha256 as the crate's `x64/WebView2LoaderStatic.lib`, 89c6b872…8f25d8) |

## `tauri-cli@2.13.1-nsis`: what the Windows NSIS installer embeds (@tauri-apps/cli 2.13.1)

@tauri-apps/cli 2.13.1 contains tauri-bundler 2.11.1. What it puts into the setup.exe was read from
https://github.com/tauri-apps/tauri/tree/tauri-cli-v2.13.1/crates/tauri-bundler/src/bundle/windows/nsis
(`mod.rs`: the NSIS download and `NSIS_PLUGINS`; `installer.nsi` and `includes/`: `SetCompressor /SOLID lzma`
by default, MUI2 with the start menu page and `MUI_RESERVEFILE_LANGDLL`, the System / nsDialogs / NSISdl /
StartMenu / LangDLL plug-ins, nsis_tauri_utils). The bundler uses a `makensis` from `NSIS_PATH` or `PATH` when
there is one and downloads the pinned NSIS otherwise; the release workflow stops if the runner has one, so the
pinned NSIS is what gets used. Beckwell sets no `bundle.windows` options, so the WebView2 bootstrapper is
downloaded at install time and not embedded, and no Visual C++ runtime DLLs are bundled (`bundleVCRuntime`
defaults to false).

| Directory | Source |
| --- | --- |
| `nsis-3.13` | `COPYING`, `Docs/NSISdl/License.txt` (as `LICENSE-NSISdl.txt`) and `Docs/Modern UI 2/License.txt` (as `LICENSE-Modern-UI-2.txt`, converted from Latin-1 to UTF-8) of `nsis-3.13.zip`, the NSIS that tauri-bundler 2.11.1 downloads (https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip, SHA-1 db14f8af2ea346b786c6ae19343f61aaf5e09b8e as pinned in `mod.rs`, SHA-256 ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8) |
| `tauri-bundler-2.11.1` | https://github.com/tauri-apps/tauri/tree/tauri-cli-v2.13.1/crates/tauri-bundler (`LICENSE-MIT`, `LICENSE-APACHE-2.0`) |
| `nsis_tauri_utils-0.6.1` | https://github.com/tauri-apps/nsis-tauri-utils/tree/nsis_tauri_utils-v0.6.1 (`LICENSE_MIT`, `LICENSE_APACHE-2.0`; the release's `nsis_tauri_utils.zip` carries the same texts with CRLF). 0.6.1 is the version in `NSIS_PLUGINS` in `mod.rs` (zip SHA-256 83aede92017ac290a7f2bd606b01950cab2c0e88093d5f2dc9d2ae83bd94db96) |
| `nsis-plugin-0.1.2` | `LICENSE-MIT` and `LICENSE-APACHE` of the nsis-plugin 0.1.2 crate on crates.io |
| `semver-1.0.28` | `LICENSE-MIT` and `LICENSE-APACHE` of the semver 1.0.28 crate on crates.io |
| `windows-sys-0.61.2` | `license-mit` and `license-apache-2.0` of the windows-sys 0.61.2 crate on crates.io |
| `windows-link-0.2.1` | `license-mit` and `license-apache-2.0` of the windows-link 0.2.1 crate on crates.io (a dependency of windows-sys 0.61) |

nsis_tauri_utils 0.6.1 has no Cargo.lock; its workspace asks for `nsis-plugin = "0.1.2"`, `windows-sys = "0.61.2"` and
`semver = "1.0"`, and windows-sys 0.61.2 for `windows-link = "0.2.1"`. When the DLL was built (2026-11-20, by the
release workflow on `windows-latest`), each range had a single candidate on crates.io: nsis-plugin 0.1.2,
windows-sys 0.61.2, windows-link 0.2.1, semver 1.0.28.

## `embedded/<package>@<version>/`: code of other projects inside a bundled package

The script finds these by the legal comments left in the bundle (`EMBEDDED` in the script) and appends
the text to the package's entry.

| Directory | Source |
| --- | --- |
| `embedded/ace-builds@1.43.4/requirejs-text-0.25.0` | `LICENSE` of https://github.com/requirejs/requirejs at tag `0.25.0` (the release whose `text.js` carries the `@license RequireJS text 0.25.0` header that ace's `ace/lib/net` keeps; MIT or new BSD) |
| `embedded/dompurify@3.4.16/babel-helpers-7.29.7` | https://github.com/babel/babel/blob/v7.29.7/packages/babel-helpers/LICENSE (DOMPurify 3.4.16's `package-lock.json` at its tag resolves @babel/helpers to 7.29.7; the inlined `regenerator-runtime` helper points to this file) |
