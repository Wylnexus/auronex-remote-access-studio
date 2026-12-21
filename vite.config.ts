import { defineConfig } from "vite";

// Minimal Vite config. The app is embedded by Tauri's system WebView;
// no dev server is bundled into production artifacts.
export default defineConfig({
  css: {
    // Avoid the native lightningcss binding; CSS here is trivial and does not
    // require minification. This keeps the build portable in constrained envs.
    minify: false,
  },
  build: {
    target: "es2022",
    outDir: "dist",
    emptyOutDir: true,
    cssMinify: false,
  },
  server: {
    port: 1420,
    strictPort: true,
  },
});
