//! The app in the page (`crates/phone/page/start.ts`): how it starts, what it asks of the browser, and what the page tells
//! it.

use std::cell::RefCell;

use opencode::Opencode;
use rune::{AppHandle, AppSpec, CpuFirst, Tx};
use types::Settings;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::app::{App, Keeper};
use crate::view::view;

#[wasm_bindgen(inline_js = r#"
const name = key => `projectile-committing/${key}`;
export function kept(key) { try { return localStorage.getItem(name(key)) ?? undefined; } catch { return undefined; } }
// `start.ts` says so when the phone was removed: what it knew is gone then, and must not come back.
export function keep(key, text) { if (globalThis.phoneRemoved) return true; try { localStorage.setItem(name(key), text); return true; } catch { return false; } }
export function shows(address) { if (location.hash !== address) history.replaceState(null, '', address); }
export function waits(ids) { window.dispatchEvent(new CustomEvent('waits', { detail: JSON.parse(ids) })); }
export function address() { return location.hash; }
export function base() { return new URL('.', location.href).href; }
"#)]
extern "C" {
    fn kept(key: &str) -> Option<String>;
    fn keep(key: &str, text: &str) -> bool;
    fn shows(address: &str);
    fn waits(ids: &str);
    fn address() -> String;
    fn base() -> String;
}

struct Browser;

impl Keeper for Browser {
    fn read(&self, name: &str) -> Option<String> {
        kept(name)
    }
    fn write(&mut self, name: &str, text: &str) -> Result<(), String> {
        keep(name, text).then_some(()).ok_or_else(|| "The phone has no room to keep this.".to_owned())
    }
}

thread_local! {
    static RUNNING: RefCell<Option<AppHandle<App>>> = const { RefCell::new(None) };
    static TOLD: RefCell<Told> = const { RefCell::new(Told { address: String::new(), waiting: None }) };
}

/// What the page was told last.
struct Told {
    address: String,
    waiting: Option<Vec<String>>,
}

pub fn ready() {}

/// Starts the app on the whole page. `settings` are the window's, as `crates/phone-server` gives them, and `scale` is how
/// much larger than usual the user wants text to be.
#[wasm_bindgen]
pub fn start(settings: &str, scale: f32) -> Result<(), String> {
    let settings: Settings = serde_json::from_str(settings).map_err(|problem| problem.to_string())?;
    // The page's cookie signs its requests in, so there is no password here. In a browser this names a server without
    // looking for it.
    let mut server = opencode::find_server()?;
    server.base = base().trim_end_matches('/').to_owned();
    let mut app = App::new(Box::new(Opencode::new(server)), settings, Box::new(Browser));
    app.enlarge(scale);
    app.follow_address(&address());
    let spec = AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        setup: Some(App::connect),
        poll: Some(poll),
        on_key: Some(App::key),
        ..AppSpec::new("Projectile Committing", (390.0, 844.0), || unreachable!("the state is made above"), view)
    };
    let spec = spec.with_state(app).cpu_first(CpuFirst::Only).on_visibility(|s, visible, _| s.see(visible));
    let app = spec.on_quit(|s, _| s.see(false));
    RUNNING.set(Some(app.handle()));
    app.try_run()
}

fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let changed = s.poll(now, tx);
    TOLD.with_borrow_mut(|told| {
        let address = s.address();
        if told.address != address {
            shows(&address);
            told.address = address;
        }
        // Notifications about what was answered elsewhere go away. That can be told only once everything is known.
        let waiting = s.waiting();
        if waiting.is_some() && told.waiting != waiting {
            waits(&serde_json::to_string(&waiting).expect("text is JSON"));
            told.waiting = waiting;
        }
    });
    changed
}

/// Opens the place that a notification leads to.
#[wasm_bindgen]
pub fn open(address: String) {
    RUNNING.with_borrow(|running| {
        let Some(running) = running else { return };
        running.update(move |s, _| s.follow_address(&address));
    });
}
