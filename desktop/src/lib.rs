//! Application de bureau d'EasyActions : une fenêtre native sur l'API du serveur, sans un seul appel à
//! GitHub (`docs/superpowers/specs/2026-12-27-desktop-app-design.md`).

use std::{env, process, rc::Rc};

use gpui_kit::{
    App, AppContext, WindowBounds, WindowDecorations, WindowOptions, component::TitleBar, px, size,
};

pub mod config;
pub mod run_plan;
pub mod run_tracker;
pub mod screens;
pub mod server_api;
pub mod server_types;
pub mod sign_in;

use config::{Folders, server_address};
use screens::{
    frame::{Frame, Startup},
    look::AppAssets,
};
use sign_in::SystemSecrets;

/// Relie la fenêtre à son icône et à son fichier `.desktop`.
const APP_ID: &str = "easyactions";

pub fn run() {
    gpui_kit::application().with_assets(AppAssets).run(|cx| {
        gpui_kit::init(cx);
        screens::install(cx).expect("the fonts and themes built into the program");
        open_window(startup(), cx);
    });
}

fn startup() -> Startup {
    let read = |name: &str| env::var(name).ok();
    let folders = Folders::from(read);
    let settings_file = folders
        .as_ref()
        .map(|folders| folders.settings_file.as_path());
    Startup {
        address: server_address(read("APP_ORIGIN"), settings_file),
        folders,
        secrets: Rc::new(SystemSecrets),
    }
}

/// La fenêtre dessine elle-même son cadre : sa barre du haut porte déjà le titre et les boutons.
pub fn window_options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(1180.), px(760.)), cx)),
        window_min_size: Some(size(px(720.), px(480.))),
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(APP_ID.into()),
        ..TitleBar::window_options()
    }
}

fn open_window(startup: Startup, cx: &mut App) {
    let opening = gpui_kit::open_window(window_options(cx), cx, |window, cx| {
        cx.new(|cx| Frame::new(startup, window, cx))
    });
    cx.spawn(async move |_| {
        // ÉCHEC FERMÉ : sans fenêtre, rien ne peut être montré. On le dit et on s'arrête, plutôt que de
        // laisser un programme invisible.
        if let Err(problem) = opening.await {
            eprintln!("EasyActions could not open its window: {problem:#}");
            eprintln!("It needs a Vulkan driver. EasyActions also works in your browser.");
            process::exit(1);
        }
    })
    .detach();
}
