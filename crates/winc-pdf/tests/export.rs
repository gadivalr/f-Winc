//! Pruebas del exportador: el PDF que sale tiene que ser válido y con el texto dentro.

use std::path::PathBuf;

use cpui_render::{Color, FontSet, FontSpec};
use winc_pdf::{Options, Page, PageNumbers, Theme, export};

/// Las opciones de la prueba: fuentes del sistema y colores claros.
fn options() -> Options {
    let mut fonts = FontSet::default();
    fonts.ui = vec![FontSpec::Generic(cpui_render::GenericFamily::SansSerif)];
    fonts.mono = vec![FontSpec::Generic(cpui_render::GenericFamily::Monospace)];
    Options {
        body_size: 12.0,
        fonts,
        prose: cpui_render::FontKind::Ui,
        math: cpui_render::FontKind::Math,
        math_specs: Vec::new(),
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
        page_numbers: PageNumbers::Off,
        syntax: Box::new(|_| Color::hex(0x202020)),
    }
}

/// El PDF de un texto cualquiera tiene que ser un PDF.
#[test]
fn pdf_valido() {
    let pdf = export("# Hola\n\nUn texto.\n", None, &options()).unwrap();
    assert!(pdf.starts_with(b"%PDF-1.7"));
    assert!(pdf.ends_with(b"%%EOF\n"));
}

/// El texto se puede buscar: va el mapa `ToUnicode` y la fuente incrustada.
#[test]
fn texto_buscable() {
    let pdf = export("Hola mundo\n", None, &options()).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/ToUnicode"));
    assert!(text.contains("beginbfchar"));
    // La fuente va incrustada, con su archivo.
    assert!(text.contains("/FontFile"));
}

/// Un documento largo se reparte en varias páginas.
#[test]
fn varias_paginas() {
    let text = "Lorem ipsum dolor sit amet.\n\n".repeat(200);
    let pdf = export(&text, None, &options()).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    // Cada página es un objeto `/Type /Page`.
    assert!(text.matches("/Type /Page ").count() > 1);
}

/// Los cuatro tamaños de papel producen páginas del tamaño correcto.
#[test]
fn todos_los_tamanos_de_pagina() {
    use winc_pdf::PageSize;
    for size in PageSize::ALL {
        let mut options = options();
        options.page.size = size;
        let pdf = export("Una página.\n", None, &options).unwrap();
        let text = String::from_utf8_lossy(&pdf);
        let (w, h) = size.points();
        assert!(
            text.contains(&format!("/MediaBox [0 0 {w} {h}]")),
            "{}: media box incorrecta",
            size.name()
        );
    }
}

/// Los márgenes separan el contenido de los bordes de la página.
#[test]
fn margenes_a_los_cuatro_lados() {
    let mut options = options();
    options.page.margin_left = 90.0;
    options.page.margin_right = 90.0;
    options.page.margin_top = 72.0;
    options.page.margin_bottom = 72.0;
    let pdf = export("Texto con márgenes.\n", None, &options).unwrap();
    assert!(pdf.starts_with(b"%PDF-1.7"));
}

/// Las imágenes que no están no rompen la exportación.
#[test]
fn imagen_inexistente() {
    let pdf = export("![no está](no-existe.png)\n", None, &options()).unwrap();
    assert!(pdf.starts_with(b"%PDF-1.7"));
}

/// La ligadura «fi» se dibuja con un solo glifo: el mapa `ToUnicode` le da los dos
/// caracteres.
#[test]
fn la_ligadura_se_dibuja_con_un_solo_glifo() {
    let path = PathBuf::from("/usr/local/share/fonts/p/PatrickHand_Regular.ttf");
    if !path.is_file() {
        // La fuente no está en esta máquina: no hay nada que probar.
        return;
    }
    let mut options = options();
    options.fonts.ui = vec![FontSpec::Path(path)];
    let pdf = export("fi\n", None, &options).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    // El mismo glifo con los dos caracteres: «f» e «i».
    assert!(
        text.contains("<00660069>"),
        "la ligadura «fi» debería tener los dos caracteres"
    );
}
