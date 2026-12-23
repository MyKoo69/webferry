<p align="center">
  <img src="assets/banner.png" alt="WebFerry — Switch browsers. Stay signed in." width="100%" />
</p>

<p align="center">
  <a href="https://github.com/MyKoo69/webferry/releases/latest"><img src="https://img.shields.io/github/v/release/MyKoo69/webferry?style=flat-square&color=7c3aed" alt="Latest release" /></a>
  <a href="https://github.com/MyKoo69/webferry/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/MyKoo69/webferry/ci.yml?style=flat-square&label=build" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-10b981?style=flat-square" alt="MIT License" /></a>
</p>

Move your **cookies**, **`localStorage`**, and **`IndexedDB`** (including files/Blobs) directly between Firefox-based and Chromium-based browsers. Everything runs locally on your machine — no cloud, no account, no browser automation.

## Download

Grab the latest binary from [Releases](https://github.com/MyKoo69/webferry/releases/latest) (Windows, macOS, Linux) — all binaries are built directly by GitHub Actions.

> **Windows SmartScreen:** the `.exe` isn't code-signed yet, so Windows may show a warning on first run (*More info → Run anyway*), or you can build it yourself below.

## Usage

Close your target browser, then run `webferry` for the interactive interface, or use the CLI directly:

```bash
# List detected browser profiles
webferry --list

# Migrate everything between any two browsers
webferry --from firefox --to brave
webferry --from helium --to firefox

# Only migrate specific sites
webferry --from firefox --to chrome --domains chatgpt.com,claude.ai
```

### Supported browsers
- **Gecko:** Firefox, Zen, LibreWolf, Floorp, Waterfox
- **Chromium:** Chrome, Brave, Edge, Opera, Opera GX, Vivaldi, Helium, Arc, Chromium

### Note on Chrome / Edge / Brave on Windows
Firefox → Chromium, macOS, Linux, and all `localStorage` / `IndexedDB` transfers work with **just the binary**.

On Windows, Chrome, Edge, and Brave lock their session cookies with App-Bound Encryption (`v20`). To transfer those cookies too without re-logging in:
- Install the **WebFerry Companion** extension (`extension/`) and link it once with `webferry --install-native-host --extension-id <ID>` (no terminal or token needed after that), **or**
- Pass a standard JSON / Netscape export: `webferry --from chrome --to firefox --cookies-file cookies.json`.

*(Sites using hardware TPM-bound DBSC sessions may still ask you to sign in once on the new browser.)*

## Build from source

Requires [Rust](https://rustup.rs/):

```bash
git clone https://github.com/MyKoo69/webferry.git
cd webferry
cargo build --release
```

## Privacy & License

WebFerry makes zero network requests and sends nothing anywhere — see [PRIVACY.md](PRIVACY.md). Licensed under [MIT](LICENSE).
