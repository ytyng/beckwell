import { defineConfig } from "vite";
import { sveltekit } from "@sveltejs/kit/vite";
import tailwindcss from "@tailwindcss/vite";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;
// @ts-expect-error process is a nodejs global
const bundledModulesFile = process.env.BECKWELL_BUNDLED_MODULES_FILE;

// Writes the IDs of the modules that go into the client bundle (the web view) to a file, for
// scripts/generate-third-party-notices.sh. Only active when BECKWELL_BUNDLED_MODULES_FILE is set,
// and it does not change the build output.
/**
 * @param {string} file
 * @returns {import("vite").Plugin}
 */
function listBundledModules(file) {
  let ssr = false;
  return {
    name: "beckwell-list-bundled-modules",
    apply: "build",
    configResolved(config) {
      ssr = Boolean(config.build.ssr);
    },
    async generateBundle(_options, bundle) {
      if (ssr) return;
      const ids = new Set();
      for (const chunk of Object.values(bundle)) {
        if (chunk.type === "chunk") for (const id of Object.keys(chunk.modules)) ids.add(id);
      }
      // @ts-expect-error node builtin
      const fs = await import("node:fs");
      fs.appendFileSync(file, [...ids].join("\n") + "\n");
    },
  };
}

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [tailwindcss(), sveltekit(), ...(bundledModulesFile ? [listBundledModules(bundledModulesFile)] : [])],

  // Resolve svelte's browser build so that vitest can mount components (the server build is chosen by default)
  // @ts-expect-error process is a nodejs global
  resolve: process.env.VITEST ? { conditions: ["browser"] } : undefined,

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
