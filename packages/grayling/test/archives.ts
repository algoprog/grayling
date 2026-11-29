// Small tar.gz and zip makers for the tests (the product reads them with Node's zlib only).
import { createHash } from 'node:crypto';
import { deflateRawSync, gzipSync } from 'node:zlib';

export interface FileSpec {
  name: string;
  data: Buffer;
}

function octal(n: number, width: number): Buffer {
  return Buffer.from(n.toString(8).padStart(width - 1, '0') + '\0');
}

export function tarHeader(name: string, size: number, type = '0', prefix = ''): Buffer {
  const h = Buffer.alloc(512);
  h.write(name, 0, 100);
  octal(0o755, 8).copy(h, 100);
  octal(0, 8).copy(h, 108);
  octal(0, 8).copy(h, 116);
  octal(size, 12).copy(h, 124);
  octal(0, 12).copy(h, 136);
  h.fill(0x20, 148, 156);
  h.write(type, 156);
  h.write('ustar\0', 257);
  h.write('00', 263);
  h.write(prefix, 345, 155);
  let sum = 0;
  for (const b of h) sum += b;
  Buffer.from(sum.toString(8).padStart(6, '0') + '\0 ').copy(h, 148);
  return h;
}

const pad = (b: Buffer) => Buffer.concat([b, Buffer.alloc((512 - (b.length % 512)) % 512)]);

/** A .tar.gz of files; `pax` writes each name as a pax header (a long path) too. */
export function tarGz(files: FileSpec[], o: { pax?: boolean } = {}): Buffer {
  const parts: Buffer[] = [];
  for (const f of files) {
    if (o.pax) {
      const rec = ` path=${f.name}\n`;
      const line = `${String(rec.length + String(rec.length).length)}${rec}`;
      parts.push(tarHeader('PaxHeader', Buffer.byteLength(line), 'x'), pad(Buffer.from(line)));
      parts.push(tarHeader('short', f.data.length), pad(f.data));
    } else parts.push(tarHeader(f.name.slice(-100), f.data.length), pad(f.data));
  }
  parts.push(Buffer.alloc(1024));
  return gzipSync(Buffer.concat(parts));
}

function crc32(b: Buffer): number {
  let c = ~0;
  for (const x of b) {
    c ^= x;
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
  }
  return ~c >>> 0;
}

/** A .zip of files, each deflated (or stored with `stored`). */
export function zip(files: FileSpec[], o: { stored?: boolean } = {}): Buffer {
  const local: Buffer[] = [];
  const central: Buffer[] = [];
  let offset = 0;
  for (const f of files) {
    const name = Buffer.from(f.name);
    const data = o.stored ? f.data : deflateRawSync(f.data);
    const method = o.stored ? 0 : 8;
    const h = Buffer.alloc(30);
    h.writeUInt32LE(0x04034b50, 0);
    h.writeUInt16LE(20, 4);
    h.writeUInt16LE(method, 8);
    h.writeUInt32LE(crc32(f.data), 14);
    h.writeUInt32LE(data.length, 18);
    h.writeUInt32LE(f.data.length, 22);
    h.writeUInt16LE(name.length, 26);
    local.push(h, name, data);
    const c = Buffer.alloc(46);
    c.writeUInt32LE(0x02014b50, 0);
    c.writeUInt16LE(20, 4);
    c.writeUInt16LE(20, 6);
    c.writeUInt16LE(method, 10);
    c.writeUInt32LE(crc32(f.data), 16);
    c.writeUInt32LE(data.length, 20);
    c.writeUInt32LE(f.data.length, 24);
    c.writeUInt16LE(name.length, 28);
    c.writeUInt32LE(offset, 42);
    central.push(c, name);
    offset += 30 + name.length + data.length;
  }
  const cd = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(files.length, 8);
  end.writeUInt16LE(files.length, 10);
  end.writeUInt32LE(cd.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...local, cd, end]);
}

export const sha256 = (b: Buffer) => createHash('sha256').update(b).digest('hex');
