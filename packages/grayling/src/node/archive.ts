/** Reading the one file we want out of a `.tar.gz` or a `.zip`, with Node's own zlib (no dependencies). */
import { gunzipSync, inflateRawSync } from 'node:zlib';
import { GraylingError } from './errors.js';

const MAX_OUT = 512 * 1024 * 1024;
const base = (name: string): string => name.slice(name.lastIndexOf('/') + 1);

/** The contents of the first file named `want` (anywhere in the archive) of a `.tar.gz` made by `tar` (ustar, pax or GNU). */
export function fromTarGz(archive: Buffer, want: string): Buffer {
  let tar: Buffer;
  try {
    tar = gunzipSync(archive, { maxOutputLength: MAX_OUT });
  } catch (e) {
    throw new GraylingError('unpack', `the archive is not a valid .tar.gz: ${(e as Error).message}`);
  }
  let off = 0;
  let longName: string | undefined;
  const text = (b: Buffer) => {
    const z = b.indexOf(0);
    return b.toString('utf8', 0, z < 0 ? b.length : z);
  };
  while (off + 512 <= tar.length) {
    const h = tar.subarray(off, off + 512);
    if (h.every((b) => b === 0)) break;
    // The header's checksum: the sum of its bytes with the checksum field read as spaces.
    let sum = 0;
    for (let i = 0; i < 512; i++) sum += i >= 148 && i < 156 ? 32 : h[i];
    const stored = parseInt(text(h.subarray(148, 156)).trim() || 'x', 8);
    if (sum !== stored) throw new GraylingError('unpack', 'the .tar.gz has a damaged header');
    const sizeField = h.subarray(124, 136);
    if (sizeField[0] & 0x80) throw new GraylingError('unpack', 'the .tar.gz holds a file too large to read');
    const size = parseInt(text(sizeField).trim() || '0', 8);
    const type = String.fromCharCode(h[156] || 48);
    const data = tar.subarray(off + 512, off + 512 + size);
    off += 512 + Math.ceil(size / 512) * 512;
    if (type === 'L') {
      longName = text(data);
      continue;
    }
    if (type === 'x' || type === 'g') {
      const m = /(?:^|\n)\d+ path=([^\n]*)\n/.exec(data.toString('utf8'));
      if (type === 'x' && m) longName = m[1];
      continue;
    }
    let name = text(h.subarray(0, 100));
    if (text(h.subarray(257, 262)) === 'ustar') {
      const prefix = text(h.subarray(345, 500));
      if (prefix) name = `${prefix}/${name}`;
    }
    if (longName !== undefined) {
      name = longName;
      longName = undefined;
    }
    if ((type === '0' || type === '7') && base(name) === want) {
      if (data.length < size) throw new GraylingError('unpack', 'the .tar.gz ends too soon');
      return Buffer.from(data);
    }
  }
  throw new GraylingError('unpack', `the archive does not hold ${want}`);
}

/** The contents of the first file named `want` (anywhere in the archive) of a `.zip` (stored or deflated; no zip64). */
export function fromZip(zip: Buffer, want: string): Buffer {
  let eocd = -1;
  for (let i = zip.length - 22; i >= Math.max(0, zip.length - 22 - 0xffff); i--) {
    if (zip.readUInt32LE(i) === 0x06054b50) {
      eocd = i;
      break;
    }
  }
  if (eocd < 0) throw new GraylingError('unpack', 'the archive is not a valid .zip');
  const count = zip.readUInt16LE(eocd + 10);
  let p = zip.readUInt32LE(eocd + 16);
  for (let n = 0; n < count; n++) {
    if (p + 46 > zip.length || zip.readUInt32LE(p) !== 0x02014b50) throw new GraylingError('unpack', 'the .zip has a damaged directory');
    const method = zip.readUInt16LE(p + 10);
    const csize = zip.readUInt32LE(p + 20);
    const usize = zip.readUInt32LE(p + 24);
    const nameLen = zip.readUInt16LE(p + 28);
    const extraLen = zip.readUInt16LE(p + 30);
    const commentLen = zip.readUInt16LE(p + 32);
    const local = zip.readUInt32LE(p + 42);
    const name = zip.toString('utf8', p + 46, p + 46 + nameLen);
    p += 46 + nameLen + extraLen + commentLen;
    if (name.endsWith('/') || base(name) !== want) continue;
    if (csize === 0xffffffff || usize === 0xffffffff || local === 0xffffffff) throw new GraylingError('unpack', 'zip64 archives are not supported');
    if (usize > MAX_OUT) throw new GraylingError('unpack', 'the .zip holds a file too large to read');
    if (zip.readUInt32LE(local) !== 0x04034b50) throw new GraylingError('unpack', 'the .zip has a damaged entry');
    const start = local + 30 + zip.readUInt16LE(local + 26) + zip.readUInt16LE(local + 28);
    const raw = zip.subarray(start, start + csize);
    if (method === 0) return Buffer.from(raw);
    if (method === 8) {
      try {
        return inflateRawSync(raw, { maxOutputLength: MAX_OUT });
      } catch (e) {
        throw new GraylingError('unpack', `the .zip entry is damaged: ${(e as Error).message}`);
      }
    }
    throw new GraylingError('unpack', `the .zip entry is packed in a way that is not supported (method ${method})`);
  }
  throw new GraylingError('unpack', `the archive does not hold ${want}`);
}
