import { fileURLToPath } from 'node:url';
import { defineConfig, type Plugin } from 'vite';

const pkg = (p: string) => fileURLToPath(new URL(`../../../packages/grayling/src/${p}`, import.meta.url));

/**
 * The app's web view freezes Object.prototype (`freezePrototype` of tauri.conf.json), and then `Signal.prototype.valueOf = …` of
 * @preact/signals-core throws ("Attempted to assign to readonly property"): an assignment to an own property of a prototype that an inherited
 * read-only property stands behind. The same two lines are made with defineProperty instead, which does not mind. If the library changes so that
 * the pattern is not found, the build says so (and test/browser.test.ts runs the pages with a frozen Object.prototype).
 */
function frozenPrototypeSafe(): Plugin {
  const re = /(\b\w+)\.prototype\.(valueOf|toString)=(function\(\)\{[^}]*\})/g;
  return {
    name: 'frozen-prototype-safe',
    transform(code, id) {
      if (!/[\\/]@preact[\\/]signals-core[\\/]dist[\\/]signals-core\.module\.js$/.test(id)) return null;
      let n = 0;
      const out = code.replace(re, (_m, cls: string, name: string, fn: string) => (n++, `Object.defineProperty(${cls}.prototype,'${name}',{value:${fn},writable:true,configurable:true})`));
      if (n !== 2) this.error(`@preact/signals-core: expected 2 assignments to valueOf/toString, found ${n}`);
      return { code: out, map: null };
    },
  };
}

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
  plugins: [frozenPrototypeSafe()],
  oxc: { jsx: { runtime: 'automatic', importSource: 'preact' } },
  build: { outDir: 'dist', emptyOutDir: true, target: 'es2022', cssCodeSplit: false, assetsInlineLimit: 0, sourcemap: false },
  server: { port: 5173, fs: { allow: ['../../..'] } },
  preview: { port: 4173 },
});
