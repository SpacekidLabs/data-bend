// Builds DATABEND online (https://databend.spacekidlabs.com) from the same files as the desktop app.
//
// The file list comes from "build.files" in package.json (what electron-builder packs into the app),
// minus the Electron-only files. So the web and desktop versions always run the same index.html,
// app.js, styles and workers, and a file added for the desktop app reaches the web version too.
//
// Usage: npm run build:web   (writes web-dist/, which wrangler.jsonc serves)
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';

const ELECTRON_ONLY = new Set([
  'main.js',
  'preload.js',
  'splash.html',
  'splash-preload.js',
  'splash-logo.png',
  'build/icon.png',
]);

const pkg = JSON.parse(readFileSync('package.json', 'utf8'));
const files = pkg.build.files.filter((f) => !ELECTRON_ONLY.has(f));

rmSync('web-dist', { recursive: true, force: true });
mkdirSync('web-dist');
for (const f of files) cpSync(f, `web-dist/${f}`);

// The version the online app is running, the same number as the desktop release.
writeFileSync('web-dist/version.json', JSON.stringify({ version: pkg.version }) + '\n');

console.log(`web-dist/: ${files.join(', ')}, version.json (v${pkg.version})`);
