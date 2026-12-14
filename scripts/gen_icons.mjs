import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const rootDir = path.resolve(__dirname, '..');
const outDir = path.join(rootDir, 'apps', 'desktop', 'src-tauri', 'icons');
const stageDir = path.join(outDir, '_ico_stage');
const psScript = path.join(__dirname, 'gen_brand_assets.ps1');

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

if (process.platform === 'win32') {
  execFileSync('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', psScript, '-RootDir', rootDir], {
    stdio: 'inherit',
  });
} else {
  console.warn('Non-Windows host detected: skipping PowerShell asset generation and packing existing staged PNGs if present.');
}

const icoSizes = [16, 24, 32, 48, 64, 128, 256];
const frames = icoSizes.map((size) => {
  const filePath = path.join(stageDir, `ico-${size}.png`);
  if (!fs.existsSync(filePath)) {
    throw new Error(`Missing staged ICO PNG frame: ${filePath}`);
  }
  return { size, png: fs.readFileSync(filePath) };
});

fs.writeFileSync(path.join(outDir, 'icon.ico'), encodeIco(frames));
fs.rmSync(stageDir, { recursive: true, force: true });
console.log('Packed Oto multi-size icon.ico in', outDir);
