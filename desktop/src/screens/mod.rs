//! Ce que la personne voit.

use gpui_kit::{App, Result};

pub mod confirmation;
mod daily_code;
pub mod elements;
mod entrance;
pub mod frame;
pub mod look;
mod memory;
mod notice;
pub mod repositories;
pub mod results;
mod run_dialog;
mod sign_in;
mod sign_out;
pub mod workspace;

/// Prépare l'apparence et les raccourcis, une fois, avant la première fenêtre.
pub fn install(cx: &mut App) -> Result<()> {
    look::install(cx)?;
    workspace::bind_keys(cx);
    repositories::bind_keys(cx);
    Ok(())
}
