<img src="assets/banner.png" alt="WebFerry. Switch browsers, stay signed in." width="100%">

When you switch browsers, you have to sign in to every site again. WebFerry copies the cookies and site data from your old browser to the new one, so you open it and you're still signed in.

It works between Firefox, Chrome, Brave, Edge, Zen, Vivaldi, Opera and [a few others](#browsers), on Windows, macOS and Linux. Everything stays on your computer.

## Download

| System | File |
| --- | --- |
| Windows | [WebFerry_0.5.0_x64-setup.exe](https://github.com/MyKoo69/webferry/releases/download/v0.5.0/WebFerry_0.5.0_x64-setup.exe) |
| macOS (Apple Silicon) | [WebFerry_0.5.0_aarch64.dmg](https://github.com/MyKoo69/webferry/releases/download/v0.5.0/WebFerry_0.5.0_aarch64.dmg) |
| Linux | [WebFerry_0.5.0_amd64.deb](https://github.com/MyKoo69/webferry/releases/download/v0.5.0/WebFerry_0.5.0_amd64.deb) or [WebFerry_0.5.0_amd64.AppImage](https://github.com/MyKoo69/webferry/releases/download/v0.5.0/WebFerry_0.5.0_amd64.AppImage) |

If you're leaving Chrome, Edge or Brave on Windows, get [the extension](https://github.com/MyKoo69/webferry/releases/latest/download/webferry-extension.zip) too and [follow these steps](extension/README.md). Those three lock their cookies, and the app can't read them on its own.

The app isn't signed yet, so you'll get a warning the first time you open it. On Windows, click "More info", then "Run anyway". On macOS, try to open it once, then go to System Settings > Privacy & Security and click "Open Anyway".

## How to use it

<img src="assets/app.png" alt="The WebFerry window, ready to move everything from Firefox to Brave" width="820">

1. Install your new browser, open it once, then close it.
2. Open WebFerry. Pick your old browser on the left and the new one on the right.
3. Untick anything you don't want to bring.
4. Click "Transfer". When it's done, open your new browser.

If the new browser already has data for the same sites, it gets replaced and there's no backup. "Try it first" checks everything without changing anything.

Passwords, bookmarks and history aren't copied. Your new browser can import those itself. A few sites, like banks, will still ask you to sign in again.

## Browsers

Firefox, Zen, LibreWolf, Floorp, Waterfox, Chrome, Brave, Edge, Opera, Vivaldi and Helium. Also Opera GX on Windows and macOS, Chromium on macOS and Linux, and Arc on macOS.

From one Firefox-based browser to another (Firefox to Zen, for example), only the sign-ins can be moved for now.

## Is it safe?

Anyone who has your cookies can get into your accounts, so check before you trust a tool like this one. All the code is here, GitHub [builds the downloads](https://github.com/MyKoo69/webferry/actions) from it, and the app never uses the internet. More in [PRIVACY.md](PRIVACY.md).

## Command line

There's also a version for the terminal: [Windows](https://github.com/MyKoo69/webferry/releases/latest/download/webferry-windows-x86_64.exe), [macOS](https://github.com/MyKoo69/webferry/releases/latest/download/webferry-macos-arm64), [Linux](https://github.com/MyKoo69/webferry/releases/latest/download/webferry-linux-x86_64).

```
webferry --list
webferry --from firefox --to brave
webferry --from firefox --to brave --domains github.com,reddit.com --dry-run
```

`--dry-run` checks everything without writing anything. The messages are only in French for now.

## Building it yourself

You need [Rust](https://rustup.rs), and [these packages](https://tauri.app/start/prerequisites/#linux) if you're on Linux.

```
git clone https://github.com/MyKoo69/webferry
cd webferry
cargo build --release -p webferry-gui
```

The app ends up in `target/release`. For the terminal version, run `cargo build --release` instead.

[MIT license](LICENSE)
