//! Convertir los elementos maquetados en el flujo de contenido del PDF.
//!
//! Cada elemento se traduce a los operadores de dibujo del PDF: el texto se escribe con la fuente
//! incrustada (con las correcciones de ancho para que caiga donde caía en la pantalla), los
//! rectángulos redondeados se trazan con curvas, las imágenes se ponen como objetos y los enlaces
//! se anotan en la página.

// Los operadores del PDF se escriben uno por línea: el salto va dentro del formato.
#![allow(clippy::write_with_newline, reason = "los operadores del PDF van uno por línea")]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cpui_render::{Rect, Stroke};
use winc_typeset::{ImageSlot, Item};

use crate::font::{self, FaceUse, Loaded, Resolver, Used};
use crate::image::{self, ImageData};
use crate::options::{Options, Page as Sheet, SCALE};
use crate::page::Page;

/// El margen mínimo a los lados de la página, en puntos.
const MIN_MARGIN: f32 = 18.0;
/// La inclinación con la que se simula la cursiva, en grados.
const OBLIQUE_DEGREES: f32 = 10.0;
/// La constante de la curva que aproxima un cuarto de círculo.
const KAPPA: f32 = 0.552_284_8;

/// La geometría de la página: el tamaño, los márgenes y la escala.
pub(crate) struct Geometry {
    /// El ancho de la página, en puntos.
    pub width: f32,
    /// El alto de la página, en puntos.
    pub height: f32,
    /// El margen de la izquierda, en puntos.
    pub left: f32,
    /// El margen de arriba, en puntos.
    pub top: f32,
    /// El margen de abajo, en puntos.
    pub bottom: f32,
    /// Los puntos por píxel lógico.
    pub scale: f32,
}

/// Los márgenes de la página, ya limitados para que siempre quede columna: izquierda, derecha,
/// arriba y abajo, en puntos.
fn margins(page: Sheet) -> (f32, f32, f32, f32) {
    (
        page.margin_left.max(MIN_MARGIN),
        page.margin_right.max(MIN_MARGIN),
        page.margin_top.max(0.0),
        page.margin_bottom.max(0.0),
    )
}

/// El ancho de la columna de texto, en píxeles lógicos: lo que queda entre los márgenes.
///
/// La columna se adapta al papel: si los márgenes son estrechos, la columna es más ancha, y al
/// revés. El tamaño del texto no cambia.
pub(crate) fn column_width(page: Sheet) -> f32 {
    let (width, _) = page.points();
    let (left, right, _, _) = margins(page);
    ((width - left - right).max(MIN_MARGIN) / SCALE).max(1.0)
}

impl Geometry {
    /// La geometría de la página de `options`.
    pub fn new(options: &Options) -> Geometry {
        let (width, height) = options.page.points();
        let (margin_left, _, margin_top, margin_bottom) = margins(options.page);
        // La columna ocupa todo lo que queda entre los márgenes.
        Geometry {
            width,
            height,
            left: margin_left,
            top: margin_top,
            bottom: margin_bottom,
            scale: SCALE,
        }
    }

    /// El alto del área de contenido, en píxeles lógicos.
    pub fn content_height(&self) -> f32 {
        ((self.height - self.top - self.bottom) / self.scale).max(1.0)
    }

    /// La coordenada horizontal, en puntos.
    fn x(&self, x: f32) -> f32 {
        self.left + x * self.scale
    }

    /// La coordenada vertical, en puntos (en el PDF el eje crece hacia arriba).
    fn y(&self, y: f32) -> f32 {
        self.height - self.top - y * self.scale
    }
}

/// Una fuente del PDF.
pub(crate) struct FontEntry {
    /// La fuente.
    pub loaded: Arc<Loaded>,
    /// Lo que se usó de ella.
    pub used: Used,
    /// El nombre en el PDF (`/F1`).
    pub name: String,
    /// El recorte de la fuente a los glifos usados; `None` si no se pudo recortar.
    pub subset: Option<font::Subset>,
}

/// Una imagen del PDF.
pub(crate) struct ImageEntry {
    /// La ruta del archivo de la imagen.
    pub path: PathBuf,
    /// Los datos de la imagen.
    pub data: ImageData,
    /// El nombre en el PDF (`/Im1`).
    pub name: String,
}

/// Los recursos que usan las páginas: las fuentes, las imágenes y la transparencia.
#[derive(Default)]
pub(crate) struct Resources {
    /// Las fuentes, en el orden en que se pudieron por primera vez.
    pub fonts: Vec<FontEntry>,
    /// Las imágenes, en el orden en que se pudieron por primera vez.
    pub images: Vec<ImageEntry>,
    /// Los estados de transparencia: la opacidad y su nombre en el PDF.
    pub states: Vec<(u8, String)>,
}

impl Resources {
    /// El nombre de la fuente `loaded` en el PDF; la añade si no estaba.
    fn font(&mut self, loaded: &Arc<Loaded>) -> String {
        if let Some(found) = self
            .fonts
            .iter()
            .find(|entry| Arc::ptr_eq(&entry.loaded, loaded))
        {
            return found.name.clone();
        }
        let name = format!("F{}", self.fonts.len() + 1);
        self.fonts.push(FontEntry {
            loaded: loaded.clone(),
            used: Used::default(),
            name: name.clone(),
            subset: None,
        });
        name
    }

    /// Recorta cada fuente a los glifos que se usaron.
    pub(crate) fn subset_fonts(&mut self) {
        for entry in &mut self.fonts {
            entry.subset = font::subset(&entry.loaded, &entry.used);
        }
    }

    /// El número del glifo `old` en el PDF: el del subconjunto de la fuente.
    fn gid(&self, loaded: &Arc<Loaded>, old: u16) -> u16 {
        self.fonts
            .iter()
            .find(|entry| Arc::ptr_eq(&entry.loaded, loaded))
            .and_then(|entry| entry.subset.as_ref())
            .map_or(old, |subset| subset.gid(old))
    }

    /// Anota el uso del glifo `glyph` del carácter `c` en la fuente `loaded`.
    fn use_glyph(&mut self, loaded: &Arc<Loaded>, glyph: u16, c: char) {
        if let Some(entry) = self
            .fonts
            .iter_mut()
            .find(|entry| Arc::ptr_eq(&entry.loaded, loaded))
        {
            entry.used.add(glyph, c);
        }
    }

    /// El nombre de la imagen de `path` en el PDF; la añade si no estaba.
    fn image(&mut self, path: &Path, data: ImageData) -> String {
        if let Some(found) = self.images.iter().find(|entry| entry.path == path) {
            return found.name.clone();
        }
        let name = format!("Im{}", self.images.len() + 1);
        self.images.push(ImageEntry {
            path: path.to_path_buf(),
            data,
            name: name.clone(),
        });
        name
    }

    /// El nombre del estado de transparencia `alpha`; `None` si la opacidad es completa.
    fn state(&mut self, alpha: f32) -> Option<String> {
        if alpha >= 0.999 {
            return None;
        }
        let key = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        if let Some((_, name)) = self.states.iter().find(|(value, _)| *value == key) {
            return Some(name.clone());
        }
        let name = format!("GS{}", self.states.len() + 1);
        self.states.push((key, name.clone()));
        Some(name)
    }
}

/// Un enlace de la página: el rectángulo y la dirección.
pub(crate) struct Link {
    /// El rectángulo, en puntos.
    pub rect: Rect,
    /// La dirección.
    pub url: String,
}

/// Escribe el contenido de la página `page`.
///
/// Devuelve el flujo de contenido y los enlaces de la página.
pub(crate) fn build(
    page: &Page,
    options: &Options,
    geometry: &Geometry,
    resolver: &mut Resolver,
    resources: &mut Resources,
    images: &HashMap<PathBuf, ImageSlot>,
) -> (String, Vec<Link>) {
    let mut out = String::new();
    let mut links = Vec::new();
    // El fondo de la página.
    let background = options.theme.background;
    let _ = write!(
        out,
        "q\n{} {} {} rg\n0 0 {} {} re f\nQ\n",
        background.r,
        background.g,
        background.b,
        geometry.width,
        geometry.height
    );
    for item in &page.items {
        match item {
            Item::Text { .. } => text(item, options, geometry, resolver, resources, &mut out),
            Item::Fill { .. } | Item::Corners { .. } => {
                shape(item, geometry, resources, &mut out)
            }
            Item::Image { .. } => image_item(item, geometry, resources, images, &mut out),
            Item::Path { .. } => path(item, geometry, resources, &mut out),
            Item::Polygon { .. } => polygon(item, geometry, resources, &mut out),
            Item::Check { .. } => check(item, options, geometry, &mut out),
            Item::Link { rect, url, .. } => links.push(Link {
                rect: Rect::new(
                    geometry.x(rect.x),
                    geometry.y(rect.bottom()),
                    rect.w * geometry.scale,
                    rect.h * geometry.scale,
                ),
                url: url.to_string(),
            }),
            // Los demás elementos no se dibujan.
            Item::Spot { .. } | Item::Code { .. } | Item::Table { .. } => {}
        }
    }
    (out, links)
}

/// Escribe el texto del elemento.
fn text(
    item: &Item,
    options: &Options,
    geometry: &Geometry,
    resolver: &mut Resolver,
    resources: &mut Resources,
    out: &mut String,
) {
    let Item::Text {
        x,
        baseline,
        text,
        font,
        color,
        span,
    } = item
    else {
        return;
    };
    let size = font.size * geometry.scale;
    if size <= 0.0 {
        return;
    }
    let Some(face) = resolver.face(&options.fonts, font.kind, font.weight.0, font.italic) else {
        return;
    };
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return;
    }
    // El ancho de cada carácter, según la maquetación.
    let advances = span
        .as_ref()
        .map(|span| &*span.advances)
        .filter(|advances| advances.len() == chars.len());
    out.push_str("q\n");
    if let Some(state) = resources.state(color.a) {
        let _ = write!(out, "/{state} gs\n");
    }
    let _ = write!(
        out,
        "{} {} {} rg\n{} {} {} RG\nBT\n",
        color.r, color.g, color.b, color.r, color.g, color.b
    );
    // La negrita que la fuente no tiene se simula con un trazo.
    if face.bold > 0.0 {
        let _ = write!(out, "2 Tr\n{} w\n", face.bold * size);
    }
    // La cursiva que la fuente no tiene se simula inclinando el texto.
    let slant = if face.faux_italic {
        OBLIQUE_DEGREES.to_radians().tan()
    } else {
        0.0
    };
    let _ = write!(
        out,
        "1 0 {slant} 1 {} {} Tm\n",
        geometry.x(*x),
        geometry.y(*baseline)
    );
    show(&runs(&face, resolver, &chars), advances, size, geometry, resources, out);
    out.push_str("ET\nQ\n");
}

/// Los trozos de texto y la fuente con la que se dibuja cada uno.
struct Run {
    /// La fuente del trozo.
    loaded: Arc<Loaded>,
    /// Los caracteres del trozo y su glifo.
    chars: Vec<(usize, char, u16)>,
}

/// Reparte los caracteres de `chars` entre las fuentes que los tienen.
fn runs(face: &FaceUse, resolver: &mut Resolver, chars: &[char]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (at, &c) in chars.iter().enumerate() {
        let (loaded, glyph) = match face.loaded.glyph(c) {
            Some(glyph) => (face.loaded.clone(), glyph),
            None => match resolver.fallback(c) {
                Some(fallback) => match fallback.glyph(c) {
                    Some(glyph) => (fallback, glyph),
                    None => (face.loaded.clone(), 0),
                },
                None => (face.loaded.clone(), 0),
            },
        };
        match runs.last_mut() {
            Some(run) if Arc::ptr_eq(&run.loaded, &loaded) => run.chars.push((at, c, glyph)),
            _ => runs.push(Run {
                loaded,
                chars: vec![(at, c, glyph)],
            }),
        }
    }
    runs
}

/// Escribe los trozos de texto, corrigiendo los anchos para que caigan donde caían en la pantalla.
fn show(
    runs: &[Run],
    advances: Option<&[f32]>,
    size: f32,
    geometry: &Geometry,
    resources: &mut Resources,
    out: &mut String,
) {
    for run in runs {
        let name = resources.font(&run.loaded);
        let _ = write!(out, "/{name} {size} Tf\n");
        let mut parts: Vec<String> = Vec::new();
        let mut hex = String::new();
        for &(at, c, glyph) in &run.chars {
            resources.use_glyph(&run.loaded, glyph, c);
            // El glifo del PDF: el del subconjunto de la fuente.
            let _ = write!(hex, "{:04X}", resources.gid(&run.loaded, glyph));
            // La corrección: el ancho que la fuente da menos el que la maquetación pidió.
            let natural = run.loaded.advance_of(c, size);
            let wanted = advances.map_or(natural, |advances| advances[at] * geometry.scale);
            let correction = (natural - wanted) * 1000.0 / size;
            if correction.abs() > 0.05 {
                parts.push(format!("<{hex}>"));
                hex.clear();
                parts.push(format!("{correction:.2}"));
            }
        }
        if !hex.is_empty() {
            parts.push(format!("<{hex}>"));
        }
        let _ = write!(out, "[{}] TJ\n", parts.join(" "));
    }
}

/// Escribe un rectángulo (con las esquinas redondeadas) y lo rellena.
fn shape(
    item: &Item,
    geometry: &Geometry,
    resources: &mut Resources,
    out: &mut String,
) {
    let (rect, color, radii) = match item {
        Item::Fill {
            rect,
            color,
            radius,
        } => (*rect, *color, [*radius; 4]),
        Item::Corners {
            rect,
            color,
            radii,
        } => (*rect, *color, *radii),
        _ => return,
    };
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    out.push_str("q\n");
    if let Some(state) = resources.state(color.a) {
        let _ = write!(out, "/{state} gs\n");
    }
    let _ = write!(out, "{} {} {} rg\n", color.r, color.g, color.b);
    rounded(out, rect, radii, geometry);
    out.push_str("f\nQ\n");
}

/// Escribe el camino de un rectángulo con las esquinas redondeadas.
fn rounded(out: &mut String, rect: Rect, radii: [f32; 4], geometry: &Geometry) {
    let x = geometry.x(rect.x);
    let y = geometry.y(rect.y + rect.h);
    let w = rect.w * geometry.scale;
    let h = rect.h * geometry.scale;
    let max = w.min(h) / 2.0;
    let radius = |value: f32| value.min(max).max(0.0);
    let (tl, tr, br, bl) = (
        radius(radii[0]),
        radius(radii[1]),
        radius(radii[2]),
        radius(radii[3]),
    );
    let (x1, y1) = (x + w, y + h);
    let _ = write!(out, "{} {} m\n", x + bl, y);
    let _ = write!(out, "{} {} l\n", x1 - br, y);
    if br > 0.0 {
        let k = KAPPA * br;
        let _ = write!(
            out,
            "{} {} {} {} {} {} c\n",
            x1 - br + k,
            y,
            x1,
            y + br - k,
            x1,
            y + br
        );
    }
    let _ = write!(out, "{} {} l\n", x1, y1 - tr);
    if tr > 0.0 {
        let k = KAPPA * tr;
        let _ = write!(
            out,
            "{} {} {} {} {} {} c\n",
            x1,
            y1 - tr + k,
            x1 - tr + k,
            y1,
            x1 - tr,
            y1
        );
    }
    let _ = write!(out, "{} {} l\n", x + tl, y1);
    if tl > 0.0 {
        let k = KAPPA * tl;
        let _ = write!(
            out,
            "{} {} {} {} {} {} c\n",
            x + tl - k,
            y1,
            x,
            y1 - tl + k,
            x,
            y1 - tl
        );
    }
    let _ = write!(out, "{} {} l\n", x, y + bl);
    if bl > 0.0 {
        let k = KAPPA * bl;
        let _ = write!(
            out,
            "{} {} {} {} {} {} c\n",
            x,
            y + bl - k,
            x + bl - k,
            y,
            x + bl,
            y
        );
    }
    out.push_str("h\n");
}

/// Escribe la imagen del elemento.
fn image_item(
    item: &Item,
    geometry: &Geometry,
    resources: &mut Resources,
    images: &HashMap<PathBuf, ImageSlot>,
    out: &mut String,
) {
    let Item::Image { rect, path, .. } = item else {
        return;
    };
    let Some(ImageSlot::Ready {
        picture: Some(picture),
        ..
    }) = images.get(path)
    else {
        return;
    };
    let display = (rect.w.round() as u32, rect.h.round() as u32);
    let Some(data) = image::data(picture, display) else {
        return;
    };
    let name = resources.image(path, data);
    let w = rect.w * geometry.scale;
    let h = rect.h * geometry.scale;
    let _ = write!(
        out,
        "q\n{} 0 0 {} {} {} cm\n/{} Do\nQ\n",
        w,
        h,
        geometry.x(rect.x),
        geometry.y(rect.y + rect.h),
        name
    );
}

/// Escribe las líneas del elemento.
fn path(
    item: &Item,
    geometry: &Geometry,
    resources: &mut Resources,
    out: &mut String,
) {
    let Item::Path {
        strokes,
        width,
        color,
        ..
    } = item
    else {
        return;
    };
    if strokes.is_empty() || *width <= 0.0 {
        return;
    }
    out.push_str("q\n");
    if let Some(state) = resources.state(color.a) {
        let _ = write!(out, "/{state} gs\n");
    }
    let _ = write!(
        out,
        "{} {} {} RG\n{} w\n1 J\n1 j\n",
        color.r,
        color.g,
        color.b,
        width * geometry.scale
    );
    for &stroke in strokes.iter() {
        match stroke {
            Stroke::Line(x0, y0, x1, y1) => {
                let _ = write!(
                    out,
                    "{} {} m\n{} {} l\nS\n",
                    geometry.x(x0),
                    geometry.y(y0),
                    geometry.x(x1),
                    geometry.y(y1)
                );
            }
            Stroke::Circle(cx, cy, r) => {
                arc(out, cx, cy, r, 0.0, std::f32::consts::TAU, geometry);
                out.push_str("S\n");
            }
            Stroke::Arc(cx, cy, r, from, to) => {
                arc(out, cx, cy, r, from, to, geometry);
                out.push_str("S\n");
            }
            _ => {}
        }
    }
    out.push_str("Q\n");
}

/// Escribe un arco como una cadena de curvas.
fn arc(out: &mut String, cx: f32, cy: f32, r: f32, from: f32, to: f32, geometry: &Geometry) {
    let sweep = to - from;
    let steps = (sweep.abs() / std::f32::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let step = sweep / steps as f32;
    let point = |angle: f32| (cx + r * angle.cos(), cy + r * angle.sin());
    let (x0, y0) = point(from);
    let _ = write!(out, "{} {} m\n", geometry.x(x0), geometry.y(y0));
    for i in 0..steps {
        let (px, py) = point(from + step * i as f32);
        let (nx, ny) = point(from + step * (i + 1) as f32);
        // El control de la curva: cuatro tercios de la tangente en cada extremo.
        let k = 4.0 / 3.0 * (step / 4.0).tan() * r;
        let (tx, ty) = (nx - px, ny - py);
        let len = (tx * tx + ty * ty).sqrt().max(1e-6);
        let (c1x, c1y) = (px + tx / len * k, py + ty / len * k);
        let (c2x, c2y) = (nx - tx / len * k, ny - ty / len * k);
        let _ = write!(
            out,
            "{} {} {} {} {} {} c\n",
            geometry.x(c1x),
            geometry.y(c1y),
            geometry.x(c2x),
            geometry.y(c2y),
            geometry.x(nx),
            geometry.y(ny)
        );
    }
}

/// Escribe el polígono del elemento y lo rellena.
fn polygon(
    item: &Item,
    geometry: &Geometry,
    resources: &mut Resources,
    out: &mut String,
) {
    let Item::Polygon { points, color, .. } = item else {
        return;
    };
    if points.len() < 3 {
        return;
    }
    out.push_str("q\n");
    if let Some(state) = resources.state(color.a) {
        let _ = write!(out, "/{state} gs\n");
    }
    let _ = write!(out, "{} {} {} rg\n", color.r, color.g, color.b);
    for (i, &(x, y)) in points.iter().enumerate() {
        if i == 0 {
            let _ = write!(out, "{} {} m\n", geometry.x(x), geometry.y(y));
        } else {
            let _ = write!(out, "{} {} l\n", geometry.x(x), geometry.y(y));
        }
    }
    out.push_str("h\nf\nQ\n");
}

/// Escribe la casilla de una lista de tareas.
fn check(
    item: &Item,
    options: &Options,
    geometry: &Geometry,
    out: &mut String,
) {
    let Item::Check {
        rect,
        checked,
        ..
    } = item
    else {
        return;
    };
    let theme = options.theme;
    if *checked {
        out.push_str("q\n");
        let _ = write!(out, "{} {} {} rg\n", theme.accent.r, theme.accent.g, theme.accent.b);
        rounded(out, *rect, [3.0; 4], geometry);
        out.push_str("f\n");
        let (x, y, w, h) = (rect.x, rect.y, rect.w, rect.h);
        let mark = [
            Stroke::Line(x + w * 0.26, y + h * 0.52, x + w * 0.43, y + h * 0.69),
            Stroke::Line(x + w * 0.43, y + h * 0.69, x + w * 0.75, y + h * 0.33),
        ];
        let _ = write!(
            out,
            "{} {} {} RG\n{} w\n1 J\n1 j\n",
            theme.on_accent.r,
            theme.on_accent.g,
            theme.on_accent.b,
            1.5 * geometry.scale
        );
        for line in mark {
            let Stroke::Line(x0, y0, x1, y1) = line else {
                continue;
            };
            let _ = write!(
                out,
                "{} {} m\n{} {} l\nS\n",
                geometry.x(x0),
                geometry.y(y0),
                geometry.x(x1),
                geometry.y(y1)
            );
        }
        out.push_str("Q\n");
    } else {
        let border = theme.muted.alpha(0.6);
        out.push_str("q\n");
        let _ = write!(out, "{} {} {} rg\n", border.r, border.g, border.b);
        rounded(out, *rect, [3.0; 4], geometry);
        out.push_str("f\n");
        let inner = rect.inset(1.0, 1.0);
        let _ = write!(
            out,
            "{} {} {} rg\n",
            theme.background.r,
            theme.background.g,
            theme.background.b
        );
        rounded(out, inner, [2.0; 4], geometry);
        out.push_str("f\nQ\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{Orientation, PageSize};

    /// La columna ocupa lo que queda entre los márgenes: con márgenes anchos, la columna es más
    /// estrecha.
    #[test]
    fn la_columna_se_adapta_a_los_margenes() {
        let page = |left: f32, right: f32| Sheet {
            size: PageSize::A4,
            orientation: Orientation::Portrait,
            margin_top: 0.0,
            margin_bottom: 0.0,
            margin_left: left,
            margin_right: right,
        };
        let (width, _) = PageSize::A4.points();
        let narrow = column_width(page(72.0, 72.0));
        let wide = column_width(page(18.0, 18.0));
        assert!((narrow - (width - 144.0) / SCALE).abs() < 0.01);
        assert!((wide - (width - 36.0) / SCALE).abs() < 0.01);
        assert!(wide > narrow, "con menos márgenes la columna debería ser más ancha");
    }
}
