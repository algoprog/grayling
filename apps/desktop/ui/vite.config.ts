import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';

const pkg = (p: string) => fileURLToPath(new URL(`../../../packages/grayling/src/${p}`, import.meta.url));

// Static files with relative paths, for the app's own protocol. The text-box code is the repository's own package, taken from
// its source so that a clean checkout needs no build of it first.
export default defineConfig({
  base: './',
  resolve: {
    alias: [
      { find: /^grayling\/web\/style\.css$/, replacement: pkg('web/style.css') },
      { find: /^grayling\/web$/, replacement: pkg('web/index.ts') },
      { find: /^grayling$/, replacement: pkg('index.ts') },
    ],
  },
  oxc: { jsx: { runtime: 'automatic', importSource: 'preact' } },
  build: { outDir: 'dist', emptyOutDir: true, target: 'es2022', cssCodeSplit: false, assetsInlineLimit: 0, sourcemap: false },
  server: { port: 5173, fs: { allow: ['../../..'] } },
  preview: { port: 4173 },
});
