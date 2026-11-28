# DATABEND

DATABEND is an experimental Electron desktop app for audio glitching, slicing, and wave-style processing. It loads local files, lets you work with transient slices and loop regions, and exports finished audio as WAV.

It also runs in the browser: **[databend.spacekidlabs.com](https://databend.spacekidlabs.com)**. The online version and the desktop app are built from the same files in this repo.

## What It Does

- Load audio from your computer
- Edit waveforms with loop, slice, track, and history controls
- Apply a wide set of glitch, spectral, granular, and wavelet-style processors
- Export finished audio or drag clips into a DAW
- Package the desktop app with Electron Builder

## Getting Started

### Requirements

- Node.js 18 or newer
- npm

### Install

```bash
npm install
```

### Run

```bash
npm start
```

### Package

```bash
npm run build
```

The packaged output is written to `dist/`.

This builds `DATABEND-<version>-arm64.dmg` (Apple Silicon) and `DATABEND-<version>-x64.dmg` (Intel). The apps are ad-hoc signed, not notarized.

### Release

Pushing a version tag builds both .dmg files on GitHub Actions and publishes them as a GitHub Release (`.github/workflows/release.yml`):

1. Set `version` in `package.json` and commit.
2. Tag the commit with release notes in the tag message, one change per line, and push the tag:

```bash
git tag -a v1.2.0 -m "- Added ...
- Fixed ..."
git push origin v1.2.0
```

The tag must match the `package.json` version. The download page on [spacekidlabs.com](https://spacekidlabs.com/download) shows the latest release on its next build.

### DATABEND online

The web version is built from the same `index.html`, `app.js`, styles and workers as the desktop app (`npm run build:web` copies them into `web-dist/`, using the file list in `package.json` `build.files` minus the Electron-only files). Every push to `main` deploys it to [databend.spacekidlabs.com](https://databend.spacekidlabs.com) through Cloudflare Workers Builds (`wrangler.jsonc`). So:

- **Updates:** push to `main`, and the online version updates within a couple of minutes.
- **Releases:** bump `version` and push a tag as above. The online version shows the new number (`/version.json`) as soon as the commit is on `main`, and the desktop `.dmg` files are published from the tag.

## Project Structure

- `main.js`, `preload.js`: Electron shell and secure IPC bridge
- `app.js`: Main application logic
- `index.html`, `styles.css`: Primary UI
- `splash.html`, `splash-preload.js`: Launch splash screen
- `*Worker.js`: Audio-processing workers
- `build/icon.png`: App icon used by Electron
- `waveset-k-means-quantizer/`: Separate audio-analysis prototype
- `scripts/build-web.mjs`, `wrangler.jsonc`: DATABEND online build and hosting

## Repo Hygiene

- Generated folders such as `dist/`, `node_modules/`, and local virtual environments are ignored.
- The repository keeps the source tree and packaging inputs only, so the Git history stays readable.
- The retired VST host experiment has been removed from the published project tree.

## Status

This project is experimental, but the repository is maintained in a clean, publishable state for GitHub.
