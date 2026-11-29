#!/usr/bin/env node
// Makes every icon of the desktop app from the brand files, so that nothing is drawn by hand twice:
//
//   brand/icon.svg  ->  apps/desktop/src-tauri/icons/{32x32,128x128,128x128@2x,icon}.png, icon.ico, icon.icns, linux/grayling-<size>.png,
//                       packaging/msix/Assets/*.png (the Microsoft Store's tiles)
//   brand/tray.svg  ->  apps/desktop/src-tauri/icons/tray/<set>-<look>.png
//                       sets: mac (a black template: macOS tints it), white and black (Windows, for a dark and a light taskbar),
//                             color (Linux: the coloured mark of brand/mark.svg, which shows on any panel)
//                       looks: normal, paused (hollow), busy (a dot: setting up or learning)
//
// Run `npm install && npm run icons` here. The results are committed, so a build needs neither Node nor this script.
// One dependency, @resvg/resvg-js (an SVG renderer with prebuilt binaries); the ICO and ICNS files are written here.
import { Resvg } from '@resvg/resvg-js';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..', '..');
const icons = join(root, 'apps/desktop/src-tauri/icons');
const assets = join(root, 'packaging/msix/Assets');
for (const d of [icons, join(icons, 'tray'), join(icons, 'linux'), assets]) mkdirSync(d, { recursive: true });

const read = (f) => readFileSync(join(root, 'brand', f), 'utf8');
const png = (svg, width, height = width) => {
  const r = new Resvg(svg, { fitTo: { mode: 'width', value: width }, font: { loadSystemFonts: false } });
  const out = r.render();
  if (out.width !== width || out.height !== height) throw new Error(`rendered ${out.width}x${out.height}, wanted ${width}x${height}`);
  return out.asPng();
};
const write = (path, data) => writeFileSync(path, data);

// ---- the app icon -------------------------------------------------------------------------------------------------------------

const iconSvg = read('icon.svg');
/** The inside of an svg file (what is between its outer tags). */
const inner = (svg) => svg.slice(svg.indexOf('>') + 1, svg.lastIndexOf('</svg>'));
/** The icon drawn at `size` pixels in a canvas of `canvas` pixels (macOS wants a margin: the tile is 824 of 1024). */
const framed = (canvas, size) => {
  const o = (canvas - size) / 2;
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${canvas}" height="${canvas}" viewBox="0 0 ${canvas} ${canvas}"><svg x="${o}" y="${o}" width="${size}" height="${size}" viewBox="0 0 64 64">${inner(iconSvg)}</svg></svg>`;
};
const full = (n) => png(iconSvg.replace('<svg ', `<svg width="${n}" height="${n}" `), n);

write(join(icons, '32x32.png'), full(32));
write(join(icons, '128x128.png'), full(128));
write(join(icons, '128x128@2x.png'), full(256));
write(join(icons, 'icon.png'), full(512));
for (const n of [16, 32, 48, 64, 128, 256, 512]) write(join(icons, 'linux', `grayling-${n}.png`), full(n));

/** ICO: PNG-encoded images (Windows Vista and later). */
function ico(sizes) {
  const images = sizes.map((n) => ({ n, data: full(n) }));
  const head = Buffer.alloc(6);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(images.length, 4);
  let offset = 6 + 16 * images.length;
  const dir = images.map(({ n, data }) => {
    const e = Buffer.alloc(16);
    e[0] = n >= 256 ? 0 : n;
    e[1] = n >= 256 ? 0 : n;
    e.writeUInt16LE(1, 4);
    e.writeUInt16LE(32, 6);
    e.writeUInt32LE(data.length, 8);
    e.writeUInt32LE(offset, 12);
    offset += data.length;
    return e;
  });
  return Buffer.concat([head, ...dir, ...images.map((i) => i.data)]);
}
write(join(icons, 'icon.ico'), ico([16, 24, 32, 48, 64, 128, 256]));

/** ICNS: PNG-encoded images, each as `type, length, data`. The tile is drawn at 80% of the canvas, as macOS icons are. */
function icns() {
  const types = [
    ['icp4', 16], ['icp5', 32], ['icp6', 64], ['ic07', 128], ['ic08', 256], ['ic09', 512], ['ic10', 1024],
    ['ic11', 32], ['ic12', 64], ['ic13', 256], ['ic14', 512],
  ];
  const parts = types.map(([t, n]) => {
    const data = png(framed(n, Math.round(n * 0.8)), n);
    const h = Buffer.alloc(8);
    h.write(t, 0, 'ascii');
    h.writeUInt32BE(8 + data.length, 4);
    return Buffer.concat([h, data]);
  });
  const body = Buffer.concat(parts);
  const h = Buffer.alloc(8);
  h.write('icns', 0, 'ascii');
  h.writeUInt32BE(8 + body.length, 4);
  return Buffer.concat([h, body]);
}
write(join(icons, 'icon.icns'), icns());

// ---- the Microsoft Store's tiles ------------------------------------------------------------------------------------------------

for (const [name, n] of [['Square44x44Logo', 44], ['Square71x71Logo', 71], ['Square150x150Logo', 150], ['Square310x310Logo', 310], ['StoreLogo', 50]]) {
  write(join(assets, `${name}.png`), full(n));
}
for (const n of [16, 24, 32, 48, 256]) {
  write(join(assets, `Square44x44Logo.targetsize-${n}.png`), full(n));
  write(join(assets, `Square44x44Logo.targetsize-${n}_altform-unplated.png`), full(n));
}
// The wide tile: the icon in the middle of a dark ground (the colour of the icon's tile).
write(
  join(assets, 'Wide310x150Logo.png'),
  png(`<svg xmlns="http://www.w3.org/2000/svg" width="310" height="150" viewBox="0 0 310 150"><rect width="310" height="150" fill="#12181d"/><svg x="80" y="5" width="140" height="140" viewBox="0 0 64 64">${inner(iconSvg)}</svg></svg>`, 310, 150),
);

// ---- the tray's icons ---------------------------------------------------------------------------------------------------------

const trayInner = inner(read('tray.svg'));
const markInner = inner(read('mark.svg'));
// The tray's viewBox is "4 8 60 50": put it in a square of 64 so that the icon is square, with room at the bottom right for the dot.
const SQUARE = '2 1 64 64';
const DOT = { cx: 58.5, cy: 52, r: 5 };

/** The fish in one colour: filled, or hollow (an outline of the same shapes). */
function tinted(paint, hollow) {
  const rule = hollow
    ? `fill="none" stroke="${paint}" stroke-width="2.4" stroke-linejoin="round"`
    : `fill="${paint}"`;
  return trayInner.replace(/fill="#000"/g, rule);
}

function tray(look, paint) {
  const body = look === 'paused' ? tinted(paint, true) : tinted(paint, false);
  const dot =
    look === 'busy'
      ? `<mask id="m"><rect x="0" y="0" width="80" height="80" fill="#fff"/><circle cx="${DOT.cx}" cy="${DOT.cy}" r="${DOT.r + 2.6}" fill="#000"/></mask><g mask="url(#m)">${body}</g><circle cx="${DOT.cx}" cy="${DOT.cy}" r="${DOT.r}" fill="${paint}"/>`
      : body;
  return `<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="${SQUARE}">${dot}</svg>`;
}

/** The coloured mark (Linux): the turquoise bar and the grey fish; hollow = outlines; busy = a turquoise dot. */
function colour(look) {
  const grey = '#8a98a5';
  const teal = '#14b8a6';
  let body = markInner
    .replace(/<circle[^>]*\/>/, '') // the eye: too small at 22 pixels
    .replace(/fill="#14b8a6"/g, look === 'paused' ? `fill="none" stroke="${teal}" stroke-width="1.6"` : `fill="${teal}"`)
    .replace(/<g fill="#8a98a5">/, look === 'paused' ? `<g fill="none" stroke="${grey}" stroke-width="1.8" stroke-linejoin="round">` : `<g fill="${grey}">`);
  // brand/mark.svg's own box is "6 10 56 45"; the square puts it in the middle.
  const box = '3 3.5 62 62';
  if (look === 'busy') {
    body = `<mask id="m"><rect x="0" y="0" width="80" height="80" fill="#fff"/><circle cx="58" cy="54" r="7.6" fill="#000"/></mask><g mask="url(#m)">${body}</g><circle cx="58" cy="54" r="5" fill="#2dd4bf"/>`;
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="${box}">${body}</svg>`;
}

for (const look of ['normal', 'paused', 'busy']) {
  write(join(icons, 'tray', `mac-${look}.png`), png(tray(look, '#000'), 64));
  write(join(icons, 'tray', `white-${look}.png`), png(tray(look, '#f2f5f7'), 64));
  write(join(icons, 'tray', `black-${look}.png`), png(tray(look, '#1b1b1b'), 64));
  write(join(icons, 'tray', `color-${look}.png`), png(colour(look), 64));
}
console.log('icons written to apps/desktop/src-tauri/icons and packaging/msix/Assets');
