mod app;
mod audio;
mod color;
mod deck;
mod export;
mod post_process;
mod renderer;
mod timing;
mod visualizer;

use app::DiffuserApp;
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let initial_path = std::env::args_os().nth(1).map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Diffuser",
        options,
        Box::new(|_cc| Ok(Box::new(DiffuserApp::new(initial_path)))),
    )
}
