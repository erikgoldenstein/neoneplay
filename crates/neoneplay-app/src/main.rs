#![cfg_attr(target_family = "wasm", no_main)]

use gpui::App;
use gpui_platform::application;

fn launch() {
    application().run(|cx: &mut App| {
        neoneplay_ui::open_main_window(cx);
    });
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "neoneplay=info".into()),
        )
        .init();
    launch();
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    gpui_platform::web_init();
    // Avoid flooding browser DevTools with tens of thousands of naga/wgpu debug lines.
    log::set_max_level(log::LevelFilter::Info);
    launch();
}
