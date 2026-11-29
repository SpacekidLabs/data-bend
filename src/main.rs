#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("DATABEND - Experimental Audio Glitch & Wavelet Bender")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([900.0, 550.0])
        .with_decorations(false)
        .with_resizable(true)
        .with_fullscreen(!args.iter().any(|a| a == "--windowed"));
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
        Box::new(move |cc| Ok(Box::new(databend::ui::Databend::new(cc, file)))),
    )
}
