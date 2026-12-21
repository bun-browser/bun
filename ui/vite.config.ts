import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vite'

// The built UI is loaded from a loopback HTTP server inside CEF, so every
// asset URL stays relative to the html entry. Three pages are built:
// * index.html   — the main browser UI (tabs, toolbar, settings dialog);
// * menu.html    — the "⋮" menu popup shown in its own small window;
// * findbar.html — the find-in-page bar shown in its own small window.
export default defineConfig({
  base: './',
  plugins: [svelte()],
  // `__BUN_DEV__` is a build-time constant: true only when building the
  // developer edition (`BUN_DEV_BUILD=1 npm run build`). In the normal release
  // build it is `false`, so the minifier strips every developer-only string
  // (engine/framework labels, pre-release tag) out of the shipped bundle.
  define: {
    __BUN_DEV__: JSON.stringify(process.env.BUN_DEV_BUILD === '1'),
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'chrome130',
    // Production bundle for end users: no source maps, comments or readable
    // source references — only minified hashed assets are shipped in ui/dist.
    sourcemap: false,
    minify: true,
    cssMinify: true,
    reportCompressedSize: false,
    rollupOptions: {
      input: {
        main: 'index.html',
        menu: 'menu.html',
        findbar: 'findbar.html',
        bookmarks: 'bookmarks.html',
      },
    },
  },
})
