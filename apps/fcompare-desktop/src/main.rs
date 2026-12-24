//! Fcompare — a featherweight compare workbench built with CPUI.
//!
//! One small native executable: text, folder, table, image, hex, MP3 and
//! version comparison plus three-way merge, all rendered on the CPU.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod app_dialogs;
mod config;
mod detail_views;
mod explorer;
mod image_state;
mod preview_exports_ui;
mod report_history_ui;
mod state;
mod sync_ui;
mod tabs;
mod text_edit_ui;
mod theme;
mod view_helpers;
mod views;

use cpui::{Bitmap, FontSpec, Options};
use explorer::ExplorerAction;

fn main() -> Result<(), cpui::Error> {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    match explorer::parse_action(&args) {
        Ok(Some(ExplorerAction::Install)) => {
            if let Err(error) = explorer::install() {
                eprintln!("fcompare: could not install Explorer integration: {error}");
            }
            return Ok(());
        }
        Ok(Some(ExplorerAction::Uninstall)) => {
            explorer::uninstall();
            return Ok(());
        }
        Ok(Some(ExplorerAction::PickLeft(path))) => {
            if let Err(error) = explorer::remember_left(&path) {
                eprintln!("fcompare: could not remember Explorer left file: {error}");
            }
            return Ok(());
        }
        Ok(Some(ExplorerAction::CompareWithLeft(right))) => {
            let right = std::path::absolute(&right).unwrap_or(right);
            if let Some(left) = explorer::load_left() {
                explorer::set_startup(explorer::StartupRequest::Compare { left, right });
            } else {
                explorer::set_startup(explorer::StartupRequest::MissingLeft { right });
            }
        }
        Ok(None) => {}
        Err(error) => {
            eprintln!("fcompare: {error}");
            return Ok(());
        }
    }
    let (light, dark) = theme::app_themes();
    let mut options = Options::new("Fcompare — featherweight compare toolbox")
        .size(1320, 860)
        .min_size(1000, 680)
        .centered()
        .app_id("fcompare")
        .themes(light, dark)
        // Latin UI text falls back to the CJK family for Chinese paths and
        // source files. CPUI picks the first font that opens and uses the rest
        // for glyph coverage.
        .font(FontSpec::Name("Segoe UI".into()))
        .font(FontSpec::Name("Microsoft YaHei UI".into()))
        .font(FontSpec::Name("Microsoft YaHei".into()))
        .mono_font(FontSpec::Name("Cascadia Mono".into()))
        .mono_font(FontSpec::Name("Consolas".into()))
        .mono_font(FontSpec::Name("Microsoft YaHei UI".into()));
    if let Ok(icon) = Bitmap::from_png(include_bytes!("../assets/icon-256.png")) {
        options = options.icon(icon);
    }
    cpui::run(options, app::FCompareApp::new())
}
