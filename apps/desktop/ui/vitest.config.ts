import { defineConfig } from 'vitest/config';
import { fileURLToPath } from 'node:url';

const pkg = (p: string) => fileURLToPath(new URL(`../../../packages/grayling/src/${p}`, import.meta.url));

export default defineConfig({
  resolve: {
    alias: [
      { find: /^grayling\/web\/style\.css$/, replacement: pkg('web/style.css') },
      { find: /^grayling\/web$/, replacement: pkg('web/index.ts') },
      { find: /^grayling$/, replacement: pkg('index.ts') },
    ],
  },
  oxc: { jsx: { runtime: 'automatic', importSource: 'preact' } },
  test: { include: ['test/**/*.test.ts'], environment: 'node', testTimeout: 90000, hookTimeout: 90000 },
});
