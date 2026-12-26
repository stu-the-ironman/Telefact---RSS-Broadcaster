//! Render a few representative Telefact pages to binary PPM (P6) files so the
//! CPU renderer output can be inspected without the TUI or broadcast pipeline.
//!
//! Usage: `cargo run -p telefact-render --example preview -- <output_dir>`
//!
//! Convert to PNG with FFmpeg, for example:
//! `ffmpeg -i index.ppm index.png`

use std::env;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use telefact_core::chrome::StatusLine;
use telefact_core::templates::{build_index, IndexSection};
use telefact_core::{
    blank_row, encode_text, parse_tti_line, wrap_text, ContentLine, NationalOption, Row,
    TeletextColor, TeletextPage,
};
use telefact_render::{Frame, RenderConfig, Renderer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("telefact-preview"));
    fs::create_dir_all(&out_dir)?;

    let renderer = Renderer::new(RenderConfig::default())?;
    let timestamp = "22 Dec 12:00";

    let pages: Vec<(&str, TeletextPage)> = vec![
        ("index", index_page()),
        ("story", story_page()),
        ("sample", TeletextPage::default_sample()),
        ("glyphs", glyph_page()),
    ];

    for (name, page) in pages {
        let frame = renderer.render_page(&page, timestamp, 0);
        let path = out_dir.join(format!("{name}.ppm"));
        write_ppm(&path, &frame)?;
        println!("{} ({}x{})", path.display(), frame.width(), frame.height());
    }

    // Example transient status-row message; normal pages leave row 24 blank.
    let status = StatusLine::notice("Skyfeed and Telefact are products of Leak Technologies");
    let status_frame = renderer.render_page_with_status(
        &TeletextPage::default_sample(),
        timestamp,
        Some(&status),
        0,
    );
    let status_path = out_dir.join("status.ppm");
    write_ppm(&status_path, &status_frame)?;
    println!(
        "{} ({}x{})",
        status_path.display(),
        status_frame.width(),
        status_frame.height()
    );
    Ok(())
}

fn index_page() -> TeletextPage {
    let sections = vec![
        IndexSection::new(
            "News",
            200,
            "Telefact renders its first spec-aligned Teletext frames",
        ),
        IndexSection::new("World", 300, "Broadcast busy as Ceefax-style pages return"),
        IndexSection::new("Business", 400, "Markets steady ahead of winter statement"),
        IndexSection::new("Sport", 500, "Late equaliser keeps cup tie alive"),
        IndexSection::new("Weather", 600, "Crisp sunshine for most, frost overnight"),
        IndexSection::new("Science", 700, "New telescope maps distant star nursery"),
        IndexSection::new("Culture", 800, "Archive teletext art goes on display"),
    ];
    build_index(&sections, 100)
        .into_iter()
        .next()
        .unwrap_or_else(TeletextPage::default_sample)
}

fn story_page() -> TeletextPage {
    let title = encode_text(
        "Telefact renders its first spec-aligned Teletext frames",
        NationalOption::English,
    );
    let body = encode_text(
        "The native Rust core now produces clean Teletext pages through telefact-render, using the classic eight-colour palette and the Modeseven font. Cost: £5 — ½ price.",
        NationalOption::English,
    );

    let mut content = Vec::new();
    for line in wrap_text(&title, 38) {
        content.push(ContentLine::new(&line, TeletextColor::Yellow));
    }
    content.push(ContentLine::new("", TeletextColor::White));
    for line in wrap_text(&body, 38) {
        content.push(ContentLine::new(&line, TeletextColor::Cyan));
    }
    content.push(ContentLine::new("", TeletextColor::White));
    for line in wrap_text(
        &encode_text(
            "Link: https://example.com/telefact",
            NationalOption::English,
        ),
        38,
    ) {
        content.push(ContentLine::new(&line, TeletextColor::White));
    }

    TeletextPage::new(200, 1, "TELEFACT", "NEWS", content)
}

fn glyph_page() -> TeletextPage {
    let mut rows: Vec<Row> = vec![
        parse_tti_line("\x1bA\x1b]\x1bG TELEFACT \x1bD\x1b]\x1bGCOLOUR AND CHARACTER TEST"),
        parse_tti_line("\x1bCG0: abc 123 # $ @ [ \\ ] ^ ` { | } ~"),
        parse_tti_line("\x1bGColours: \x1bARED \x1bBGREEN \x1bCYELLOW \x1bDBLUE \x1bEMAGENTA"),
        parse_tti_line(
            "\x1bGMosaics: \x1bW\x7f\x7f\x7f \x1bS\x7f\x7f\x7f \x1bT\x7f\x7f\x7f \x1bGcontiguous blocks",
        ),
        parse_tti_line("\x1bD\x1b]\x1bCTelefact: The world at your fingertips"),
    ];
    while rows.len() < 23 {
        rows.push(blank_row());
    }
    TeletextPage::from_rows(900, 1, "TELEFACT", "TEST", rows)
}

fn write_ppm(path: &Path, frame: &Frame) -> std::io::Result<()> {
    let mut file = BufWriter::new(File::create(path)?);
    write!(file, "P6\n{} {}\n255\n", frame.width(), frame.height())?;
    let pixel_count = (frame.width() as usize) * (frame.height() as usize);
    let mut rgb = Vec::with_capacity(pixel_count * 3);
    for px in frame.pixels().chunks_exact(4).take(pixel_count) {
        rgb.extend_from_slice(&px[..3]);
    }
    file.write_all(&rgb)?;
    file.flush()
}
