//! Renderiza un Markdown con fórmulas como la vista previa, para ver los cambios.
//!
//! ```sh
//! cargo run -p winc-typeset --example render -- salida.ppm
//! ```
//!
//! Dibuja las fórmulas con la fuente de Noto Sans Math (tiene tabla MATH), para que se
//! vean las variantes verticales de los operadores grandes y el grosor de las líneas.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use cpui_render::{Color, FontSet, FontSpec, FontStack, FontWeight, Renderer};
use winc_typeset::{Colors, Cx, Env, ImageSlot, Item, Memo, Out};

/// 公式用的字体：有 MATH 表，能给出大运算符的纵向变体。
///
/// 可以用 `WINC_MATH_FONT` 换成别的字体文件（手写体、没有 MATH 表的），看线宽和括号。
const MATH_FONT: &str = "/usr/share/fonts/noto/NotoSansMath-Regular.ttf";

/// 要渲染的 Markdown。
const TEXT: &str = r#"
# El render de las fórmulas

En línea: $\int_0^1 x^2\,dx = \frac{1}{3}$, $\sqrt{a^2+b^2}$, $\bar{x}$, $\boxed{E=mc^2}$.

$$
\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}
$$

$$
\sum_{i=1}^{n} i = \frac{n(n+1)}{2} \qquad \prod_{i=1}^{n} i = n!
$$

$$
\oint_C \vec{F}\cdot d\vec{r} = \iint_D \nabla\times\vec{F}\,dA
$$

$$
\frac{\partial u}{\partial t} = \frac{1}{2}\left(\frac{\partial u}{\partial x}+\frac{\partial u}{\partial y}\right)
$$
"#;

fn main() {
    let mut args = std::env::args().skip(1);
    let first = args.next().expect("falta el archivo de salida");
    // Con un solo argumento se usa el texto de ejemplo; con dos, el primero es el Markdown.
    let (text, output, scale) = match args.next() {
        None => (TEXT.to_owned(), PathBuf::from(first), 2.0),
        Some(output) => {
            let text = std::fs::read_to_string(&first).expect("no se pudo leer el Markdown");
            let scale = args
                .next()
                .map(|s| s.parse().expect("la escala debe ser un número"))
                .unwrap_or(2.0);
            (text, PathBuf::from(output), scale)
        }
    };
    let text = text.as_str();
    // La fuente de las fórmulas: `WINC_MATH_FONT` para probar otras.
    let math_font = std::env::var("WINC_MATH_FONT").unwrap_or_else(|_| MATH_FONT.to_owned());
    let math_spec = if std::path::Path::new(&math_font).is_file() {
        FontSpec::Path(math_font.clone().into())
    } else {
        FontSpec::Name(math_font.clone())
    };
    let mut fonts = FontSet::default();
    fonts.ui = vec![FontSpec::Generic(cpui_render::GenericFamily::SansSerif)];
    fonts.mono = vec![FontSpec::Generic(cpui_render::GenericFamily::Monospace)];
    fonts.add(FontStack::monospaced(Vec::new()).weight(FontWeight(400)));
    fonts.add(FontStack::proportional(vec![math_spec.clone()]));

    let width = 640.0;
    let height = 760.0;
    let parsed = winc_preview::markdown::parse(text);
    let images: HashMap<PathBuf, ImageSlot> = HashMap::new();
    let mut renderer = Renderer::offscreen_with(width, height, scale, Color::hex(0xffffff), &fonts)
        .expect("no se pudo crear el renderizador");
    let mut memo = Memo::default();
    let toggled = HashSet::new();
    let mut blocks: Vec<(Vec<Item>, f32)> = Vec::new();
    let mut y = 0.0;
    renderer.draw(|frame| {
        let math_specs = [math_spec.clone()];
        let mut cx = Cx {
            code_wrap: true,
            heading_number: None,
            frame,
            base: 16.0,
            prose: cpui_render::FontKind::Ui,
            math_font: cpui_render::FontKind::Custom(1),
            math_specs: &math_specs,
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
                        let r = cpui_render::Rect::new(rect.x, rect.y + y, rect.w, rect.h);
                        frame.rect_clipped(r, *radius, *color, clip);
                    }
                    Item::Corners { rect, color, radii } => {
                        let r = cpui_render::Rect::new(rect.x, rect.y + y, rect.w, rect.h);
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
                        text.draw(frame, *font, (*x, *baseline + y), *color, clip);
                    }
                    Item::Path {
                        strokes,
                        width,
                        color,
                        ..
                    } => {
                        let moved: Vec<cpui_render::Stroke> = strokes
                            .iter()
                            .map(|&s| winc_typeset::shift(s, 0.0, *y))
                            .collect();
                        frame.stroke(&moved, *width, *color, clip);
                    }
                    Item::Polygon { points, color, .. } => {
                        let moved: Vec<(f32, f32)> =
                            points.iter().map(|&(px, py)| (px, py + y)).collect();
                        frame.polygon(&moved, *color, clip);
                    }
                    // 细线：上边缘对齐到设备像素网格，不足一个像素时按比例调低透明度。
                    Item::Rule { rect, color, .. } => {
                        let scale = frame.scale().max(1e-3);
                        let top = (rect.y * scale).floor() / scale;
                        let (height, alpha) = if rect.h * scale < 1.0 {
                            (1.0 / scale, color.a * rect.h * scale)
                        } else {
                            (rect.h, color.a)
                        };
                        let r = cpui_render::Rect::new(rect.x, top, rect.w, height);
                        frame.rect_clipped(r, 0.0, color.alpha(alpha), clip);
                    }
                    // 字形：按轮廓涂色（导出的 PDF 里按字形编号画）。
                    Item::Glyph {
                        x,
                        baseline,
                        path,
                        gid,
                        size,
                        color,
                        ..
                    } => {
                        let scale = frame.scale().max(1e-3);
                        let Some(mask) = winc_typeset::glyph_mask(path, *gid, *size, scale) else {
                            continue;
                        };
                        let (r, g, b) = (
                            (color.r * 255.0).round() as u8,
                            (color.g * 255.0).round() as u8,
                            (color.b * 255.0).round() as u8,
                        );
                        let mut rgba = Vec::with_capacity(mask.coverage.len() * 4);
                        for &coverage in &mask.coverage {
                            let a = (coverage as f32 / 255.0 * color.a * 255.0).round() as u8;
                            rgba.extend_from_slice(&[r, g, b, a]);
                        }
                        let left = ((*x * scale).round() as i32 + mask.x) as f32 / scale;
                        let top = ((*baseline + y) * scale).round() as i32 as f32 / scale
                            + mask.y as f32 / scale;
                        frame.pixels((left, top), mask.width, mask.height, &rgba, clip);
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
