<p align="center">
  <img src="assets/banner.png" alt="WebFerry — Switch browsers. Stay signed in." width="100%" />
</p>

<p align="center">
  <a href="https://github.com/MyKoo69/webferry/releases/latest"><img src="https://img.shields.io/github/v/release/MyKoo69/webferry?style=flat-square&color=7c3aed" alt="Latest release" /></a>
  <a href="https://github.com/MyKoo69/webferry/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/MyKoo69/webferry/ci.yml?style=flat-square&label=build" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-10b981?style=flat-square" alt="MIT License" /></a>
</p>

Move your **cookies**, **`localStorage`**, and **`IndexedDB`** (including files and Blobs) directly between Firefox-based and Chromium-based browsers. Everything runs locally on your machine — no cloud, no account.

## Download

Grab the latest build from [Releases](https://github.com/MyKoo69/webferry/releases/latest) (Windows, macOS, Linux — built directly by GitHub Actions):

- **WebFerry app** (`WebFerry_…-setup.exe`, `.dmg`, `.AppImage`, `.deb`): desktop window, nothing to type.
- **`webferry` CLI** (`webferry-windows-x86_64.exe`, `webferry-macos-arm64`, `webferry-linux-x86_64`): command-line binary.
- **Browser extension** (`webferry-extension.zip`): optional companion for Chrome / Edge / Brave on Windows.

> **First launch:** binaries aren't code-signed yet. On Windows, click *More info → Run anyway*. On macOS, allow it under *System Settings → Privacy & Security*.

<p align="center">
  <img src="assets/preview.png" alt="WebFerry browser selection" width="82%" />
</p>

## Usage

### Desktop app

1. Pick the browser you're leaving and the one you're moving to.
2. Choose what to bring and uncheck any sites you want to skip.
3. Close the target browser and click **Transfer** (or **Try it first** for a dry run).

### Command line

```bash
webferry --list
webferry --from firefox --to brave
webferry --from helium --to firefox --domains chatgpt.com,claude.ai
```

### Supported browsers
- **Gecko:** Firefox, Zen, LibreWolf, Floorp, Waterfox
- **Chromium:** Chrome, Brave, Edge, Opera, Opera GX, Vivaldi, Helium, Arc, Chromium

### Chrome, Edge & Brave on Windows
Firefox → Chromium, macOS, Linux, and all `localStorage` / `IndexedDB` transfers work with **just the app**.

On Windows, Chrome, Edge, and Brave lock their session cookies with App-Bound Encryption (`v20`). To transfer those cookies too:
- Install the **WebFerry** browser extension, open the WebFerry app, and click **Extension → Link**.
- Or pick a JSON / Netscape cookie export (**Use a cookie file…** in the app, or `--cookies-file cookies.json` in the CLI).

*(Sites using hardware TPM-bound DBSC sessions may still ask you to sign in once on the new browser.)*

## Build from source

Requires [Rust](https://rustup.rs/):

```bash
git clone https://github.com/MyKoo69/webferry.git
cd webferry
cargo build --release                   # CLI
cargo build --release -p webferry-gui   # Desktop app
```

On Linux, the desktop app needs the [Tauri system packages](https://tauri.app/start/prerequisites/#linux).

## Privacy & License

WebFerry makes zero network requests and sends nothing anywhere — see [PRIVACY.md](PRIVACY.md). Licensed under [MIT](LICENSE).
