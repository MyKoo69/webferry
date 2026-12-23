//! WebFerry desktop app. The window (`ui/`) only draws; everything it does goes through the commands below.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod inventory;
mod job;

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use webferry::CHROME_WEB_STORE_ID;
use webferry::bridge::{self, detect};
use webferry::pipeline::universal::{BrowserEndpoint, EngineKind, discover_all_endpoints};
use webferry::storage::cookie_file::load_cookies_from_file;
use webferry::storage::cookie_record::CookieRecord;

use inventory::Inventory;
use job::{Job, Part, PartState, Source};

const EXTENSION_HELP_URL: &str = "https://github.com/MyKoo69/webferry/tree/main/extension#readme";

#[derive(Default)]
struct App {
    browsers: Mutex<Vec<BrowserEndpoint>>,
    cookie_file: Mutex<Vec<CookieRecord>>,
    running: Mutex<Option<Arc<AtomicBool>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl App {
    fn browser(&self, id: &str) -> Result<BrowserEndpoint, String> {
        let browsers = lock(&self.browsers);
        browsers.iter().find(|b| b.id == id).cloned().ok_or_else(|| format!("unknown browser: {id}"))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Browser {
    id: String,
    engine: EngineKind,
    name: String,
    /// Folder name of the profile; empty for browsers that only have one.
    profile: String,
    open: bool,
    has_extension: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Extension {
    /// An extension is linked to an executable that still exists.
    linked: bool,
    /// Extensions found in browsers but not linked yet.
    waiting: usize,
}

#[derive(Serialize)]
struct Overview {
    version: &'static str,
    browsers: Vec<Browser>,
    extension: Extension,
}

fn overview(app: &App) -> Overview {
    let browsers = lock(&app.browsers);
    let link = detect::current_link();
    let mut waiting = HashSet::new();
    let described = browsers
        .iter()
        .map(|b| {
            let ids = detect::find_extension(b);
            let has_extension = !ids.is_empty();
            // Firefox accepts the extension by name: being registered at all is enough.
            waiting.extend(ids.into_iter().filter(|id| {
                !link.is_usable() || (b.engine == EngineKind::Chromium && !link.extension_ids.contains(id))
            }));
            Browser {
                id: b.id.clone(),
                engine: b.engine,
                name: b.browser.clone(),
                profile: b.profile_name.clone(),
                open: b.is_open(),
                has_extension,
            }
        })
        .collect();
    Overview {
        version: env!("CARGO_PKG_VERSION"),
        browsers: described,
        extension: Extension { linked: link.is_usable(), waiting: waiting.len() },
    }
}

/// Looks for browsers again and describes everything the first screen needs.
#[tauri::command(async)]
fn load(app: State<App>) -> Overview {
    let mut found = discover_all_endpoints(None);
    found.retain(|b| !b.is_sandbox);
    *lock(&app.browsers) = found;
    overview(&app)
}

/// Cheap enough to be polled: tells which browsers are running, in the order given by `load`.
#[tauri::command(async)]
fn open_browsers(app: State<App>) -> Vec<String> {
    let browsers = lock(&app.browsers).clone();
    browsers.into_iter().filter(BrowserEndpoint::is_open).map(|b| b.id).collect()
}

#[tauri::command(async)]
fn read_browser(id: String, app: State<App>) -> Result<Inventory, String> {
    Ok(inventory::of_browser(&app.browser(&id)?))
}

#[derive(Serialize)]
struct CookieFile {
    name: String,
    inventory: Inventory,
}

/// Asks for a cookie file. `None` when the user closes the picker.
#[tauri::command(async)]
fn pick_cookie_file(window: tauri::Window, app: State<App>) -> Result<Option<CookieFile>, String> {
    let picked = window
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter("Cookies (.json, .txt)", &["json", "txt"])
        .blocking_pick_file();
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else { return Ok(None) };
    let cookies = load_cookies_from_file(&path).map_err(|e| e.to_string())?;
    let inventory = inventory::of_cookies(&cookies);
    *lock(&app.cookie_file) = cookies;
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Ok(Some(CookieFile { name, inventory }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    /// `None` uses the last cookie file picked.
    from: Option<String>,
    to: String,
    parts: Vec<Part>,
    sites: HashSet<String>,
    dry_run: bool,
}

#[derive(Clone, Serialize)]
struct Progress {
    part: Part,
    #[serde(flatten)]
    state: PartState,
}

#[derive(Clone, Serialize)]
struct Finished {
    cancelled: bool,
}

/// Starts a transfer in the background. Follow it with the `progress` and `finished` events.
#[tauri::command(async)]
fn start(request: Request, handle: AppHandle, app: State<App>) -> Result<(), String> {
    let source = match &request.from {
        Some(id) => Source::Browser(app.browser(id)?),
        None => Source::File(lock(&app.cookie_file).clone()),
    };
    let job = Job {
        source,
        target: app.browser(&request.to)?,
        parts: request.parts,
        sites: request.sites,
        dry_run: request.dry_run,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut running = lock(&app.running);
        if running.is_some() {
            return Err("already running".into());
        }
        *running = Some(Arc::clone(&cancel));
    }
    thread::spawn(move || {
        let completed = job.run(&cancel, &|part, state| {
            let _ = handle.emit("progress", Progress { part, state });
        });
        *lock(&handle.state::<App>().running) = None;
        let _ = handle.emit("finished", Finished { cancelled: !completed });
    });
    Ok(())
}

#[tauri::command]
fn cancel(app: State<App>) {
    if let Some(flag) = lock(&app.running).as_ref() {
        flag.store(true, Ordering::Relaxed);
    }
}

/// Links the extension found in the browsers, or the one given by hand.
#[tauri::command(async)]
fn link_extension(id: Option<String>, app: State<App>) -> Result<Overview, String> {
    let browsers = lock(&app.browsers).clone();
    detect::link_extensions(&browsers, id.as_deref()).map_err(|e| e.to_string())?;
    Ok(overview(&app))
}

/// Opens the page where the extension can be installed.
#[tauri::command(async)]
fn get_extension() -> Result<(), String> {
    let url = match CHROME_WEB_STORE_ID {
        Some(id) => format!("https://chromewebstore.google.com/detail/webferry/{id}"),
        None => EXTENSION_HELP_URL.to_string(),
    };
    bridge::open_url_in_browser("", &url).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn launch_browser(id: String, app: State<App>) -> Result<bool, String> {
    let browser = app.browser(&id)?;
    let profile = (browser.engine == EngineKind::Chromium && !browser.profile_name.is_empty())
        .then_some(browser.profile_name.as_str());
    Ok(bridge::launch_browser(&browser.browser, profile))
}

/// The page shows the window once it is drawn, so nobody sees it empty.
#[tauri::command]
fn ready(window: tauri::Window) {
    let _ = window.show();
    let _ = window.set_focus();
}

#[tauri::command]
fn quit(handle: AppHandle) {
    handle.exit(0);
}

fn main() {
    // Browsers start this same executable to talk to the WebFerry extension.
    let args: Vec<String> = std::env::args().collect();
    if bridge::is_native_host_invocation(&args) {
        if let Err(error) = bridge::run_native_host() {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
        return;
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(App::default())
        .on_window_event(|window, event| {
            // Never cut a write in half: the page asks first, then calls `cancel` and `quit`.
            if let WindowEvent::CloseRequested { api, .. } = event
                && lock(&window.state::<App>().running).is_some()
            {
                api.prevent_close();
                let _ = window.emit("close-requested", ());
            }
        })
        .invoke_handler(tauri::generate_handler![
            load,
            open_browsers,
            read_browser,
            pick_cookie_file,
            start,
            cancel,
            link_extension,
            get_extension,
            launch_browser,
            ready,
            quit,
        ])
        .run(tauri::generate_context!())
        .expect("WebFerry could not start");
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    /// The extension is loaded from its own folder, so it needs its own copy of the shared look.
    #[test]
    fn the_extension_has_the_same_look_as_the_app() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (app, extension) = (here.join("ui"), here.join("../extension"));
        let logos = fs::read_dir(app.join("logos")).unwrap().map(|f| Path::new("logos").join(f.unwrap().file_name()));
        for file in ["theme.css".into(), "source-sans-3.woff2".into()].into_iter().chain(logos) {
            assert!(
                fs::read(app.join(&file)).unwrap() == fs::read(extension.join(&file)).unwrap(),
                "{} differs between gui/ui and extension: copy it over",
                file.display()
            );
        }
    }
}
