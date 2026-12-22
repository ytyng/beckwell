#!/usr/bin/env bash
# Writes the licenses of everything Beckwell ships besides its own code to THIRD-PARTY-NOTICES.txt.
# Called from `pnpm notices`. Re-run it and commit the result whenever you add or upgrade a
# dependency (npm or Cargo), update the vendor/beckwell-ai-chat submodule, or change a bundled
# asset. `--check` regenerates into a temporary file and fails if it differs from the committed one
# (the PR CI runs it), so a stale file cannot be merged. src-tauri/src/notices.rs has tests too.
#
# Sections:
# - JavaScript packages: taken from the actual client bundle, not from package.json. The script runs
#   `vite build` with BECKWELL_BUNDLED_MODULES_FILE set, which makes a plugin in vite.config.js write
#   the ID of every module that went into the web view bundle (the build output itself is the same
#   as `pnpm build`, and it is written to build/ as usual). Every node_modules package among those
#   IDs is listed, so devDependencies that get bundled (svelte, @sveltejs/kit, ...) are included and
#   dependencies that are not bundled (@xterm/addon-canvas) are not. Module IDs that are neither our
#   own source nor a known virtual module stop the script. Also listed: tailwindcss when its CSS is
#   in the built stylesheet (Tailwind's @import is resolved inside the CSS, so it is not a module),
#   Vite for the helpers it injects, and the chat engine in the vendor/beckwell-ai-chat submodule.
#   Code of other projects embedded inside a package (found by the legal comments the minifier
#   keeps: /*! ... */ and @license) is appended to that package's entry; an unknown comment stops
#   the script (EMBEDDED, texts in vendor-licenses/embedded/<package>@<version>/).
# - Rust crates: cargo-about (version pinned below; configured by src-tauri/about.toml), for the
#   distributed targets only. Beckwell itself (the workspace members) is dropped here. NOTICE files of
#   the crates are appended to their entry (Apache-2.0 section 4(d)).
# - Bundled native libraries: libraries that *-sys crates link statically and whose license
#   cargo-about cannot see. Every *-sys / `links` crate in the resolved graph of the distributed
#   targets must be known here, so a new one stops the script until it has been checked.
# - Windows installer (NSIS): what the NSIS installer built by @tauri-apps/cli embeds besides the
#   app (the NSIS stub and plug-ins, the nsis_tauri_utils plug-in DLL, Tauri's installer script).
#   The texts are kept per @tauri-apps/cli version, so upgrading it stops the script.
# - Other bundled assets: everything in static/ (copied into the app as is) must be known here.
#
# Every entry must have at least one non-empty license text (LICENSE* / LICENCE* / COPYING*);
# NOTICE files are appended after the license texts, and a directory with only a NOTICE fails.
#
# License texts that packages do not ship are kept in vendor-licenses/<name>@<version>/ and
# third-party/ (see the README / SOURCES files there for where they came from).
set -euo pipefail

cd "$(dirname "$0")/.."

# cargo-about changes its output between versions, so the CI installs exactly this version
# (.github/workflows/release.yml reads this line)
CARGO_ABOUT_VERSION=0.9.2
TARGETS=(aarch64-apple-darwin x86_64-apple-darwin x86_64-pc-windows-msvc)

CHECK=false
case "${1:-}" in
  "") ;;
  --check) CHECK=true ;;
  *)
    echo "Usage: $0 [--check]" >&2
    exit 2
    ;;
esac

OUT="THIRD-PARTY-NOTICES.txt"

installed=$(cargo about --version 2>/dev/null || true)
if [ "$installed" != "cargo-about $CARGO_ABOUT_VERSION" ]; then
  echo "Error: cargo-about $CARGO_ABOUT_VERSION is required (found: ${installed:-none})." >&2
  echo "Run: cargo install cargo-about --version $CARGO_ABOUT_VERSION --locked --features cli" >&2
  exit 1
fi
if [ ! -d node_modules ]; then
  echo "Error: node_modules is missing. Run: pnpm install" >&2
  exit 1
fi
if [ ! -f vendor/beckwell-ai-chat/package.json ]; then
  echo "Error: the vendor/beckwell-ai-chat submodule is missing. Run: git submodule update --init" >&2
  exit 1
fi

WORK=$(mktemp -d)
# Create it in the same directory. An mv from /tmp on another filesystem becomes a copy, and if
# it stops partway a broken output is left behind
TMP=$(mktemp "${OUT}.XXXXXX")
trap 'rm -rf "$WORK" "$TMP"' EXIT

BECKWELL_BUNDLED_MODULES_FILE="$WORK/modules.txt" pnpm exec vite build > "$WORK/vite-build.log" 2>&1 || {
  cat "$WORK/vite-build.log" >&2
  echo "Error: vite build failed" >&2
  exit 1
}

for target in "${TARGETS[@]}"; do
  cargo metadata --manifest-path src-tauri/Cargo.toml --locked --format-version 1 \
    --filter-platform "$target" > "$WORK/metadata-$target.json"
done

# One cargo-about run per target, merged below. A single run over all the targets evaluates each
# target's cfg on the union of the graphs, and lists crates that are in no binary (mac-notification-sys,
# which tauri-plugin-notification only uses on macOS, while Beckwell only uses the plugin on Windows).
# --fail: if a crate's license cannot be identified, fail instead of skipping it with a warning
for target in "${TARGETS[@]}"; do
  cargo about generate --manifest-path src-tauri/Cargo.toml --locked --fail \
    -c src-tauri/about.toml --target "$target" --format json \
    -o "$WORK/about-$target.json" 2> "$WORK/about.log" || {
    cat "$WORK/about.log" >&2
    exit 1
  }
done

WORK="$WORK" TARGETS="${TARGETS[*]}" node - > "$TMP" <<'NODE'
const fs = require("fs");
const path = require("path");

// Paths are compared with forward slashes, also on a Windows checkout (Vite's module IDs use them)
const slash = (p) => p.replace(/\\/g, "/");
const root = slash(process.cwd());
const under = (id, dir) => id.startsWith(`${root}/${dir}/`);
const work = process.env.WORK;
const targets = process.env.TARGETS.split(" ");
const separator = "=".repeat(80);
const heading = (title) => `${"#".repeat(80)}\n# ${title}\n${"#".repeat(80)}\n`;

// License texts as shipped, with line endings and trailing spaces evened out (the files are CRLF on
// a Windows checkout, and some packages ship a BOM)
const clean = (text) =>
  text.replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n").replace(/[ \t]+$/gm, "").replace(/\s+$/, "");
const read = (file) => clean(fs.readFileSync(file, "utf8"));
const fail = (message) => {
  throw new Error(message);
};

const out = [];
const print = (line = "") => out.push(line);
const entry = (license, usedBy, texts) => {
  print(separator);
  print(`License: ${license}`);
  print();
  print("Used by:");
  for (const line of usedBy) print(`  ${line}`);
  print();
  for (const text of texts) {
    print(text);
    print();
  }
};

print("THIRD-PARTY NOTICES");
print();
print("Beckwell bundles the open source libraries and assets listed below. Each entry");
print("gives the license, the packages it applies to, and the license text as shipped by");
print("the package. Generated by scripts/generate-third-party-notices.sh; do not edit by hand.");
print();

// ---------------------------------------------------------------------------------------------
// JavaScript packages
// ---------------------------------------------------------------------------------------------
print(heading("JavaScript packages (bundled into the web view)"));

const LICENSE_FILE = /^(LICEN[CS]E|COPYING)/i;
const NOTICE_FILE = /^NOTICE/i;
const filesMatching = (dir, pattern) =>
  fs
    .readdirSync(dir)
    // SPDX metadata such as LICENSE.spdx is not license text
    .filter((f) => pattern.test(f) && !/\.spdx$/i.test(f) && fs.statSync(path.join(dir, f)).isFile())
    .sort()
    .map((f) => path.join(dir, f));
// The license texts in dir, then the NOTICE files of dir and noticeDirs. Fails unless there is at
// least one license file and every license file has text. Several files are headed by their names
const licenseTexts = (dir, who, noticeDirs = []) => {
  const licenses = filesMatching(dir, LICENSE_FILE);
  if (licenses.length === 0) fail(`${who}: no license file (LICENSE / LICENCE / COPYING) in ${dir}`);
  const files = [...licenses, ...[dir, ...noticeDirs].flatMap((d) => filesMatching(d, NOTICE_FILE))];
  return files.map((f) => {
    const text = read(f);
    if (!text) fail(`${who}: ${f} is empty`);
    return (files.length > 1 ? `--- ${path.basename(f)} ---\n` : "") + text;
  });
};
// One license file that must have text (fonts, glyph sets, embedded components)
const licenseFile = (file, who) => read(file) || fail(`${who}: ${file} is empty`);
const repositoryOf = (manifest) =>
  typeof manifest.repository === "string" ? manifest.repository : manifest.repository?.url;

const packages = new Map(); // "name@version" -> { name, version, dir, manifest, extra: [] }
const addPackage = (dir) => {
  const manifest = JSON.parse(fs.readFileSync(path.join(dir, "package.json"), "utf8"));
  const key = `${manifest.name}@${manifest.version}`;
  if (!packages.has(key)) packages.set(key, { name: manifest.name, version: manifest.version, dir, manifest, extra: [] });
  return packages.get(key);
};
const resolvePackage = (name) => fs.realpathSync(path.join(root, "node_modules", name));

let engineUsed = false;
const viteHelpers = new Set();
const ids = fs
  .readFileSync(path.join(work, "modules.txt"), "utf8")
  .split("\n")
  .filter(Boolean)
  // Rollup marks virtual modules with a leading NUL; queries (?commonjs-module) do not change the file
  .map((id) => slash(id.replace(/^\0/, "").replace(/\?.*$/, "")));
if (ids.length === 0) fail("the vite build listed no modules");
for (const id of new Set(ids)) {
  const nodeModules = id.lastIndexOf("/node_modules/");
  if (nodeModules >= 0) {
    // The package root is the directory right under the last node_modules/
    const rest = id.slice(nodeModules + "/node_modules/".length).split("/");
    const name = rest[0].startsWith("@") ? `${rest[0]}/${rest[1]}` : rest[0];
    addPackage(id.slice(0, nodeModules + "/node_modules/".length) + name);
    continue;
  }
  if (under(id, "src")) continue; // our own code
  if (under(id, "vendor/beckwell-ai-chat/src")) {
    engineUsed = true;
    continue;
  }
  // Code SvelteKit generates for the app (routes, client manifest) from its own templates
  if (under(id, ".svelte-kit/generated") || id.startsWith("virtual:__sveltekit/")) {
    addPackage(resolvePackage("@sveltejs/kit"));
    continue;
  }
  // Helpers Vite injects into the bundle: the preload helper / polyfill (Vite's own code) and the
  // CommonJS interop helpers (from @rollup/plugin-commonjs, which Vite bundles)
  if (["vite/preload-helper.js", "vite/modulepreload-polyfill.js", "commonjsHelpers.js"].includes(id)) {
    viteHelpers.add(id);
    continue;
  }
  fail(`unknown module in the client bundle: ${id} (decide whose code it is, then handle it here)`);
}

// Tailwind's preflight and utilities end up in the stylesheet. Check that the CSS really carries
// Tailwind and that its version is the one installed
const cssDir = path.join(root, "build/_app/immutable/assets");
const css = fs.existsSync(cssDir)
  ? fs.readdirSync(cssDir).filter((f) => f.endsWith(".css")).map((f) => fs.readFileSync(path.join(cssDir, f), "utf8")).join("\n")
  : "";
const tailwind = css.match(/\/\*! tailwindcss v([0-9][^ ]*) \| MIT License/);
if (tailwind) {
  const pkg = addPackage(resolvePackage("tailwindcss"));
  if (pkg.version !== tailwind[1]) fail(`the CSS has tailwindcss ${tailwind[1]}, but ${pkg.version} is installed`);
}

// Legal comments the minifier keeps in the bundle (/*! ... */ and @license). Each one must be
// known here: either the package's own notice, or code of another project embedded in a package,
// whose license is appended to that package's entry (vendor-licenses/embedded/<package>@<version>/).
// A new comment stops the script, so an embedded component is not missed silently
const EMBEDDED = [
  { pattern: /^\/\*! tailwindcss v/, pkg: "tailwindcss" },
  { pattern: /@license DOMPurify /, pkg: "dompurify" },
  {
    pattern: /regenerator-runtime -- Copyright \(c\) 2014-present, Facebook, Inc\./,
    pkg: "dompurify",
    sub: { name: "regenerator-runtime (a helper of @babel/helpers 7.29.7, which DOMPurify's build inlines)", license: "MIT", dir: "babel-helpers-7.29.7" },
  },
  {
    pattern: /@license RequireJS text 0\.25\.0 /,
    pkg: "ace-builds",
    sub: { name: "RequireJS text 0.25.0 (ace/lib/net is based on it)", license: "MIT OR BSD-3-Clause", dir: "requirejs-text-0.25.0" },
  },
];
{
  const buildDir = path.join(root, "build");
  const files = [];
  const walkBuild = (dir) => {
    for (const f of fs.readdirSync(dir).sort()) {
      const full = path.join(dir, f);
      if (fs.statSync(full).isDirectory()) walkBuild(full);
      else if (/\.(js|css)$/.test(f)) files.push(full);
    }
  };
  walkBuild(buildDir);
  const comments = new Set();
  for (const file of files) {
    const text = fs.readFileSync(file, "utf8");
    for (const marker of ["/*!", "@license"]) {
      for (let i = text.indexOf(marker); i >= 0; i = text.indexOf(marker, i + marker.length)) {
        const start = marker === "/*!" ? i : text.lastIndexOf("/*", i);
        const end = text.indexOf("*/", i);
        if (start < 0 || end < 0) fail(`${path.relative(root, file)}: an unterminated legal comment at ${i}`);
        comments.add(text.slice(start, end + 2).replace(/\s+/g, " "));
      }
    }
  }
  const seen = new Set();
  for (const comment of comments) {
    const known = EMBEDDED.find((e) => e.pattern.test(comment));
    if (!known) fail(`unknown legal comment in the bundle: ${comment.slice(0, 200)} (find whose code it is, then add it to EMBEDDED)`);
    seen.add(known);
  }
  for (const e of EMBEDDED) {
    if (!seen.has(e)) fail(`the bundle no longer has the comment ${e.pattern}; remove it from EMBEDDED if that is intended`);
    const pkg = packages.get([...packages.keys()].find((k) => packages.get(k).name === e.pkg));
    if (!pkg) fail(`the comment ${e.pattern} belongs to ${e.pkg}, which is not in the bundle`);
    if (!e.sub) continue;
    const file = path.join(root, "vendor-licenses/embedded", `${pkg.name}@${pkg.version}`, e.sub.dir, "LICENSE");
    if (!fs.existsSync(file)) {
      fail(`${pkg.name} ${pkg.version} embeds ${e.sub.name}; check it is still the same code and copy its license to ${path.relative(root, file)}`);
    }
    pkg.extra.push(`--- Embedded: ${e.sub.name} (${e.sub.license}) ---\n${licenseFile(file, e.sub.name)}`);
  }
}

if (viteHelpers.size > 0) {
  // Vite's LICENSE.md is Vite's own license followed by the licenses of every package bundled into
  // Vite. Only Vite's own part and, for the CommonJS helpers, @rollup/plugin-commonjs are in our bundle
  const vite = addPackage(resolvePackage("vite"));
  const license = licenseFile(path.join(vite.dir, "LICENSE.md"), "vite");
  const own = license.split("\n# Licenses of bundled dependencies")[0].trim() || fail("vite's own license in LICENSE.md is empty");
  if (own === license) fail("vite's LICENSE.md no longer has the 'Licenses of bundled dependencies' heading");
  vite.texts = [own];
  if (viteHelpers.has("commonjsHelpers.js")) {
    const section = license
      .split(/\n-{20,}\n/)
      .find((part) => /^## .*@rollup\/plugin-commonjs/m.test(part));
    if (!section) fail("vite's LICENSE.md has no section for @rollup/plugin-commonjs");
    vite.texts.push(section.trim());
  }
}

for (const pkg of [...packages.values()].sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version))) {
  const license = pkg.manifest.license || fail(`${pkg.name} ${pkg.version} has no license in its package.json`);
  const repo = repositoryOf(pkg.manifest);
  let texts = pkg.texts;
  if (!texts) {
    const who = `${pkg.name} ${pkg.version}`;
    if (filesMatching(pkg.dir, LICENSE_FILE).length > 0) {
      texts = licenseTexts(pkg.dir, who);
    } else {
      // Packages that do not ship their license text: the text is copied from the upstream source of
      // that version into vendor-licenses/ (see vendor-licenses/README.md)
      const vendored = path.join(root, "vendor-licenses", `${pkg.name}@${pkg.version}`);
      if (!fs.existsSync(vendored)) {
        fail(`${who} ships no license file; copy the text of this version into vendor-licenses/${pkg.name}@${pkg.version}/`);
      }
      texts = licenseTexts(vendored, who, [pkg.dir]);
    }
  }
  entry(license, [`${pkg.name} ${pkg.version}${repo ? ` (${repo})` : ""}`], [...texts, ...pkg.extra]);
}

// The chat engine (git submodule, cyberneura/beckwell-ai-chat), compiled into the bundle from source
if (!engineUsed) fail("no module of vendor/beckwell-ai-chat is in the bundle; remove its entry if that is intended");
{
  const dir = path.join(root, "vendor/beckwell-ai-chat");
  const manifest = JSON.parse(fs.readFileSync(path.join(dir, "package.json"), "utf8"));
  const url = fs.readFileSync(path.join(root, ".gitmodules"), "utf8").match(/url = (\S+)/)[1].replace(/\.git$/, "");
  entry(manifest.license, [`${manifest.name} ${manifest.version} (${url})`], licenseTexts(dir, manifest.name));
}

// ---------------------------------------------------------------------------------------------
// Rust crates
// ---------------------------------------------------------------------------------------------
print(heading("Rust crates (compiled into the binary)"));

const metadata = targets.map((t) => JSON.parse(fs.readFileSync(path.join(work, `metadata-${t}.json`), "utf8")));
const ownCrates = new Set(
  metadata.flatMap((m) => m.workspace_members.map((id) => m.packages.find((p) => p.id === id).name)),
);
const packageDirs = new Map(); // "name version" -> crate source directory
for (const m of metadata) for (const p of m.packages) packageDirs.set(`${p.name} ${p.version}`, path.dirname(p.manifest_path));

// One entry per license text, as cargo-about gives it (crates that ship the same text share an
// entry), merged over the per-target runs
const merged = new Map(); // license name + text -> { license, crates: Map("name version" -> crate) }
for (const t of targets) {
  const about = JSON.parse(fs.readFileSync(path.join(work, `about-${t}.json`), "utf8"));
  for (const license of about.licenses) {
    const key = `${license.name}\n${license.text}`;
    if (!merged.has(key)) merged.set(key, { license, crates: new Map() });
    for (const { crate } of license.used_by) {
      if (!ownCrates.has(crate.name)) merged.get(key).crates.set(`${crate.name} ${crate.version}`, crate);
    }
  }
}
const rustEntries = [...merged.values()]
  .map(({ license, crates }) => ({
    license,
    crates: [...crates.values()].sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version)),
  }))
  .filter((e) => e.crates.length > 0)
  .sort(
    (a, b) =>
      a.license.name.localeCompare(b.license.name) ||
      `${a.crates[0].name} ${a.crates[0].version}`.localeCompare(`${b.crates[0].name} ${b.crates[0].version}`) ||
      a.license.text.localeCompare(b.license.text),
  );
for (const { license, crates } of rustEntries) {
  const texts = [clean(license.text)];
  if (!texts[0]) fail(`cargo-about gave an empty ${license.name} text for ${crates.map((c) => c.name).join(", ")}`);
  for (const c of crates) {
    const dir = packageDirs.get(`${c.name} ${c.version}`) || fail(`${c.name} ${c.version} is not in cargo metadata`);
    for (const f of fs.readdirSync(dir).filter((f) => /^NOTICE/i.test(f)).sort()) {
      texts.push(`NOTICE (${c.name} ${c.version}):\n${read(path.join(dir, f))}`);
    }
  }
  entry(
    license.name,
    crates.map((c) => `${c.name} ${c.version}${c.repository ? ` (${c.repository})` : ""}`),
    texts,
  );
}

// ---------------------------------------------------------------------------------------------
// Native libraries linked by *-sys crates
// ---------------------------------------------------------------------------------------------
// Every *-sys / `links` crate reachable through normal dependencies on a distributed target. null:
// checked, it binds a library of the OS (or builds only code under the crate's own license) and
// bundles nothing. Otherwise: the library it links statically and where its license text is.
const NATIVE = {
  "core-foundation-sys": null, // macOS CoreFoundation
  "dirs-sys": null, // OS APIs for the user directories
  "objc2-exception-helper": null, // compiles its own src/try_catch.m (the crate's license)
  // Builds and links C / assembly taken from BoringSSL and code generated by fiat-crypto (for the
  // updater's TLS). The texts are in the crate (`files`, relative to it)
  ring: {
    library: "BoringSSL and fiat-crypto (C and assembly built by ring)",
    license: "Apache-2.0 AND ISC",
    files: ["LICENSE", "LICENSE-BoringSSL", "LICENSE-other-bits", "third_party/fiat/LICENSE"],
  },
  "security-framework-sys": null, // macOS Security.framework
  "system-configuration-sys": null, // macOS SystemConfiguration.framework
  tauri: null, // `links` only passes permission metadata between crates
  "tauri-plugin-dialog": null,
  "tauri-plugin-fs": null,
  "tauri-plugin-notification": null,
  "tauri-plugin-opener": null,
  "tauri-plugin-updater": null,
  "windows-sys": null, // Windows API bindings (import libraries from windows-targets)
  // Links Microsoft's WebView2LoaderStatic.lib (from the WebView2 SDK NuGet package) into the
  // Windows binary (`link(name = "WebView2LoaderStatic", kind = "static")` on msvc)
  "webview2-com-sys": {
    library: "WebView2LoaderStatic.lib (Microsoft WebView2 SDK, NuGet Microsoft.Web.WebView2 1.0.3800.47)",
    license: "BSD-3-Clause",
  },
};
const linked = new Map(); // "name version" -> package
for (const m of metadata) {
  const byId = new Map(m.packages.map((p) => [p.id, p]));
  const nodes = new Map(m.resolve.nodes.map((n) => [n.id, n]));
  const stack = [m.resolve.root];
  const seen = new Set();
  while (stack.length) {
    const id = stack.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    const p = byId.get(id);
    if (!ownCrates.has(p.name) && (p.links || /-(sys|src)$/.test(p.name))) linked.set(`${p.name} ${p.version}`, p);
    for (const dep of nodes.get(id).deps) {
      if (dep.dep_kinds.some((k) => k.kind === null)) stack.push(dep.pkg);
    }
  }
}
const nativeEntries = [];
for (const p of [...linked.values()].sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version))) {
  if (!(p.name in NATIVE)) {
    fail(`${p.name} ${p.version} may bundle a native library; check it and add it to NATIVE in this script`);
  }
  const native = NATIVE[p.name];
  if (native) nativeEntries.push({ p, native });
}
if (nativeEntries.length > 0) {
  print(heading("Bundled native libraries (linked statically by the crates above)"));
  for (const { p, native } of nativeEntries) {
    const usedBy = [`${native.library} (linked by ${p.name} ${p.version})`];
    if (native.files) {
      const dir = path.dirname(p.manifest_path);
      entry(native.license, usedBy, native.files.map((f) => `--- ${f} ---\n${licenseFile(path.join(dir, f), p.name)}`));
      continue;
    }
    const vendored = path.join(root, "vendor-licenses", `${p.name}@${p.version}`);
    if (!fs.existsSync(vendored)) {
      fail(`${p.name} ${p.version}: copy the license of the library it links into vendor-licenses/${p.name}@${p.version}/`);
    }
    entry(native.license, usedBy, licenseTexts(vendored, p.name));
  }
}

// ---------------------------------------------------------------------------------------------
// Windows installer (NSIS)
// ---------------------------------------------------------------------------------------------
// tauri-bundler (inside @tauri-apps/cli) builds the setup.exe with a pinned NSIS and its own plug-in
// DLL; both end up in the installer, not in the app. What a tauri-cli version embeds is read from
// crates/tauri-bundler/src/bundle/windows/nsis/mod.rs and installer.nsi at its tag (see
// vendor-licenses/README.md). The WebView2 bootstrapper is downloaded at install time
// (webviewInstallMode defaults to downloadBootstrapper), so it is not embedded
print(heading("Windows installer (NSIS, built by @tauri-apps/cli)"));
{
  const lock = fs.readFileSync(path.join(root, "pnpm-lock.yaml"), "utf8").replace(/\r\n?/g, "\n");
  const cli = lock.match(/\n {6}'@tauri-apps\/cli':\n {8}specifier: [^\n]+\n {8}version: ([0-9][^\s(]*)/);
  if (!cli) fail("pnpm-lock.yaml has no @tauri-apps/cli in the root importer");
  const TAURI_CLI = "2.13.1";
  if (cli[1] !== TAURI_CLI) {
    fail(`@tauri-apps/cli is ${cli[1]}; check what its NSIS installer embeds, take the texts into vendor-licenses/tauri-cli@${cli[1]}-nsis/ and update this section`);
  }
  // Other modes (embedBootstrapper / offlineInstaller / fixedRuntime) put Microsoft's WebView2
  // installer or runtime into the setup.exe, whose terms are not listed here
  const tauriConf = JSON.parse(fs.readFileSync(path.join(root, "src-tauri/tauri.conf.json"), "utf8"));
  const webviewMode = tauriConf.bundle?.windows?.webviewInstallMode?.type ?? "downloadBootstrapper";
  if (webviewMode !== "downloadBootstrapper") {
    fail(`bundle.windows.webviewInstallMode is ${webviewMode}; the installer would embed Microsoft's WebView2 files, add their terms to this section first`);
  }
  const dir = path.join(root, "vendor-licenses", `tauri-cli@${TAURI_CLI}-nsis`);
  const via = `in the Windows installer, via @tauri-apps/cli ${TAURI_CLI}`;
  const INSTALLER = [
    [
      "Zlib AND bzip2-1.0.6 AND CPL-1.0 (NSIS; the LZMA module is CPL-1.0 with an exception for the installers it builds)",
      `NSIS 3.13: the installer stub, the LZMA decompressor, Modern UI 2, the header and language files it includes and the System / nsDialogs / NSISdl / StartMenu / LangDLL plug-ins, ${via} (https://nsis.sourceforge.io/)`,
      "nsis-3.13",
    ],
    [
      "MIT OR Apache-2.0",
      `tauri-bundler 2.11.1: the installer script (installer.nsi, the .nsh files in includes/ and the language strings), ${via} (https://github.com/tauri-apps/tauri)`,
      "tauri-bundler-2.11.1",
    ],
    [
      "MIT OR Apache-2.0",
      `nsis_tauri_utils 0.6.1: the nsis_tauri_utils.dll plug-in, ${via} (https://github.com/tauri-apps/nsis-tauri-utils)`,
      "nsis_tauri_utils-0.6.1",
    ],
    [
      "MIT OR Apache-2.0",
      "nsis-plugin 0.1.2, compiled into nsis_tauri_utils.dll (https://github.com/idleberg/nsis-plugin)",
      "nsis-plugin-0.1.2",
    ],
    [
      "MIT OR Apache-2.0",
      "semver 1.0.28, compiled into nsis_tauri_utils.dll (https://github.com/dtolnay/semver)",
      "semver-1.0.28",
    ],
    [
      "MIT OR Apache-2.0",
      "windows-sys 0.61.2, compiled into nsis_tauri_utils.dll (https://github.com/microsoft/windows-rs)",
      "windows-sys-0.61.2",
    ],
    [
      "MIT OR Apache-2.0",
      "windows-link 0.2.1 (used by windows-sys), compiled into nsis_tauri_utils.dll (https://github.com/microsoft/windows-rs)",
      "windows-link-0.2.1",
    ],
  ];
  for (const [license, usedBy, sub] of INSTALLER) entry(license, [usedBy], licenseTexts(path.join(dir, sub), sub));
}

// ---------------------------------------------------------------------------------------------
// Other bundled assets (static/ is copied into the app as is)
// ---------------------------------------------------------------------------------------------
print(heading("Other bundled assets"));

// Our own files in static/ (the app icon, from resources/app-icons/)
const OWN_STATIC = new Set(["favicon.png"]);
const FONT_FILES = ["fonts/RobotoMonoNerdFontMono-Bold.ttf", "fonts/RobotoMonoNerdFontMono-Regular.ttf"];
const NERD_FONTS_VERSION = "3.3.0";
const staticFiles = [];
const walk = (dir) => {
  for (const f of fs.readdirSync(path.join(root, "static", dir)).sort()) {
    const rel = dir ? `${dir}/${f}` : f;
    if (fs.statSync(path.join(root, "static", rel)).isDirectory()) walk(rel);
    else staticFiles.push(rel);
  }
};
walk("");
for (const f of staticFiles) {
  if (!OWN_STATIC.has(f) && !FONT_FILES.includes(f) && f !== "fonts/LICENSE.txt") {
    fail(`static/${f} is shipped in the app; add its license to this script (or to OWN_STATIC if it is ours)`);
  }
}

// The version string in the font's name table (name ID 5, the Windows / Unicode record)
const fontVersion = (file) => {
  const data = fs.readFileSync(file);
  const tables = data.readUInt16BE(4);
  for (let i = 0; i < tables; i++) {
    const record = 12 + 16 * i;
    if (data.toString("latin1", record, record + 4) !== "name") continue;
    const table = data.readUInt32BE(record + 8);
    const count = data.readUInt16BE(table + 2);
    const strings = table + data.readUInt16BE(table + 4);
    for (let j = 0; j < count; j++) {
      const r = table + 6 + 12 * j;
      if (data.readUInt16BE(r) !== 3 || data.readUInt16BE(r + 6) !== 5) continue;
      const bytes = data.subarray(strings + data.readUInt16BE(r + 10), strings + data.readUInt16BE(r + 10) + data.readUInt16BE(r + 8));
      return Buffer.from(bytes).swap16().toString("utf16le");
    }
  }
  return null;
};
for (const f of FONT_FILES) {
  const version = fontVersion(path.join(root, "static", f));
  if (version !== `Version 3.000;Nerd Fonts ${NERD_FONTS_VERSION}`) {
    fail(`static/${f} is "${version}"; take the license files of that version into third-party/ and update this script`);
  }
}

const nerdFonts = path.join(root, `third-party/nerd-fonts-${NERD_FONTS_VERSION}`);
entry(
  "Apache-2.0",
  [`Roboto Mono, in static/${FONT_FILES.join(", static/")} (https://github.com/googlefonts/robotomono)`],
  [
    "Copyright 2015 The Roboto Mono Project Authors (https://github.com/googlefonts/robotomono)",
    licenseFile(path.join(root, "static/fonts/LICENSE.txt"), "Roboto Mono"),
  ],
);
// The glyph sets that Nerd Fonts patches into the font, with the license of each source
// (license-audit.md of nerd-fonts at the same version; see third-party/nerd-fonts-*/SOURCES.md)
const GLYPHS = [
  ["Codicons", "CC-BY-4.0", "https://github.com/microsoft/vscode-codicons", "codicons.txt"],
  ["Devicons", "MIT", "https://github.com/devicons/devicon", "devicons.txt"],
  ["Font Awesome", "CC-BY-4.0 (icons)", "https://github.com/FortAwesome/Font-Awesome", "font-awesome.txt"],
  ["Font Awesome Extension", "MIT", "https://github.com/AndreLZGava/font-awesome-extension", "font-awesome-extension.txt"],
  ["Font Logos", "Unlicense", "https://github.com/Lukas-W/font-logos", "font-logos.txt"],
  ["IEC Power Symbols", "MIT", "https://unicodepowersymbol.com/", "iec-power-symbols.txt"],
  ["Material Design Icons", "Apache-2.0", "https://github.com/Templarian/MaterialDesign", "material-design-icons.txt"],
  ["Octicons", "MIT", "https://github.com/primer/octicons", "octicons.txt"],
  ["Pomicons", "OFL-1.1", "https://github.com/gabrielelana/pomicons", "pomicons.txt"],
  ["Seti-UI", "MIT", "https://github.com/jesseweed/seti-ui", "seti-ui.txt"],
  ["Powerline Extra Symbols", "MIT", "https://github.com/ryanoasis/powerline-extra-symbols", "powerline-extra-symbols.txt"],
  ["Powerline Symbols", "MIT", "https://github.com/powerline/powerline", "powerline-symbols.txt"],
  ["Weather Icons", "OFL-1.1", "https://github.com/erikflowers/weather-icons", "weather-icons.txt"],
];
entry(
  "MIT AND OFL-1.1 (Nerd Fonts)",
  [`Nerd Fonts ${NERD_FONTS_VERSION}, the patcher and its own glyphs in the fonts above (https://github.com/ryanoasis/nerd-fonts)`],
  [licenseFile(path.join(nerdFonts, "LICENSE"), "Nerd Fonts")],
);
for (const [name, license, url, file] of GLYPHS) {
  entry(license, [`${name} glyphs in the fonts above, via Nerd Fonts ${NERD_FONTS_VERSION} (${url})`], [licenseFile(path.join(nerdFonts, "glyphs", file), name)]);
}

process.stdout.write(out.join("\n").replace(/\n+$/, "") + "\n");
NODE

if $CHECK; then
  # The generated file has LF line endings; a Windows checkout (core.autocrlf) may have CRLF.
  # Only a CR right before the newline is dropped
  if ! sed 's/\r$//' "$OUT" | cmp -s "$TMP" -; then
    sed 's/\r$//' "$OUT" | diff -u - "$TMP" | head -50 >&2 || true
    echo "Error: $OUT is out of date. Run: pnpm notices (and commit the result)" >&2
    exit 1
  fi
  echo "$OUT is up to date"
  exit 0
fi

mv "$TMP" "$OUT"
# mktemp creates the file readable by the owner only
chmod 644 "$OUT"
echo "Wrote $OUT ($(wc -l < "$OUT" | tr -d ' ') lines)"
