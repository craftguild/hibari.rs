import { execFileSync } from 'node:child_process';
import { appendFileSync, copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { build } from 'esbuild';

mkdirSync('.generated', { recursive: true });
mkdirSync('.craftguild', { recursive: true });
const wasm = join(
  process.env.CRAFTGUILD_TARGET_DIR ?? 'target',
  'wasm32-unknown-unknown',
  process.env.CRAFTGUILD_PROFILE ?? 'release',
  'hibari_eq_wasm.wasm',
);
const sbom = readFileSync('.craftguild/hibari-eq-wasm/bom.json');
if (!readFileSync(wasm).includes(sbom)) throw new Error('The EQ module must contain its verified SBOM.');
copyFileSync(wasm, '.generated/eq.wasm');
execFileSync('node_modules/.bin/tailwindcss', [
  '-i', 'web/style.css', '-o', '.generated/style.css', '--minify',
], { stdio: 'inherit' });
copyFileSync(
  'node_modules/@fontsource-variable/ibm-plex-sans/files/ibm-plex-sans-latin-wght-normal.woff2',
  '.generated/ibm-plex-sans.woff2',
);
const plex = 'node_modules/@fontsource/ibm-plex-sans-jp';
const japanese = readFileSync(join(plex, '600.css'), 'utf8').replace(/@font-face\s*\{[^}]+\}/g, face => {
  const file = face.match(/\.\/files\/(ibm-plex-sans-jp-(?:japanese|extra)-[\w-]+\.woff2)/)?.[1];
  if (!file) return '';
  copyFileSync(join(plex, 'files', file), join('.generated', file));
  return face.replace('./files/', '/fonts/');
});
if (!japanese.trim()) throw new Error('Missing IBM Plex Sans JP faces.');
appendFileSync('.generated/style.css', japanese);

const result = await build({
  entryPoints: { app: 'web/app.tsx', 'eq-worklet': 'web/eq-worklet.ts' },
  outdir: '.generated',
  bundle: true,
  format: 'esm',
  target: 'es2022',
  jsx: 'automatic',
  minify: true,
  metafile: true,
  legalComments: 'eof',
  define: { 'process.env.NODE_ENV': '"production"' },
});
writeFileSync('.craftguild/web-metafile.json', JSON.stringify(result.metafile, null, 2));
