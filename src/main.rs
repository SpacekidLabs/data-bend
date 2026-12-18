#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use databend::window_state::{self, WindowState};

fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let data_dir = databend::recovery::data_dir();
    let mut window = WindowState::load(&data_dir, &window_state::screens());
    if args.iter().any(|a| a == "--windowed") {
        window.fullscreen = false;
    }
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("DATABEND - Experimental Audio Glitch & Wavelet Bender")
        .with_inner_size(window.size)
        .with_min_inner_size(window_state::MIN_SIZE)
        .with_decorations(!databend::window_chrome::CUSTOM)
        .with_resizable(true)
        .with_maximized(window.maximized)
        .with_fullscreen(window.fullscreen);
    if let Some(position) = window.position {
        viewport = viewport.with_position(position);
    }
    if let Ok(icon) = image::load_from_memory(include_bytes!("../assets/icon.png")) {
        let rgba = icon.into_rgba8();
        let (w, h) = rgba.dimensions();
        viewport = viewport.with_icon(eframe::egui::IconData {
            rgba: rgba.into_raw(),
            width: w,
            height: h,
        });
    }
    let file = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .map(std::path::PathBuf::from);
    eframe::run_native(
        "DATABEND",
        eframe::NativeOptions {
            viewport,
            renderer: eframe::Renderer::Glow,
            ..Default::default()
        },
        Box::new(move |cc| {
            Ok(Box::new(databend::ui::Databend::new(
                cc, data_dir, window, file,
            )))
        }),
    )
}
