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
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'chrome130',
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
