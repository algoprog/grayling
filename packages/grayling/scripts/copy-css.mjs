// The default look goes next to the compiled code (tsc does not copy it).
import { copyFileSync, mkdirSync } from 'node:fs';
mkdirSync('dist/web', { recursive: true });
copyFileSync('src/web/style.css', 'dist/web/style.css');
