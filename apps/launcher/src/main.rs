#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bench;
mod brand;
mod config;
mod controls;
mod diagnostics;
mod platform;
mod runtime;
mod saves;
mod ui;

use eframe::egui;
use std::io::Write;

fn launcher_icon() -> egui::IconData {
    egui::IconData {
        rgba: brand::pixels(128),
        width: 128,
        height: 128,
    }
}

fn main() -> eframe::Result {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|argument| argument == "--version")
    {
        let _ = writeln!(
            std::io::stdout().lock(),
            "RDNA Native Launcher {}",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RDNA Native Launcher")
            .with_icon(launcher_icon())
            .with_inner_size([1160.0, 770.0])
            .with_min_inner_size([760.0, 570.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let result = eframe::run_native(
        "RDNA Native Launcher",
        options,
        Box::new(|cc| Ok(Box::new(ui::Launcher::new(cc)))),
    );
    if let Err(error) = &result {
        rfd::MessageDialog::new()
            .set_title("RDNA Native Launcher")
            .set_level(rfd::MessageLevel::Error)
            .set_description(error.to_string())
            .show();
    }
    result
}
