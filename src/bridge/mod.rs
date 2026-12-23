//! Localhost HTTP bridge, official Chrome/Firefox Native Messaging host, installer, and browser launcher.

pub mod actions;
pub mod detect;
pub mod http;
pub mod install;
pub mod native_host;
pub mod open_browser;
pub mod server;

pub use install::{
    install_native_host, is_native_host_invocation, register_external_extension,
    uninstall_native_host,
};
pub use native_host::run_native_host;
pub use open_browser::{launch_browser, open_url_in_browser};
pub use server::{BridgeConfig, run_bridge_server};
