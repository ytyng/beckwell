# License texts that the packages themselves do not ship

Read by scripts/generate-third-party-notices.sh. Each directory is named `<package>@<version>`,
so upgrading the package makes the script stop until the text is taken again from the new version.
Every directory must have a non-empty `LICENSE*` / `LICENCE*` / `COPYING*` file (`NOTICE*` files are
appended after it).

| Directory | Source |
| --- | --- |
| `@tauri-apps/plugin-opener@2.5.2` | https://github.com/tauri-apps/plugins-workspace/tree/opener-js-v2.5.2/plugins/opener (`LICENSE_MIT`, `LICENSE_APACHE-2.0`) |
| `webview2-com-sys@0.38.0` | `LICENSE.txt` and `NOTICE.txt` of the NuGet package Microsoft.Web.WebView2 1.0.3296.44, the SDK whose `WebView2LoaderStatic.lib` the crate ships (same sha256 as the crate's `x64/WebView2LoaderStatic.lib`; the version is `WEBVIEW2_VERSION` in webview2-rs `crates/update-bindings/src/main.rs` at the crate's commit c028bc6) |

## `tauri-cli@2.9.1-nsis`: what the Windows NSIS installer embeds (@tauri-apps/cli 2.9.1)

@tauri-apps/cli 2.9.1 contains tauri-bundler 2.7.1. What it puts into the setup.exe was read from
https://github.com/tauri-apps/tauri/tree/tauri-cli-v2.9.1/crates/tauri-bundler/src/bundle/windows/nsis
(`mod.rs`: the NSIS download and the nsis_tauri_utils plug-in; `installer.nsi`: `SetCompressor /SOLID lzma`
by default, MUI2, the System / nsDialogs / NSISdl plug-ins, `utils.nsh`). Beckwell sets no
`bundle.windows` options, so the WebView2 bootstrapper is downloaded at install time and not embedded.

| Directory | Source |
| --- | --- |
| `nsis-3.08` | `COPYING`, `Docs/NSISdl/License.txt` (as `LICENSE-NSISdl.txt`) and `Docs/Modern UI 2/License.txt` (as `LICENSE-Modern-UI-2.txt`, converted from Latin-1 to UTF-8) of `nsis-3.zip`, the NSIS that tauri-bundler 2.7.1 downloads (https://github.com/tauri-apps/binary-releases/releases/download/nsis-3/nsis-3.zip, SHA-1 057e83c7d82462ec394af76c87d06733605543d4 as pinned in `mod.rs`; the zip contains NSIS 3.08) |
| `tauri-bundler-2.7.1` | https://github.com/tauri-apps/tauri/tree/tauri-cli-v2.9.1/crates/tauri-bundler (`License_MIT.md`, `License_Apache.md`) |
| `nsis_tauri_utils-0.5.1` | https://github.com/tauri-apps/nsis-tauri-utils/tree/nsis_tauri_utils-v0.5.1 (`LICENSE_MIT`, `LICENSE_APACHE-2.0`); 0.5.1 is the `NSIS_TAURI_UTILS` version in `mod.rs` |
| `semver-1.0.27` | `LICENSE-MIT` and `LICENSE-APACHE` of the semver 1.0.27 crate on crates.io. nsis_tauri_utils 0.5.1 depends on `semver = "1"` and its repository has no Cargo.lock, so the exact semver 1.x built into the released DLL is not known; 1.0.27 is the latest 1.x. The license files are byte-identical in 1.0.20, 1.0.26 (the latest 1.x when the DLL was released on 2025-05-25) and 1.0.27; 1.0.0 differs only by the Apache appendix |
| `windows-sys-0.59.0` | `license-mit` and `license-apache-2.0` of the windows-sys 0.59.0 crate on crates.io (the version nsis_tauri_utils 0.5.1 depends on) |

## `embedded/<package>@<version>/`: code of other projects inside a bundled package

The script finds these by the legal comments left in the bundle (`EMBEDDED` in the script) and appends
the text to the package's entry.

| Directory | Source |
| --- | --- |
| `embedded/ace-builds@1.43.4/requirejs-text-0.25.0` | `LICENSE` of https://github.com/requirejs/requirejs at tag `0.25.0` (the release whose `text.js` carries the `@license RequireJS text 0.25.0` header that ace's `ace/lib/net` keeps; MIT or new BSD) |
| `embedded/dompurify@3.4.16/babel-helpers-7.29.7` | https://github.com/babel/babel/blob/v7.29.7/packages/babel-helpers/LICENSE (DOMPurify 3.4.16's `package-lock.json` at its tag resolves @babel/helpers to 7.29.7; the inlined `regenerator-runtime` helper points to this file) |
