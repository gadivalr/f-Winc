//! Maquetar el Markdown con el mismo motor que usa la ventana.
//!
//! Se usa el mismo [`winc_typeset::Cx`] que la vista previa, con la misma columna, el mismo
//! tamaño de texto y los mismos colores: lo que sale de aquí se ve igual en la pantalla y en el
//! PDF.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use cpui_render::{FontSpec, FontWeight, GenericFamily, OutlineFont, Renderer};
use winc_preview::image::Picture;
use winc_preview::markdown::{Block as MdBlock, Markdown};
use winc_typeset::{Colors, Cx, Env, ImageSlot, Item, Memo, Out, margins};

use crate::content::column_width;
use crate::options::{Options, pt_to_px};

/// Un bloque maquetado: su posición en el documento y lo que hay que dibujar.
pub(crate) struct Block {
    /// La posición vertical del bloque (píxeles lógicos, desde el principio del contenido).
    pub top: f32,
    /// La altura del bloque.
    pub height: f32,
    /// Los elementos, con las coordenadas relativas al bloque.
    pub items: Vec<Item>,
}

/// El documento maquetado: los bloques y las imágenes leídas.
pub(crate) struct Laid {
    /// Los bloques, en orden.
    pub blocks: Vec<Block>,
    /// Las imágenes leídas, por ruta.
    pub images: HashMap<PathBuf, ImageSlot>,
}

/// Maqueta el Markdown `text` y devuelve los bloques y las imágenes.
///
/// `base` es el directorio del documento: las imágenes relativas se leen de ahí.
pub(crate) fn lay(text: &str, base: Option<&Path>, options: &Options) -> Result<Laid, String> {
    let parsed = winc_preview::markdown::parse(text);
    // Primera pasada: descubrir qué imágenes hay que leer.
    let mut images: HashMap<PathBuf, ImageSlot> = HashMap::new();
    let (_, wanted) = typeset(&parsed, options, base, &images)?;
    // Leerlas: sin la imagen no se sabe su tamaño, y el tamaño cambia el texto que la rodea.
    for (path, _) in wanted {
        let slot = match read_picture(&path) {
            Some(picture) => ImageSlot::Ready {
                width: picture.width,
                height: picture.height,
                density: picture.density,
                picture: Some(Arc::new(picture)),
                pixels: Vec::new(),
                drawing: Vec::new(),
            },
            None => ImageSlot::Failed,
        };
        images.insert(path, slot);
    }
    // Segunda pasada: maquetar con las imágenes ya leídas.
    let (blocks, _) = typeset(&parsed, options, base, &images)?;
    Ok(Laid { blocks, images })
}

/// Los bloques maquetados y las imágenes que faltan por leer (la ruta y el texto del Markdown).
type Typeset = (Vec<Block>, Vec<(PathBuf, String)>);

/// Maqueta los bloques de `parsed` con las imágenes de `images`.
///
/// Devuelve los bloques y las imágenes que faltan por leer.
fn typeset(
    parsed: &Markdown,
    options: &Options,
    base: Option<&Path>,
    images: &HashMap<PathBuf, ImageSlot>,
) -> Result<Typeset, String> {
    let mut renderer = Renderer::offscreen_with(
        column_width(options.page),
        100.0,
        1.0,
        options.theme.background,
        &options.fonts,
    )
    .map_err(|e| e.to_string())?;
    // El caché de maquetación no se comparte entre las dos pasadas: las imágenes cambian su tamaño.
    let mut memo = Memo::default();
    let toggled = HashSet::new();
    let mut blocks = Vec::new();
    let mut wanted = Vec::new();
    // La maqueta cuenta en píxeles lógicos; el tamaño del texto viene en puntos.
    let width = column_width(options.page);
    let body = pt_to_px(options.body_size);
    renderer.draw(|frame| {
        let theme = options.theme;
        let syntax = &options.syntax;
        let token = |kind| syntax(kind);
        let mut cx = Cx {
            code_wrap: true,
            heading_number: None,
            frame,
            base: body,
            prose: options.prose,
            math_font: options.math,
            math_specs: &options.math_specs,
            token: &token,
            surface: theme.surface,
            accent: theme.accent,
            colors: Colors::new(theme.text, theme.muted, theme.accent, theme.dark),
            dark: theme.dark,
            images,
            image_path: &|url| image_path(url, base),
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
            color: theme.text,
            depth: 0,
        };
        let mut y = 0.0;
        let mut below: Option<f32> = None;
        // Los bloques con el mismo contenido se abren y cierran por separado: se lleva la cuenta
        // de cuántos van, como en la vista previa.
        let mut repeats: HashMap<u64, u32> = HashMap::new();
        for (block, &hash) in parsed.blocks.iter().zip(&parsed.hashes) {
            cx.repeat = if has_toggles(block) {
                *repeats.entry(hash).and_modify(|n| *n += 1).or_insert(0)
            } else {
                0
            };
            let (margin_top, margin_bottom) = margins(block, body, false);
            if let Some(below) = below {
                y += below.max(margin_top);
            }
            cx.text.clear();
            cx.chars = 0;
            cx.toggles.clear();
            cx.memo.take_touched();
            cx.raw = None;
            cx.cell = None;
            cx.preedit = false;
            let mut out = Out::default();
            let flow = cx.block(block, 0.0, 0.0, width, env, &mut out);
            blocks.push(Block {
                top: y,
                height: flow.height,
                items: out.items,
            });
            y += flow.height;
            below = Some(margin_bottom);
        }
        wanted = std::mem::take(&mut cx.wanted);
    });
    Ok((blocks, wanted))
}

/// Si el bloque tiene algo que se puede abrir y cerrar (`<details>`, un diagrama de mermaid).
fn has_toggles(block: &MdBlock) -> bool {
    match block {
        MdBlock::Details { .. } => true,
        MdBlock::Code { lang, .. } => lang == "mermaid",
        MdBlock::Quote(_, inner) | MdBlock::Footnote(_, inner) => inner.iter().any(has_toggles),
        MdBlock::List(_, items) => (items.iter()).any(|item| item.blocks.iter().any(has_toggles)),
        _ => false,
    }
}

/// La ruta local de la imagen `url`: las de la red no se pueden leer al exportar.
fn image_path(url: &str, base: Option<&Path>) -> Option<PathBuf> {
    if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("data:") {
        return None;
    }
    let path = Path::new(url);
    if path.is_absolute() {
        Some(path.to_path_buf())
    } else {
        base.map(|base| base.join(path))
    }
}

/// Lee la imagen de `path`: los SVG se dibujan con las fuentes del sistema.
fn read_picture(path: &Path) -> Option<Picture> {
    if winc_preview::image::is_svg(path) {
        let text = std::fs::read_to_string(path).ok()?;
        winc_preview::svg::load(&text, path.parent(), Some(glyphs())).ok()
    } else {
        winc_preview::image::load(path).ok()
    }
}

/// Las fuentes del sistema para el texto de los SVG, las mismas que usa la vista previa.
fn glyphs() -> Arc<dyn winc_preview::svg::Glyphs> {
    static GLYPHS: OnceLock<Arc<SystemGlyphs>> = OnceLock::new();
    GLYPHS
        .get_or_init(|| Arc::new(SystemGlyphs(cpui_render::OutlineFonts::new())))
        .clone()
}

/// Los glifos de los SVG, sacados de las fuentes del sistema.
struct SystemGlyphs(cpui_render::OutlineFonts);

impl winc_preview::svg::Glyphs for SystemGlyphs {
    fn glyph(
        &self,
        families: &[String],
        weight: u16,
        italic: bool,
        c: char,
    ) -> Option<winc_preview::svg::Glyph> {
        let fonts = outline_fonts(families);
        self.0
            .glyph(outline_font(&fonts, weight, italic), c)
            .map(|glyph| winc_preview::svg::Glyph {
                outline: glyph.outline,
                advance: glyph.advance,
            })
    }

    fn metrics(
        &self,
        families: &[String],
        weight: u16,
        italic: bool,
    ) -> winc_preview::svg::FontMetrics {
        let fonts = outline_fonts(families);
        let metrics = self.0.metrics(outline_font(&fonts, weight, italic));
        winc_preview::svg::FontMetrics {
            ascent: metrics.ascent,
            descent: metrics.descent,
            x_height: metrics.x_height,
        }
    }
}

/// Convierte los nombres de familia de los SVG en peticiones de fuente: los nombres genéricos
/// (`serif`, `monospace`) toman la fuente del sistema de ese tipo.
fn outline_fonts(families: &[String]) -> Vec<FontSpec> {
    let spec = |name: &String| {
        GenericFamily::from_name(name)
            .map_or_else(|| FontSpec::Name(name.clone()), FontSpec::Generic)
    };
    families.iter().map(spec).collect()
}

/// La petición de los glifos de `fonts` con el peso `weight` y la inclinación `italic`.
fn outline_font(fonts: &[FontSpec], weight: u16, italic: bool) -> OutlineFont<'_> {
    let font = OutlineFont::new(fonts).weight(FontWeight(weight));
    if italic { font.italic() } else { font }
}
