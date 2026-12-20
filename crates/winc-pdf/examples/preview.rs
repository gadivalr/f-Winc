//! Renderiza el Markdown como lo hace la vista previa, para comparar con el PDF.
//!
//! ```sh
//! cargo run -p winc-pdf --example preview -- entrada.md salida.ppm
//! ```

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use cpui_render::{Color, FontSet, FontSpec, FontStack, FontWeight, Renderer};
use winc_typeset::{Colors, Cx, Env, ImageSlot, Item, Memo, Out};

fn main() {
    let mut args = std::env::args().skip(1);
    let input = PathBuf::from(args.next().expect("falta el Markdown de entrada"));
    let output = PathBuf::from(args.next().expect("falta el archivo de salida"));
    let text = std::fs::read_to_string(&input).expect("no se pudo leer el Markdown");

    let mut fonts = FontSet::default();
    fonts.ui = vec![FontSpec::Generic(cpui_render::GenericFamily::SansSerif)];
    fonts.mono = vec![FontSpec::Generic(cpui_render::GenericFamily::Monospace)];
    fonts.add(FontStack::monospaced(Vec::new()).weight(FontWeight(400)));
    fonts.add(FontStack::proportional(vec![FontSpec::Path(
        "/usr/local/share/fonts/p/PatrickHand_Regular.ttf".into(),
    )]));
    fonts.add(FontStack::proportional(vec![FontSpec::Path(
        "/home/valrm/.local/share/fonts/excalifont/Excalifont-Regular.ttf".into(),
    )]));

    let width = 560.0;
    let parsed = winc_preview::markdown::parse(&text);
    let images: HashMap<PathBuf, ImageSlot> = HashMap::new();
    let mut renderer =
        Renderer::offscreen_with(width + 40.0, 900.0, 1.0, Color::hex(0xffffff), &fonts)
            .expect("no se pudo crear el renderizador");
    let mut memo = Memo::default();
    let toggled = HashSet::new();
    let mut blocks: Vec<(Vec<Item>, f32)> = Vec::new();
    let mut y = 0.0;
    renderer.draw(|frame| {
        let mut cx = Cx {
            code_wrap: true,
            heading_number: None,
            frame,
            base: 16.0,
            prose: cpui_render::FontKind::Custom(1),
            math_font: cpui_render::FontKind::Custom(2),
            math_specs: &[],
            token: &|_| Color::hex(0x0000ff),
            surface: Color::hex(0xffffff),
            accent: Color::hex(0x3574f0),
            colors: Colors::new(
                Color::hex(0x202020),
                Color::hex(0x808080),
                Color::hex(0x3574f0),
                false,
            ),
            dark: false,
            images: &images,
            image_path: &|_| None,
            wanted: Vec::new(),
            memo: &mut memo,
            toggled: &toggled,
            text: String::new(),
            chars: 0,
            raw: None,
            cell: None,
            preedit: false,
            line_numbers: false,
            tall: f32::INFINITY,
            repeat: 0,
            toggles: HashMap::new(),
            bleed: (0.0, 0.0),
        };
        let env = Env {
            color: Color::hex(0x202020),
            depth: 0,
        };
        for block in &parsed.blocks {
            let mut out = Out::default();
            let flow = cx.block(block, 0.0, 0.0, width, env, &mut out);
            blocks.push((out.items, y));
            y += flow.height;
        }
    });
    // Dibuja los elementos como los dibuja la vista previa, con el bloque desplazado.
    renderer.draw(|frame| {
        let clip = frame.bounds();
        for (items, y) in &blocks {
            for item in items {
                match item {
                    Item::Fill {
                        rect,
                        color,
                        radius,
                    } => {
                        let r = cpui_render::Rect::new(rect.x + 20.0, rect.y + y, rect.w, rect.h);
                        frame.rect_clipped(r, *radius, *color, clip);
                    }
                    Item::Corners { rect, color, radii } => {
                        let r = cpui_render::Rect::new(rect.x + 20.0, rect.y + y, rect.w, rect.h);
                        frame.rect_clipped(r, *radii, *color, clip);
                    }
                    Item::Text {
                        x,
                        baseline,
                        text,
                        font,
                        color,
                        ..
                    } => {
                        text.draw(frame, *font, (x + 20.0, baseline + y), *color, clip);
                    }
                    Item::Path {
                        strokes,
                        width,
                        color,
                        ..
                    } => {
                        let moved: Vec<cpui_render::Stroke> = strokes
                            .iter()
                            .map(|&s| winc_typeset::shift(s, 20.0, *y))
                            .collect();
                        frame.stroke(&moved, *width, *color, clip);
                    }
                    Item::Polygon { points, color, .. } => {
                        let moved: Vec<(f32, f32)> =
                            points.iter().map(|&(px, py)| (px + 20.0, py + y)).collect();
                        frame.polygon(&moved, *color, clip);
                    }
                    _ => {}
                }
            }
        }
    });
    let snapshot = renderer.snapshot().expect("sin captura");
    let (w, h) = (snapshot.width as usize, snapshot.height as usize);
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for row in snapshot.pixels.chunks(w).take(h) {
        for &px in row {
            ppm.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, px as u8]);
        }
    }
    std::fs::write(&output, ppm).expect("no se pudo escribir la imagen");
    println!("{}: {}x{}", output.display(), w, h);
}
