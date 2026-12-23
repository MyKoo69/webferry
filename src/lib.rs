//! WebFerry engine, shared by the `webferry` command line and the desktop app in `gui/`.

pub mod ast;
pub mod blink;
pub mod bridge;
pub mod cli;
pub mod gecko;
pub mod pipeline;
pub mod storage;

/// Set this to the permanent 32-character Chrome Web Store extension ID once published.
/// When set, `--install-native-host`, `--open-browser` and the desktop app no longer need an extension ID.
pub const CHROME_WEB_STORE_ID: Option<&str> = None;
