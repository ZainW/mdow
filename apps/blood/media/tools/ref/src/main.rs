//! Reference output for the Blood port of media.rs: what latex-rust 3.0.3 and resvg 0.50 make.
//!
//!   media-ref glyphs OUT.txt              every glyph of STIX Two Math: advance, bounds, path
//!   media-ref chars OUT.txt               cmap, italic corrections, accents, variants
//!   media-ref formulas CORPUS OUT_DIR SIZE   each line of CORPUS as media.rs draws it
//!   media-ref svg FONTS IN.svg OUT.png    an SVG as media.rs draws it, with the app's fonts
//!
//! Build it outside the repository (`cargo build --release` leaves a `target` here otherwise).
use resvg::{tiny_skia, usvg};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::prelude::*;
use skrifa::MetadataProvider;
use std::fmt::Write as _;
use std::io::Write as _;

pub const SCALE: f32 = 2.0;
const MAX_PIXELS: f32 = 8192.0;

struct Pen(String);
fn c(x: f32) -> String {
    latex_rust::Dim::from_ieee32_bits(x.to_bits()).to_svg_string()
}
impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.0, "M {} {} ", c(x), c(y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.0, "L {} {} ", c(x), c(y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let _ = write!(self.0, "Q {} {} {} {} ", c(x1), c(y1), c(x), c(y));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let _ = write!(self.0, "C {} {} {} {} {} {} ", c(x1), c(y1), c(x2), c(y2), c(x), c(y));
    }
    fn close(&mut self) {
        self.0.push_str("Z ");
    }
}

fn glyphs(out: &str) {
    let font = latex_rust::MathFont::stix_two_math().unwrap();
    let face = FontRef::new(latex_rust::STIX_TWO_MATH_OTF).unwrap();
    let metrics = face.glyph_metrics(Size::unscaled(), LocationRef::default());
    let mut f = std::io::BufWriter::new(std::fs::File::create(out).unwrap());
    for gid in 0..font.glyph_count() {
        let m = font.glyph_id('x', gid).unwrap();
        let b = metrics.bounds(GlyphId::new(u32::from(gid)));
        let bounds = match b {
            Some(b) => format!("{} {} {} {}", c(b.x_min), c(b.y_min), c(b.x_max), c(b.y_max)),
            None => "none".into(),
        };
        let mut pen = Pen(String::new());
        let drew = match face.outline_glyphs().get(GlyphId::new(u32::from(gid))) {
            Some(o) => o.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).is_ok(),
            None => false,
        };
        writeln!(
            f,
            "{gid}\t{}\t{}\t{}\t{bounds}\t{}\t{}",
            m.advance_fu,
            m.height.to_dec_string(),
            m.depth.to_dec_string(),
            if drew { "drew" } else { "no" },
            pen.0.trim_end()
        )
        .unwrap();
    }
}

fn chars(out: &str) {
    let font = latex_rust::MathFont::stix_two_math().unwrap();
    let mut f = std::io::BufWriter::new(std::fs::File::create(out).unwrap());
    writeln!(
        f,
        "font\t{}\t{}\t{}\t{:?}\t{}",
        font.units_per_em(),
        font.ascender_fu(),
        font.descender_fu(),
        font.x_height_fu(),
        font.glyph_count()
    )
    .unwrap();
    for cp in 0..0x11_0000u32 {
        let Some(ch) = char::from_u32(cp) else { continue };
        if let Ok(m) = font.glyph(ch) {
            writeln!(f, "c\t{cp}\t{}", m.glyph_id).unwrap();
        }
    }
    for gid in 0..font.glyph_count() {
        let it = font.italic_correction(gid);
        let ta = font.top_accent_attachment(gid);
        let vv = font.vertical_variants(gid);
        let hv = font.horizontal_variants(gid);
        let parts = font.horizontal_assembly_parts(gid);
        if it.is_zero() && ta.is_none() && vv.len() == 1 && hv.len() == 1 && parts.is_empty() {
            continue;
        }
        writeln!(
            f,
            "g\t{gid}\t{}\t{}\t{:?}\t{:?}\t{:?}",
            it.to_dec_string(),
            ta.map(|d| d.to_dec_string()).unwrap_or("none".into()),
            vv,
            hv,
            parts
        )
        .unwrap();
    }
}

/// media.rs's `math_svg`, word for word.
pub fn math_svg(tex: &str, color: &str, size: f32, display: bool) -> Result<(String, f32), String> {
    use latex_rust::{layout, parse, render_svg, Dim, MathFont, MathStyle, SvgOptions};
    use std::sync::OnceLock;
    static FONT: OnceLock<Option<MathFont>> = OnceLock::new();
    let font =
        FONT.get_or_init(|| MathFont::stix_two_math().ok()).as_ref().ok_or("No math font")?;
    let hex = color.trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0);
    let mut options = SvgOptions::new();
    options.font_size_pt = Dim::from_i64(size.round() as i64);
    options.color = latex_rust::Color::rgb(byte(0), byte(2), byte(4));
    options.display = display;
    let ast = parse(tex.trim()).map_err(|e| e.to_string())?;
    let style = if display { MathStyle::Display } else { MathStyle::Text };
    let tree = layout(&ast, font, style).map_err(|e| e.to_string())?;
    let depth = f32::from_bits(tree.depth.to_ieee32_bits()) * size.round();
    let svg = render_svg(&tree, font, &options).map_err(|e| e.to_string())?;
    Ok((svg, depth))
}

/// media.rs's `raster`, with no fonts and no links, which a formula has none of.
fn raster(data: &[u8]) -> Result<(u32, u32, Vec<u8>, [f32; 2]), String> {
    let options = usvg::Options::default();
    let tree = usvg::Tree::from_data(data, &options).map_err(|e| e.to_string())?;
    let size = tree.size();
    let (lw, lh) = (size.width(), size.height());
    let fit = (MAX_PIXELS / (lw * SCALE)).min(MAX_PIXELS / (lh * SCALE)).min(1.0);
    let scale = SCALE * fit;
    let width = (lw * scale).ceil().max(1.0) as u32;
    let height = (lh * scale).ceil().max(1.0) as u32;
    let Some(mut pixmap) = tiny_skia::Pixmap::new(width, height) else {
        return Err("The image is empty.".into());
    };
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for p in pixmap.pixels() {
        let c = p.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Ok((width, height, rgba, [lw, lh]))
}

/// An SVG file as media.rs's `raster` draws it, with the fonts the app loads: the system's and its own.
fn svg_file(fonts: &str, input: &str, out: &str) {
    let mut db = usvg::fontdb::Database::new();
    db.load_system_fonts();
    for name in ["Inter-400", "Inter-500", "Inter-600", "Inter-700", "Inter-Italic-400", "Inter-Italic-600", "GeistMono-400", "GeistMono-500", "GeistMono-700", "GeistMono-Italic-400", "Charter-Regular"] {
        db.load_font_data(std::fs::read(format!("{fonts}/{name}.ttf")).unwrap());
    }
    db.set_monospace_family("Geist Mono");
    db.set_sans_serif_family("Inter Variable");
    let options = usvg::Options { fontdb: std::sync::Arc::new(db), font_family: "Inter Variable".to_string(), ..usvg::Options::default() };
    let data = std::fs::read(input).unwrap();
    let tree = usvg::Tree::from_data(&data, &options).unwrap();
    let size = tree.size();
    let (lw, lh) = (size.width(), size.height());
    let scale = SCALE;
    let width = (lw * scale).ceil().max(1.0) as u32;
    let height = (lh * scale).ceil().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).unwrap();
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for p in pixmap.pixels() {
        let c = p.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    write_png(out, width, height, &rgba);
}

fn write_png(path: &str, w: u32, h: u32, rgba: &[u8]) {
    let file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut enc = png::Encoder::new(file, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().unwrap();
    writer.write_image_data(rgba).unwrap();
}

fn formulas(corpus: &str, out: &str, size: f32, color: &str) {
    std::fs::create_dir_all(out).unwrap();
    let text = std::fs::read_to_string(corpus).unwrap();
    let mut index = std::io::BufWriter::new(std::fs::File::create(format!("{out}/index.tsv")).unwrap());
    let mut golds = std::io::BufWriter::new(std::fs::File::create(format!("{out}/gold.tsv")).unwrap());
    let font = latex_rust::MathFont::stix_two_math().unwrap();
    let mut spent = [std::time::Duration::ZERO; 2];
    for (n, tex) in text.lines().enumerate() {
        match latex_rust::parse(tex.trim()) {
            Ok(ast) => {
                writeln!(golds, "{n}\tok\t{}", ast.gold()).unwrap();
                for (style, name) in [(latex_rust::MathStyle::Display, "d"), (latex_rust::MathStyle::Text, "i")] {
                    match latex_rust::layout(&ast, &font, style) {
                        Ok(b) => writeln!(golds, "{n}\tbox{name}\t{:?}\t{:?}\t{:?}", b.width.as_ratio(), b.height.as_ratio(), b.depth.as_ratio()).unwrap(),
                        Err(e) => writeln!(golds, "{n}\tbox{name}\terr\t{e}").unwrap(),
                    }
                }
            }
            Err(e) => writeln!(golds, "{n}\terr\t{e}").unwrap(),
        }
        for (display, name) in [(true, "d"), (false, "i")] {
            let set = if display { size } else { (size * 0.92).round() };
            let began = std::time::Instant::now();
            let made = math_svg(tex, color, set, display);
            spent[0] += began.elapsed();
            match made {
                Ok((svg, depth)) => {
                    std::fs::write(format!("{out}/{n}.{name}.svg"), &svg).unwrap();
                    let began = std::time::Instant::now();
                    let drawn = raster(svg.as_bytes());
                    spent[1] += began.elapsed();
                    match drawn {
                        Ok((w, h, rgba, [lw, lh])) => {
                            write_png(&format!("{out}/{n}.{name}.png"), w, h, &rgba);
                            writeln!(index, "{n}\t{name}\tok\t{w}\t{h}\t{lw}\t{lh}\t{depth}\t{:08x}", depth.to_bits()).unwrap();
                        }
                        Err(e) => writeln!(index, "{n}\t{name}\traster\t{e}").unwrap(),
                    }
                }
                Err(e) => writeln!(index, "{n}\t{name}\terr\t{e}").unwrap(),
            }
        }
    }
    eprintln!("typeset {:?}, raster {:?}", spent[0], spent[1]);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("glyphs") => glyphs(&args[2]),
        Some("chars") => chars(&args[2]),
        Some("svg") => svg_file(&args[2], &args[3], &args[4]),
        Some("formulas") => formulas(&args[2], &args[3], args[4].parse().unwrap(), args.get(5).map_or("#1f1d1a", String::as_str)),
        _ => eprintln!("media-ref glyphs OUT | chars OUT | formulas CORPUS OUT SIZE [COLOR] | svg FONTS IN.svg OUT.png"),
    }
}
