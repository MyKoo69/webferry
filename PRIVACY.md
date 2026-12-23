# WebFerry Privacy Policy

**Effective date:** December 23, 2026

WebFerry (both the local desktop application and the **WebFerry** browser extension) is designed to work **100% locally on your own device**.

## Data Collection
WebFerry does **not** collect, transmit, store remotely, sell, or share any personal data, browsing history, cookies, `localStorage`, `IndexedDB`, or usage telemetry.

- There are **no remote servers**, **no cloud sync**, **no analytics**, and **no third-party trackers**.
- All data read by the extension stays strictly on your computer and is passed only to your local `webferry` binary via the browser's official **Native Messaging** channel (or, if you explicitly enable manual mode, over local loopback `127.0.0.1` authenticated with a per-session token).

## Permissions Used by the Extension
- **`cookies` & `<all_urls>`**: Used solely to read cookies via `chrome.cookies.getAll()` when you click **Export**, and to write cookies via `chrome.cookies.set()` when you click **Import**. Nothing runs silently in the background.
- **`nativeMessaging`**: Used solely to talk to the local `webferry` application (`com.webferry.host`) installed on your device.

## Open Source & Contact
The complete source code for both the desktop binary and the extension is publicly auditable in this repository. For questions or privacy inquiries, open an issue on [GitHub](https://github.com/MyKoo69/webferry/issues).
