mod app;
mod colors;
mod config;
mod effects;
mod page;
mod renderer;

#[cfg(feature = "rss")]
mod headless;
#[cfg(feature = "rss")]
mod rss;
#[cfg(feature = "rss")]
mod templates;

#[cfg(feature = "music")]
mod music;

fn main() {
    #[cfg(feature = "rss")]
    {
        let args: Vec<String> = std::env::args().collect();

        if args.iter().any(|a| a == "--headless") {
            let config = config::ConfigSettings::load();
            let cycle_ms = args
                .iter()
                .position(|a| a == "--cycle-ms")
                .and_then(|i| args.get(i + 1))
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(10000);

            headless::run_headless(&config.rss_feeds, config.rss_page_start, cycle_ms);
            return;
        }
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([800.0, 600.0])
            .with_resizable(false)
            .with_title("Telefact v0.3.0"),
        ..Default::default()
    };

    eframe::run_native(
        "Telefact",
        options,
        Box::new(|cc| {
            setup_fonts(&cc.egui_ctx);
            Ok(Box::new(app::TelefactApp::new(cc)))
        }),
    )
    .ok();
}

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    let candidates = [
        "assets/fonts/Modeseven.ttf",
        "../assets/fonts/Modeseven.ttf",
        "../../assets/fonts/Modeseven.ttf",
    ];

    for path_str in &candidates {
        let path = std::path::Path::new(path_str);
        if let Ok(font_data) = std::fs::read(path) {
            println!("[Font] Loaded: {}", path.display());
            fonts.font_data.insert(
                "modeseven".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(font_data)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "modeseven".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .insert(0, "modeseven".to_owned());
            break;
        } else {
            println!("[Font] Not found: {}", path.display());
        }
    }

    ctx.set_fonts(fonts);
}
