//! Exportar la vista de Markdown a un PDF vectorial.
//!
//! El PDF se arma con el mismo motor de maquetación que usa la ventana: las mismas fuentes
//! (incrustadas, para que el texto sea seleccionable y se pueda buscar), los mismos colores, las
//! mismas imágenes y el mismo ancho de columna. El documento se reparte en páginas y cada página
//! es un flujo de contenido con los operadores de dibujo del PDF.
//!
//! ```
//! use winc_pdf::{Options, Page, PageNumbers, Theme};
//!
//! let options = Options {
//!     body_size: 12.0,
//!     fonts: Default::default(),
//!     prose: cpui_render::FontKind::Ui,
//!     math: cpui_render::FontKind::Math,
//!     math_specs: Vec::new(),
//!     theme: Theme {
//!         text: cpui_render::Color::hex(0x202020),
//!         muted: cpui_render::Color::hex(0x808080),
//!         accent: cpui_render::Color::hex(0x3574f0),
//!         on_accent: cpui_render::Color::hex(0xffffff),
//!         background: cpui_render::Color::hex(0xffffff),
//!         surface: cpui_render::Color::hex(0xffffff),
//!         dark: false,
//!     },
//!     page: Page::default(),
//!     page_numbers: PageNumbers::Off,
//!     syntax: Box::new(|_| cpui_render::Color::hex(0x0000ff)),
//! };
//! let pdf = winc_pdf::export("# Hola\n\ntexto\n", None, &options).unwrap();
//! assert!(pdf.starts_with(b"%PDF-"));
//! ```

mod content;
mod font;
mod image;
mod layout;
mod options;
mod page;
mod shape;
mod writer;

pub use options::{
    Options, Orientation, Page, PageNumbers, PageSize, SCALE, Theme, classic_syntax, mm_to_pt,
    pt_to_px,
};

use std::fmt::Write as _;
use std::path::Path;

use content::{Geometry, Link, Resources};
use image::ImageData;
use writer::Writer;

/// Exporta el Markdown `text` a un PDF.
///
/// `base` es el directorio del documento: las imágenes relativas se leen de ahí. `options` trae la
/// página (papel y márgenes), el tamaño del texto, las fuentes y los colores. La columna de texto
/// ocupa lo que queda entre los márgenes.
///
/// # Errors
///
/// Devuelve el motivo si no se puede crear el renderizador fuera de pantalla o si no se puede
/// leer una fuente.
pub fn export(text: &str, base: Option<&Path>, options: &Options) -> Result<Vec<u8>, String> {
    let laid = layout::lay(text, base, options)?;
    let geometry = Geometry::new(options);
    let height = geometry.content_height();
    let pages = page::paginate(&laid.blocks, height);
    let mut resolver = font::Resolver::new();
    let mut resources = Resources::default();
    // Primera pasada: saber qué glifos y qué imágenes se usan.
    for (index, page) in pages.iter().enumerate() {
        content::build(
            page,
            index + 1,
            options,
            &geometry,
            &mut resolver,
            &mut resources,
            &laid.images,
        );
    }
    // Recortar las fuentes a los glifos usados: el archivo pesa mucho menos.
    resources.subset_fonts();
    // Segunda pasada: escribir el contenido con los glifos ya recortados.
    let mut contents = Vec::new();
    let mut links = Vec::new();
    for (index, page) in pages.iter().enumerate() {
        let (content, page_links) = content::build(
            page,
            index + 1,
            options,
            &geometry,
            &mut resolver,
            &mut resources,
            &laid.images,
        );
        contents.push(content);
        links.push(page_links);
    }
    write(&contents, &links, &resources, &geometry)
}

/// Exporta el Markdown `text` a PDF y devuelve también una vista previa renderizada
/// de cada página, lista para mostrar en la interfaz al momento de exportar.
///
/// Solo disponible en Linux, donde `winc-preview` renderiza el PDF con Poppler/Cairo.
/// `preview_width`/`preview_height` son el tamaño en píxeles de cada miniatura de página.
///
/// # Errors
///
/// Devuelve el motivo si no se puede crear el renderizador fuera de pantalla, si no se puede
/// leer una fuente, o si el PDF generado no puede ser procesado por el visor de vista previa.
#[cfg(target_os = "linux")]
pub fn export_with_previews(
    text: &str,
    base: Option<&Path>,
    options: &Options,
    preview_width: u32,
    preview_height: u32,
) -> Result<(Vec<u8>, Vec<winc_preview::image::Pixels>), String> {
    let pdf = export(text, base, options)?;
    let doc = winc_preview::pdf::Document::from_bytes(&pdf)?;
    let mut previews = Vec::with_capacity(doc.pages().len());
    for index in 0..doc.pages().len() {
        let pixels = doc.render(index, preview_width, preview_height)?;
        previews.push(pixels);
    }
    Ok((pdf, previews))
}

/// Escribe el PDF: los recursos, las páginas y el índice.
fn write(
    contents: &[String],
    links: &[Vec<Link>],
    resources: &Resources,
    geometry: &Geometry,
) -> Result<Vec<u8>, String> {
    let mut writer = Writer::new();
    // Las fuentes.
    let mut fonts = Vec::new();
    for entry in &resources.fonts {
        let embedded = font::Embedded::write(
            &mut writer,
            &entry.loaded,
            &entry.used,
            entry.subset.as_ref(),
        );
        fonts.push((entry.name.clone(), embedded.id));
    }
    // Las imágenes.
    let mut images = Vec::new();
    for entry in &resources.images {
        images.push((entry.name.clone(), write_image(&mut writer, &entry.data)));
    }
    // Los estados de transparencia.
    let mut states = Vec::new();
    for (alpha, name) in &resources.states {
        let value = f32::from(*alpha) / 255.0;
        let id = writer.object(&format!(
            "<< /Type /ExtGState /ca {value:.4} /CA {value:.4} >>"
        ));
        states.push((name.clone(), id));
    }
    // Las páginas.
    let mut pages = Vec::new();
    for (content, links) in contents.iter().zip(links) {
        // Los enlaces de la página, como anotaciones.
        let mut annotations = Vec::new();
        for link in links {
            let body = format!(
                "<< /Type /Annot /Subtype /Link /Rect [{} {} {} {}] /Border [0 0 0] \
                 /A << /S /URI /URI ({}) >> >>",
                link.rect.x,
                link.rect.y,
                link.rect.right(),
                link.rect.bottom(),
                escape(&link.url),
            );
            annotations.push(writer.object(&body));
        }
        let stream = writer.flate_stream(content.as_bytes());
        let mut body = String::from("/Resources << /ProcSet [/PDF /Text]");
        if !fonts.is_empty() {
            body.push_str(" /Font << ");
            for (name, id) in &fonts {
                let _ = write!(body, "/{name} {id} 0 R ");
            }
            body.push_str(">>");
        }
        if !images.is_empty() {
            body.push_str(" /XObject << ");
            for (name, id) in &images {
                let _ = write!(body, "/{name} {id} 0 R ");
            }
            body.push_str(">>");
        }
        if !states.is_empty() {
            body.push_str(" /ExtGState << ");
            for (name, id) in &states {
                let _ = write!(body, "/{name} {id} 0 R ");
            }
            body.push_str(">>");
        }
        let _ = write!(
            body,
            ">> /MediaBox [0 0 {} {}] /Contents {stream} 0 R",
            geometry.width, geometry.height
        );
        if !annotations.is_empty() {
            body.push_str(" /Annots [");
            for id in &annotations {
                let _ = write!(body, " {id} 0 R");
            }
            body.push(']');
        }
        pages.push(writer.page(&body));
    }
    Ok(writer.finish(&pages))
}

/// Escribe la imagen como un objeto del PDF; devuelve su número.
fn write_image(writer: &mut Writer, data: &ImageData) -> usize {
    // La máscara de transparencia, si la hay, va antes: la imagen la apunta.
    let mask = data.alpha.as_ref().map(|alpha| {
        writer.stream_with_extra(
            alpha,
            &format!(
                " /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray \
                 /BitsPerComponent 8 /DecodeParms << /Predictor 15 /Colors 1 /BitsPerComponent 8 \
                 /Columns {} >>",
                data.width, data.height, data.width
            ),
        )
    });
    let mut extra = format!(
        " /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB \
         /BitsPerComponent 8 /DecodeParms << /Predictor 15 /Colors 3 /BitsPerComponent 8 \
         /Columns {} >>",
        data.width, data.height, data.width
    );
    if let Some(mask) = mask {
        let _ = write!(extra, " /SMask {mask} 0 R");
    }
    writer.stream_with_extra(&data.rgb, &extra)
}

/// Escapa una cadena para un objeto del PDF.
fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}
