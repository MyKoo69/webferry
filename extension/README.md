# WebFerry Companion Extension (MV3)

Connects automatically to your local `webferry` binary via **Native Messaging** (zero terminal, zero port, zero token) so cookies — including Chrome/Edge/Brave `v20` App-Bound cookies on Windows — are transferred cleanly via the browser's official `cookies` API.

## Local Development Installation

### Chrome / Brave / Edge / Opera / Opera GX / Vivaldi / Helium
1. Open `chrome://extensions`, enable **Developer mode**, click **Load unpacked**, and select this `extension/` folder.
2. The onboarding tab opens automatically (`onInstalled`) with your exact one-time command:
   ```bash
   webferry --install-native-host --extension-id <EXTENSION_ID>
   ```
3. Run that command once (no admin required). From then on, clicking the WebFerry icon connects natively in 1 click!

### Firefox / Zen / LibreWolf
1. Run once: `webferry --install-native-host`
2. Open `about:debugging#/runtime/this-firefox` → **Load Temporary Add-on…** → select `extension/manifest.json`.

## Chrome Web Store Package
See `../store-pack/CHROME_WEB_STORE_LISTING.md` and `../store-pack/webferry-chrome-web-store-v0.5.0.zip`.
