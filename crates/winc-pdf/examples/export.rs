//! Exporta un Markdown a PDF, para probar el exportador sin abrir la aplicación.
//!
//! ```sh
//! cargo run -p winc-pdf --example export -- entrada.md salida.pdf
//! ```

use std::path::PathBuf;

use cpui_render::{Color, FontSet, FontSpec, FontStack, FontWeight};
use winc_pdf::{Options, Page, PageNumbers, Theme, export};

fn main() {
    let mut args = std::env::args().skip(1);
    let input = PathBuf::from(args.next().expect("falta el Markdown de entrada"));
    let output = PathBuf::from(args.next().expect("falta el PDF de salida"));
    let text = std::fs::read_to_string(&input).expect("no se pudo leer el Markdown");

    // Las fuentes: como en la aplicación, el terminal, el texto y las fórmulas.
    let mut fonts = FontSet::default();
    fonts.ui = vec![FontSpec::Generic(cpui_render::GenericFamily::SansSerif)];
    fonts.mono = vec![FontSpec::Generic(cpui_render::GenericFamily::Monospace)];
    fonts.add(FontStack::monospaced(Vec::new()).weight(FontWeight(400)));
    // La fuente de las fórmulas: Noto Sans Math tiene tabla MATH (variantes verticales,
    // grosores de las líneas), como en la aplicación.
    //
    // `WINC_MATH_FONT` la cambia, para probar otras fuentes (las que no tienen MATH).
    let math_font = std::env::var("WINC_MATH_FONT")
        .unwrap_or_else(|_| "/usr/share/fonts/noto/NotoSansMath-Regular.ttf".to_owned());
    fonts.add(FontStack::proportional(vec![FontSpec::Path(
        math_font.clone().into(),
    )]));

    let options = Options {
        body_size: 12.0,
        fonts,
        prose: cpui_render::FontKind::Ui,
        math: cpui_render::FontKind::Custom(1),
        math_specs: vec![FontSpec::Path(math_font.into())],
        theme: Theme {
            text: Color::hex(0x202020),
            muted: Color::hex(0x6b6b6b),
            accent: Color::hex(0x3574f0),
            on_accent: Color::hex(0xffffff),
            background: Color::hex(0xffffff),
            surface: Color::hex(0xf6f6f6),
            dark: false,
        },
        page: Page::default(),
        page_numbers: match std::env::var("WINC_PAGE_NUMBERS").as_deref() {
            Ok("center") => PageNumbers::Center,
            Ok("right") => PageNumbers::Right,
            Ok("left") => PageNumbers::Left,
            _ => PageNumbers::Off,
        },
        syntax: Box::new(|kind| match kind {
            winc_syntax::TokenKind::Keyword => Color::hex(0xcf222e),
            winc_syntax::TokenKind::String => Color::hex(0x0a3069),
            winc_syntax::TokenKind::Comment => Color::hex(0x6e7781),
            winc_syntax::TokenKind::Number => Color::hex(0x0550ae),
            winc_syntax::TokenKind::Function => Color::hex(0x8250df),
            _ => Color::hex(0x202020),
        }),
    };
    let pdf = export(&text, input.parent(), &options).expect("no se pudo exportar");
    std::fs::write(&output, pdf).expect("no se pudo escribir el PDF");
    println!(
        "{}: {} bytes",
        output.display(),
        std::fs::metadata(&output).unwrap().len()
    );
}
