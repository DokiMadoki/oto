import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const outDir = 'C:\\Users\\Vikash\\.gemini\\antigravity\\scratch\\voice-flow\\apps\\desktop\\src-tauri\\icons';
fs.mkdirSync(outDir, { recursive: true });

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c ^= buf[i];
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (c & 1 ? 0xedb88320 : 0);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const t = Buffer.from(type, 'ascii');
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([t, data])), 0);
  return Buffer.concat([len, t, data, crc]);
}

function encodePng(width, height, rgba) {
  const raw = Buffer.alloc((width * 4 + 1) * height);
  for (let y = 0; y < height; y++) {
    const rowStart = y * (width * 4 + 1);
    raw[rowStart] = 0;
    rgba.copy(raw, rowStart + 1, y * width * 4, (y + 1) * width * 4);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  const idat = zlib.deflateSync(raw, { level: 9 });
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk('IHDR', ihdr),
    chunk('IDAT', idat),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

function distToSegment(px, py, x1, y1, x2, y2) {
  const dx = x2 - x1;
  const dy = y2 - y1;
  const len2 = dx * dx + dy * dy;
  if (len2 === 0) return Math.hypot(px - x1, py - y1);
  const t = Math.max(0, Math.min(1, ((px - x1) * dx + (py - y1) * dy) / len2));
  return Math.hypot(px - (x1 + t * dx), py - (y1 + t * dy));
}

function lerp(a, b, t) {
  return a + (b - a) * t;
}

function renderIcon(size) {
  const buf = Buffer.alloc(size * size * 4);
  const cx = size / 2;
  const cy = size / 2;
  const corner = size * 0.24;
  const margin = size * 0.05;

  // Sample points along a graceful dusk sine wave across the icon
  const wavePts = [];
  const steps = 40;
  for (let i = 0; i <= steps; i++) {
    const u = i / steps;
    const wx = lerp(size * 0.16, size * 0.84, u);
    const env = Math.sin(u * Math.PI);
    const wy = cy + Math.sin(u * Math.PI * 2.2) * size * 0.19 * env;
    wavePts.push([wx, wy]);
  }

  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const px = x + 0.5;
      const py = y + 0.5;
      const qx = Math.abs(px - cx) - (size / 2 - margin - corner);
      const qy = Math.abs(py - cy) - (size / 2 - margin - corner);
      const sdf =
        Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) +
        Math.min(Math.max(qx, qy), 0) -
        corner;

      const idx = (y * size + x) * 4;
      if (sdf > 0.75) {
        buf[idx] = 0;
        buf[idx + 1] = 0;
        buf[idx + 2] = 0;
        buf[idx + 3] = 0;
        continue;
      }

      const edgeAlpha = sdf > -0.75 ? Math.max(0, Math.min(1, 0.75 - sdf)) : 1;

      // Moonlit Engawa midnight-indigo tile (#131722 -> #1e2436) with warm dusk blush
      const v = y / size;
      let r, g, b;
      if (v < 0.72) {
        const k = v / 0.72;
        r = lerp(19, 30, k);
        g = lerp(23, 36, k);
        b = lerp(34, 54, k);
      } else {
        const k = (v - 0.72) / 0.28;
        r = lerp(30, 66, k);
        g = lerp(36, 40, k);
        b = lerp(54, 42, k);
      }

      // Soft glowing full moon orb (#faf0d7) in upper-right
      const dMoon = Math.hypot(px - size * 0.74, py - size * 0.26);
      const moonHalo = Math.max(0, 1 - dMoon / (size * 0.22));
      if (moonHalo > 0) {
        r = lerp(r, 250, moonHalo * 0.24);
        g = lerp(g, 232, moonHalo * 0.22);
        b = lerp(b, 195, moonHalo * 0.18);
      }
      const dStar = dMoon - size * 0.068;
      if (dStar < 0.8) {
        const blend = dStar < -0.8 ? 1 : Math.max(0, 0.8 - dStar);
        r = lerp(r, 250, blend);
        g = lerp(g, 240, blend);
        b = lerp(b, 215, blend);
      }

      // Warm honey-gold to sunset-amber soundwave ribbon (#e5b567 -> #f08843)
      let minWaveDist = 1e9;
      for (let i = 0; i < wavePts.length - 1; i++) {
        const d = distToSegment(
          px,
          py,
          wavePts[i][0],
          wavePts[i][1],
          wavePts[i + 1][0],
          wavePts[i + 1][1]
        );
        if (d < minWaveDist) minWaveDist = d;
      }

      const strokeW = Math.max(1.25, size * 0.044);
      // Soft amber halo around ribbon
      const halo = Math.max(0, 1 - minWaveDist / (strokeW * 2.8));
      if (halo > 0) {
        r = lerp(r, 235, halo * 0.34);
        g = lerp(g, 162, halo * 0.30);
        b = lerp(b, 86, halo * 0.24);
      }
      const dStroke = minWaveDist - strokeW;
      if (dStroke < 0.75) {
        const blend = dStroke < -0.75 ? 1 : Math.max(0, 0.75 - dStroke);
        const u = Math.max(0, Math.min(1, px / size));
        const cr = lerp(229, 240, u);
        const cg = lerp(181, 136, u);
        const cb = lerp(103, 67, u);
        r = lerp(r, cr, blend);
        g = lerp(g, cg, blend);
        b = lerp(b, cb, blend);
      }

      buf[idx] = Math.round(r);
      buf[idx + 1] = Math.round(g);
      buf[idx + 2] = Math.round(b);
      buf[idx + 3] = Math.round(edgeAlpha * 255);
    }
  }
  return encodePng(size, size, buf);
}

function encodeIco(pngBuffersWithSizes) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(pngBuffersWithSizes.length, 4);

  let offset = 6 + pngBuffersWithSizes.length * 16;
  const entries = [];
  const dataParts = [];

  for (const { size, png } of pngBuffersWithSizes) {
    const entry = Buffer.alloc(16);
    entry[0] = size >= 256 ? 0 : size;
    entry[1] = size >= 256 ? 0 : size;
    entry.writeUInt16LE(1, 4);
    entry.writeUInt16LE(32, 6);
    entry.writeUInt32LE(png.length, 8);
    entry.writeUInt32LE(offset, 12);
    offset += png.length;
    entries.push(entry);
    dataParts.push(png);
  }

  return Buffer.concat([header, ...entries, ...dataParts]);
}

const p16 = renderIcon(16);
const p32 = renderIcon(32);
const p48 = renderIcon(48);
const p128 = renderIcon(128);
const p256 = renderIcon(256);

fs.writeFileSync(path.join(outDir, '32x32.png'), p32);
fs.writeFileSync(path.join(outDir, '128x128.png'), p128);
fs.writeFileSync(path.join(outDir, '128x128@2x.png'), p256);
fs.writeFileSync(path.join(outDir, 'icon.png'), p256);
fs.writeFileSync(path.join(outDir, 'tray.png'), p32);
fs.writeFileSync(
  path.join(outDir, 'icon.ico'),
  encodeIco([
    { size: 16, png: p16 },
    { size: 32, png: p32 },
    { size: 48, png: p48 },
    { size: 256, png: p256 },
  ])
);
console.log('Generated Oto icons in', outDir);
