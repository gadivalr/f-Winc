//! Convertir los elementos maquetados en el flujo de contenido del PDF.
//!
//! Cada elemento se traduce a los operadores de dibujo del PDF: el texto se escribe con la fuente
//! incrustada (con las correcciones de ancho para que caiga donde caía en la pantalla), los
//! rectángulos redondeados se trazan con curvas, las imágenes se ponen como objetos y los enlaces
//! se anotan en la página.

// Los operadores del PDF se escriben uno por línea: el salto va dentro del formato.
#![allow(
    clippy::write_with_newline,
    reason = "los operadores del PDF van uno por línea"
)]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cpui_render::{Rect, Stroke};
use winc_typeset::{ImageSlot, Item};

use crate::font::{self, FaceUse, Loaded, Resolver, Used};
use crate::image::{self, ImageData};
use crate::options::{Options, Page as Sheet, PageNumbers, SCALE};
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

    /// Anota el uso del glifo `glyph`, que dibuja el texto `text`, en la fuente `loaded`.
    fn use_glyph(&mut self, loaded: &Arc<Loaded>, glyph: u16, text: &str) {
        if let Some(entry) = self
            .fonts
            .iter_mut()
            .find(|entry| Arc::ptr_eq(&entry.loaded, loaded))
        {
            entry.used.add(glyph, text);
        }
    }

    /// Anota el uso de un glifo identificado solo por su número.
    fn use_glyph_id(&mut self, loaded: &Arc<Loaded>, glyph: u16) {
        if let Some(entry) = self
            .fonts
            .iter_mut()
            .find(|entry| Arc::ptr_eq(&entry.loaded, loaded))
        {
            entry.used.add_glyph(glyph);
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
    page_number: usize,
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
        background.r, background.g, background.b, geometry.width, geometry.height
    );
    for item in &page.items {
        match item {
            Item::Text { .. } => text(item, options, geometry, resolver, resources, &mut out),
            Item::Glyph { .. } => glyph_item(item, geometry, resolver, resources, &mut out),
            Item::Rule { .. } => rule(item, geometry, resources, &mut out),
            Item::Fill { .. } | Item::Corners { .. } => shape(item, geometry, resources, &mut out),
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
    footer_number(
        options,
        geometry,
        resolver,
        resources,
        &mut out,
        page_number,
    );
    (out, links)
}

/// Escribe el número de página en el pie, dentro del margen inferior, si la opción lo pide.
///
/// Se dibuja con la fuente del texto y el color secundario, como un elemento más del flujo: la
/// primera pasada anota sus glifos y quedan incrustados igual que los del documento.
fn footer_number(
    options: &Options,
    geometry: &Geometry,
    resolver: &mut Resolver,
    resources: &mut Resources,
    out: &mut String,
    number: usize,
) {
    if options.page_numbers == PageNumbers::Off {
        return;
    }
    let size = options.body_size;
    if size <= 0.0 || !size.is_finite() {
        return;
    }
    let chain = resolver.chain(&options.fonts, options.prose, 400, false);
    let Some(face) = chain.first().cloned() else {
        return;
    };
    let label = number.to_string();
    let pieces = pieces(&face, &chain, resolver, &label, None, size, geometry);
    if pieces.is_empty() {
        return;
    }
    let text_w: f32 = pieces
        .iter()
        .map(|piece| piece.loaded.advance_of_glyph(piece.glyph, size))
        .sum();
    let content_w = column_width(options.page) * geometry.scale;
    let offset = match options.page_numbers {
        PageNumbers::Left => 0.0,
        PageNumbers::Center => (content_w - text_w) / 2.0,
        PageNumbers::Right => content_w - text_w,
        PageNumbers::Off => 0.0,
    }
    .max(0.0);
    let x = geometry.left + offset;
    // La línea base va un poco bajo el centro del margen inferior; con un margen de cero
    // queda a un tamaño de texto del borde, sin salirse de la página.
    let y = (geometry.bottom / 2.0 - size * 0.35)
        .max(size * 0.8)
        .min((geometry.height - size).max(0.0));
    let color = options.theme.muted;
    out.push_str("q\n");
    if let Some(state) = resources.state(color.a) {
        let _ = write!(out, "/{state} gs\n");
    }
    let _ = write!(
        out,
        "{} {} {} rg\nBT\n1 0 0 1 {} {} Tm\n",
        color.r, color.g, color.b, x, y
    );
    show(&pieces, &label, size, resources, out);
    out.push_str("ET\nQ\n");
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
    // Las fuentes del texto, en el orden en que las prueba la pantalla: la principal y las que
    // la siguen (las de la pila, las de la interfaz y las del terminal).
    let chain = resolver.chain(&options.fonts, font.kind, font.weight.0, font.italic);
    let Some(face) = chain.first().cloned() else {
        return;
    };
    let text: &str = text;
    if text.is_empty() {
        return;
    }
    // El ancho de cada carácter, según la maquetación.
    let advances = span
        .as_ref()
        .map(|span| &*span.advances)
        .filter(|advances| advances.len() == text.chars().count());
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
    let pieces = pieces(&face, &chain, resolver, text, advances, size, geometry);
    show(&pieces, text, size, resources, out);
    out.push_str("ET\nQ\n");
}

/// Escribe un glifo que la maqueta identifica por su número en un archivo de fuente concreto.
fn glyph_item(
    item: &Item,
    geometry: &Geometry,
    resolver: &mut Resolver,
    resources: &mut Resources,
    out: &mut String,
) {
    let Item::Glyph {
        x,
        baseline,
        path,
        gid,
        size,
        color,
        ..
    } = item
    else {
        return;
    };
    let size = *size * geometry.scale;
    if size <= 0.0 {
        return;
    }
    // Si el archivo ya no está, el glifo se salta igual que una imagen que no se puede leer.
    let Some(loaded) = resolver.load_path(path) else {
        return;
    };
    let name = resources.font(&loaded);
    resources.use_glyph_id(&loaded, *gid);
    // En la segunda pasada el número ya es el del subconjunto que se incrusta.
    let gid = resources.gid(&loaded, *gid);
    out.push_str("q\n");
    if let Some(state) = resources.state(color.a) {
        let _ = write!(out, "/{state} gs\n");
    }
    let _ = write!(
        out,
        "{} {} {} rg\nBT\n/{name} {size} Tf\n1 0 0 1 {} {} Tm\n<{gid:04X}> Tj\nET\nQ\n",
        color.r,
        color.g,
        color.b,
        geometry.x(*x),
        geometry.y(*baseline)
    );
}

/// Un glifo que se dibuja: la fuente, su número y el texto que dibuja.
struct Piece {
    /// La fuente con la que se dibuja.
    loaded: Arc<Loaded>,
    /// El número del glifo en la fuente.
    glyph: u16,
    /// El texto que dibuja el glifo, como rango de bytes en el texto del elemento.
    text: Range<usize>,
    /// El ancho que la maqueta pidió para el glifo, en puntos; `None` si no se sabe.
    wanted: Option<f32>,
}

/// Los glifos de un texto, con la fuente de cada uno y el ancho que quiere la maqueta.
///
/// La maqueta agrupa las letras que la fuente une (las ligaduras) y da el ancho del grupo al
/// primer carácter. Aquí se dibuja el glifo que la fuente da para cada grupo: si el grupo es
/// una ligadura, un solo glifo; si no, cada carácter por su cuenta, con el ancho del grupo
/// repartido entre ellos para que no se encimen.
fn pieces(
    face: &FaceUse,
    chain: &[FaceUse],
    resolver: &mut Resolver,
    text: &str,
    advances: Option<&[f32]>,
    size: f32,
    geometry: &Geometry,
) -> Vec<Piece> {
    let chars: Vec<char> = text.chars().collect();
    // El byte en que empieza cada carácter.
    let offsets: Vec<usize> = text
        .char_indices()
        .map(|(at, _)| at)
        .chain(std::iter::once(text.len()))
        .collect();
    // La fuente de cada carácter: la del texto o, si no lo tiene, la siguiente de la cadena (como
    // en la pantalla) y, si ninguna lo tiene, la de respaldo del sistema.
    let mut fonts: Vec<Arc<Loaded>> = Vec::with_capacity(chars.len());
    for &c in &chars {
        let loaded = match face.loaded.glyph(c) {
            Some(_) => face.loaded.clone(),
            None => chain
                .iter()
                .skip(1)
                .find(|other| other.loaded.glyph(c).is_some())
                .map(|other| other.loaded.clone())
                .or_else(|| {
                    resolver
                        .fallback(c)
                        .filter(|fallback| fallback.glyph(c).is_some())
                })
                .unwrap_or_else(|| face.loaded.clone()),
        };
        fonts.push(loaded);
    }
    let ligatures = ligatures(resolver, &fonts, text, &offsets);
    let clusters = match advances {
        Some(advances) => clusters(Some(advances), chars.len()),
        // Sin los anchos de la maqueta (los pies de las imágenes, las marcas de las listas),
        // los grupos son los de la fuente: las ligaduras y los caracteres sueltos.
        None => clusters_of(&ligatures, chars.len()),
    };
    let mut out = Vec::new();
    for cluster in &clusters {
        // Los trozos del grupo: los que la fuente dibuja con un solo glifo (las ligaduras) y
        // los que van carácter por carácter.
        let mut parts: Vec<(usize, usize, Option<u16>)> = Vec::new();
        let mut at = cluster.start;
        while at < cluster.end {
            match ligatures.get(&at) {
                // La ligadura cabe en el grupo: se dibuja con su glifo.
                Some(&(end, glyph)) if end <= cluster.end => {
                    parts.push((at, end, Some(glyph)));
                    at = end;
                }
                // Si no, cada carácter va por su cuenta.
                _ => {
                    parts.push((at, at + 1, None));
                    at += 1;
                }
            }
        }
        // El ancho natural de cada trozo, para repartir el del grupo.
        let natural: Vec<f32> = parts
            .iter()
            .map(|&(start, _, glyph)| match glyph {
                Some(glyph) => fonts[start].advance_of_glyph(glyph, size),
                None => fonts[start].advance_of(chars[start], size),
            })
            .collect();
        let total: f32 = natural.iter().sum();
        for (k, &(start, end, glyph)) in parts.iter().enumerate() {
            // El ancho del grupo se reparte entre los trozos para que ninguno se encima con
            // el siguiente.
            let wanted = cluster.width.map(|width| {
                let width = width * geometry.scale;
                if parts.len() == 1 {
                    width
                } else if total > 0.0 {
                    width * natural[k] / total
                } else if k == 0 {
                    // Ningún trozo tiene ancho: el del grupo va al primero.
                    width
                } else {
                    0.0
                }
            });
            let glyph = glyph.unwrap_or_else(|| fonts[start].glyph(chars[start]).unwrap_or(0));
            out.push(Piece {
                loaded: fonts[start].clone(),
                glyph,
                text: offsets[start]..offsets[end],
                wanted,
            });
        }
    }
    out
}

/// Un grupo de caracteres de la maqueta.
struct Cluster {
    /// El primer carácter del grupo.
    start: usize,
    /// El carácter siguiente al grupo.
    end: usize,
    /// El ancho del grupo en píxeles lógicos; `None` si no se sabe.
    width: Option<f32>,
}

/// Los grupos de la maqueta.
///
/// La maqueta agrupa las letras que la fuente une (las ligaduras) y da el ancho del grupo al
/// primer carácter; los demás valen cero.
fn clusters(advances: Option<&[f32]>, count: usize) -> Vec<Cluster> {
    let Some(advances) = advances else {
        return (0..count)
            .map(|at| Cluster {
                start: at,
                end: at + 1,
                width: None,
            })
            .collect();
    };
    if count == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut start = 0;
    for at in 1..count {
        if advances[at] > 0.0 {
            out.push(Cluster {
                start,
                end: at,
                width: Some(advances[start]),
            });
            start = at;
        }
    }
    out.push(Cluster {
        start,
        end: count,
        width: Some(advances[start]),
    });
    out
}

/// Los grupos de la fuente: las ligaduras y los caracteres sueltos.
fn clusters_of(ligatures: &HashMap<usize, (usize, u16)>, count: usize) -> Vec<Cluster> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < count {
        let end = ligatures.get(&at).map_or(at + 1, |&(end, _)| end);
        out.push(Cluster {
            start: at,
            end,
            width: None,
        });
        at = end;
    }
    out
}

/// Un tramo de texto que se dibuja con la misma fuente.
struct Run {
    /// La fuente del tramo.
    loaded: Arc<Loaded>,
    /// El primer byte del tramo en el texto.
    at: usize,
    /// El byte siguiente al tramo.
    end: usize,
}

/// Los tramos de texto que se dibujan con la misma fuente.
fn runs(fonts: &[Arc<Loaded>], offsets: &[usize]) -> Vec<Run> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < fonts.len() {
        let mut end = start + 1;
        while end < fonts.len() && Arc::ptr_eq(&fonts[start], &fonts[end]) {
            end += 1;
        }
        out.push(Run {
            loaded: fonts[start].clone(),
            at: offsets[start],
            end: offsets[end],
        });
        start = end;
    }
    out
}

/// Las ligaduras de un texto: los grupos de caracteres que la fuente dibuja con un solo glifo.
///
/// Devuelve el glifo de cada grupo y el carácter en que acaba, por el primer carácter del
/// grupo. Los grupos de un solo carácter no se guardan: se dibujan con el glifo del mapa de
/// caracteres de la fuente, como antes.
fn ligatures(
    resolver: &mut Resolver,
    fonts: &[Arc<Loaded>],
    text: &str,
    offsets: &[usize],
) -> HashMap<usize, (usize, u16)> {
    let mut out = HashMap::new();
    for run in runs(fonts, offsets) {
        let shaped = resolver.shape(&run.loaded, &text[run.at..run.end]);
        for group in shaped {
            // El grupo tiene que ser un solo glifo; si no, se dibuja carácter por carácter.
            let Some(glyph) = group.single() else {
                continue;
            };
            let start = offsets.partition_point(|&at| at < run.at + group.start);
            let end = offsets.partition_point(|&at| at < run.at + group.end);
            if end > start + 1 {
                out.insert(start, (end, glyph));
            }
        }
    }
    out
}

/// Escribe los glifos, corrigiendo los anchos para que caigan donde caían en la pantalla.
fn show(pieces: &[Piece], text: &str, size: f32, resources: &mut Resources, out: &mut String) {
    let mut start = 0;
    while start < pieces.len() {
        // Los glifos seguidos de la misma fuente van en el mismo texto del PDF.
        let mut end = start + 1;
        while end < pieces.len() && Arc::ptr_eq(&pieces[start].loaded, &pieces[end].loaded) {
            end += 1;
        }
        let group = &pieces[start..end];
        let name = resources.font(&group[0].loaded);
        let _ = write!(out, "/{name} {size} Tf\n");
        let mut parts: Vec<String> = Vec::new();
        let mut hex = String::new();
        for piece in group {
            resources.use_glyph(&piece.loaded, piece.glyph, &text[piece.text.clone()]);
            // El glifo del PDF: el del subconjunto de la fuente.
            let _ = write!(hex, "{:04X}", resources.gid(&piece.loaded, piece.glyph));
            // La corrección: el ancho que la fuente da menos el que la maquetación pidió.
            let natural = piece.loaded.advance_of_glyph(piece.glyph, size);
            if let Some(wanted) = piece.wanted {
                let correction = (natural - wanted) * 1000.0 / size;
                if correction.abs() > 0.05 {
                    parts.push(format!("<{hex}>"));
                    hex.clear();
                    parts.push(format!("{correction:.2}"));
                }
            }
        }
        if !hex.is_empty() {
            parts.push(format!("<{hex}>"));
        }
        let _ = write!(out, "[{}] TJ\n", parts.join(" "));
        start = end;
    }
}

/// Rellena una línea fina con el grosor exacto que calculó la maqueta.
fn rule(item: &Item, geometry: &Geometry, resources: &mut Resources, out: &mut String) {
    let Item::Rule { rect, color, .. } = item else {
        return;
    };
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    out.push_str("q\n");
    if let Some(state) = resources.state(color.a) {
        let _ = write!(out, "/{state} gs\n");
    }
    let _ = write!(
        out,
        "{} {} {} rg\n{} {} {} {} re f\nQ\n",
        color.r,
        color.g,
        color.b,
        geometry.x(rect.x),
        geometry.y(rect.bottom()),
        rect.w * geometry.scale,
        rect.h * geometry.scale
    );
}

/// Escribe un rectángulo (con las esquinas redondeadas) y lo rellena.
fn shape(item: &Item, geometry: &Geometry, resources: &mut Resources, out: &mut String) {
    let (rect, color, radii) = match item {
        Item::Fill {
            rect,
            color,
            radius,
        } => (*rect, *color, [*radius; 4]),
        Item::Corners { rect, color, radii } => (*rect, *color, *radii),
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
    let radius = |value: f32| (value * geometry.scale).min(max).max(0.0);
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
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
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
    out.push_str("q\n");
    rounded(out, *rect, [winc_typeset::IMAGE_RADIUS; 4], geometry);
    out.push_str("W n\n");
    let _ = write!(
        out,
        "{} 0 0 {} {} {} cm\n/{} Do\nQ\n",
        w,
        h,
        geometry.x(rect.x),
        geometry.y(rect.y + rect.h),
        name
    );
}

/// Escribe las líneas del elemento.
fn path(item: &Item, geometry: &Geometry, resources: &mut Resources, out: &mut String) {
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
        let start = from + step * i as f32;
        let end = from + step * (i + 1) as f32;
        let (px, py) = point(start);
        let (nx, ny) = point(end);
        // El control de la curva: cuatro tercios de la tangente en cada extremo.
        let k = 4.0 / 3.0 * (step / 4.0).tan() * r;
        let (c1x, c1y) = (px - start.sin() * k, py + start.cos() * k);
        let (c2x, c2y) = (nx + end.sin() * k, ny - end.cos() * k);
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
fn polygon(item: &Item, geometry: &Geometry, resources: &mut Resources, out: &mut String) {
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
fn check(item: &Item, options: &Options, geometry: &Geometry, out: &mut String) {
    let Item::Check { rect, checked, .. } = item else {
        return;
    };
    let theme = options.theme;
    if *checked {
        out.push_str("q\n");
        let _ = write!(
            out,
            "{} {} {} rg\n",
            theme.accent.r, theme.accent.g, theme.accent.b
        );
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
            theme.background.r, theme.background.g, theme.background.b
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
        assert!(
            wide > narrow,
            "con menos márgenes la columna debería ser más ancha"
        );
    }

    /// La fuente de la prueba: Patrick Hand, que une la «f» con la «i».
    fn patrick_hand() -> Option<Arc<Loaded>> {
        let path = Path::new("/usr/local/share/fonts/p/PatrickHand_Regular.ttf");
        let bytes = std::fs::read(path).ok()?;
        Some(Arc::new(crate::font::load_bytes(bytes, 0)?))
    }

    /// Las opciones de la prueba.
    fn options() -> Options {
        Options {
            body_size: 12.0,
            fonts: Default::default(),
            prose: cpui_render::FontKind::Ui,
            math: cpui_render::FontKind::Math,
            math_specs: Vec::new(),
            theme: crate::options::Theme {
                text: cpui_render::Color::hex(0x202020),
                muted: cpui_render::Color::hex(0x808080),
                accent: cpui_render::Color::hex(0x3574f0),
                on_accent: cpui_render::Color::hex(0xffffff),
                background: cpui_render::Color::hex(0xffffff),
                surface: cpui_render::Color::hex(0xffffff),
                dark: false,
            },
            page: Sheet::default(),
            page_numbers: PageNumbers::Off,
            syntax: Box::new(|_| cpui_render::Color::hex(0x202020)),
        }
    }

    /// La geometría de la prueba: una página A4 con los márgenes de siempre.
    fn geometry() -> Geometry {
        Geometry::new(&options())
    }

    /// Los arcos de tablas y Mermaid siguen la circunferencia, no su cuerda.
    #[test]
    fn arcs_follow_the_circle_in_both_directions() {
        use std::f32::consts::{FRAC_PI_2, PI};
        for scale in [0.75, 1.0, 2.0] {
            let geometry = Geometry {
                scale,
                ..geometry()
            };
            for from in [-PI, -FRAC_PI_2, 0.0, FRAC_PI_2] {
                for direction in [-1.0, 1.0] {
                    let mut out = String::new();
                    arc(
                        &mut out,
                        20.0,
                        30.0,
                        6.0,
                        from,
                        from + direction * FRAC_PI_2,
                        &geometry,
                    );
                    let start: Vec<f32> = out
                        .lines()
                        .next()
                        .unwrap()
                        .split_whitespace()
                        .filter_map(|value| value.parse().ok())
                        .collect();
                    let curves: Vec<Vec<f32>> = out
                        .lines()
                        .filter(|line| line.ends_with(" c"))
                        .map(|line| {
                            line.split_whitespace()
                                .filter_map(|value| value.parse().ok())
                                .collect()
                        })
                        .collect();
                    let mut previous = (start[0], start[1]);
                    for (index, curve) in curves.iter().enumerate() {
                        let midpoint = (
                            (previous.0 + 3.0 * curve[0] + 3.0 * curve[2] + curve[4]) / 8.0,
                            (previous.1 + 3.0 * curve[1] + 3.0 * curve[3] + curve[5]) / 8.0,
                        );
                        let angle = from
                            + direction * (index as f32 + 0.5) * FRAC_PI_2 / curves.len() as f32;
                        let expected = (
                            geometry.x(20.0 + 6.0 * angle.cos()),
                            geometry.y(30.0 + 6.0 * angle.sin()),
                        );
                        assert!(
                            (midpoint.0 - expected.0).hypot(midpoint.1 - expected.1) < 0.001,
                            "arco aplanado: from={from}, direction={direction}, scale={scale}, {out}"
                        );
                        previous = (curve[4], curve[5]);
                    }
                }
            }
        }
    }

    /// El radio se convierte de píxeles lógicos a puntos, como el rectángulo.
    #[test]
    fn rounded_radii_scale_with_the_page_geometry() {
        let rect = Rect::new(10.0, 20.0, 100.0, 40.0);
        for scale in [0.75, 1.0, 2.0] {
            let geometry = Geometry {
                scale,
                ..geometry()
            };
            let mut out = String::new();
            rounded(&mut out, rect, [5.0; 4], &geometry);
            let start: Vec<f32> = out
                .lines()
                .next()
                .unwrap()
                .split_whitespace()
                .filter_map(|value| value.parse().ok())
                .collect();
            assert!((start[0] - geometry.x(rect.x + 5.0)).abs() < 0.001, "{out}");
            assert!(
                (start[1] - geometry.y(rect.bottom())).abs() < 0.001,
                "{out}"
            );
        }
    }

    /// El recorte redondeado pertenece a la imagen, no al contenido que la sigue.
    #[test]
    fn embedded_images_use_a_local_rounded_clip_before_the_image_transform() {
        use winc_preview::image::{Picture, Pixels, Source};
        let picture = Picture {
            width: 80,
            height: 60,
            format: "PNG",
            file_size: 0,
            source: Source::Raster(Pixels {
                width: 80,
                height: 60,
                rgba: [255, 0, 0, 255].repeat(80 * 60),
            }),
            transparent: false,
            density: 1,
        };
        let path = PathBuf::from("rounded-image.png");
        let images = HashMap::from([(
            path.clone(),
            ImageSlot::Ready {
                width: 80,
                height: 60,
                density: 1,
                picture: Some(Arc::new(picture)),
                pixels: Vec::new(),
                drawing: Vec::new(),
            },
        )]);
        let mut resources = Resources::default();
        let mut out = String::new();
        image_item(
            &Item::Image {
                title: None,
                rect: Rect::new(10.0, 20.0, 80.0, 60.0),
                path,
                at: None,
            },
            &geometry(),
            &mut resources,
            &images,
            &mut out,
        );
        assert_eq!(
            out.lines().filter(|line| line.ends_with(" c")).count(),
            4,
            "{out}"
        );
        let clipped = out.find("W n\n").expect("la imagen necesita un recorte");
        let transformed = out.find(" cm\n").unwrap();
        assert!(clipped < transformed, "{out}");
        assert!(out.starts_with("q\n") && out.ends_with("Q\n"), "{out}");
    }

    /// Escribe una página con los elementos dados, con las dos pasadas de la exportación.
    fn items_pdf(items: Vec<Item>) -> (Vec<u8>, String, Resources) {
        items_pdf_numbered(items, PageNumbers::Off, 1)
    }

    /// Igual que [`items_pdf`], con numeración de página en el pie.
    fn items_pdf_numbered(
        items: Vec<Item>,
        position: PageNumbers,
        page_number: usize,
    ) -> (Vec<u8>, String, Resources) {
        let mut options = options();
        options.page_numbers = position;
        let geometry = Geometry::new(&options);
        let page = Page { items };
        let images = HashMap::new();
        let mut resolver = Resolver::new();
        let mut resources = Resources::default();
        build(
            &page,
            page_number,
            &options,
            &geometry,
            &mut resolver,
            &mut resources,
            &images,
        );
        resources.subset_fonts();
        let (content, links) = build(
            &page,
            page_number,
            &options,
            &geometry,
            &mut resolver,
            &mut resources,
            &images,
        );
        let pdf = crate::write(
            std::slice::from_ref(&content),
            std::slice::from_ref(&links),
            &resources,
            &geometry,
        )
        .expect("se debería poder escribir el PDF de la prueba");
        (pdf, content, resources)
    }

    /// El número de página va en el pie, en el borde elegido, y apagado no sale nada.
    #[test]
    fn page_number_sits_in_the_footer_where_chosen() {
        let rule = || Item::Rule {
            rect: Rect::new(0.0, 0.0, 10.0, 1.0),
            color: cpui_render::Color::hex(0x202020),
            thickness: 1.0,
        };
        // La posición (x, y) de cada texto dibujado, en puntos desde la esquina inferior.
        let texts = |position: PageNumbers| -> Vec<(f32, f32)> {
            let (pdf, content, _) = items_pdf_numbered(vec![rule()], position, 7);
            check_pdf(&pdf, "footer-number");
            content
                .lines()
                .filter_map(|line| {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    match parts.as_slice() {
                        ["1", "0", "0", "1", x, y, "Tm"] => {
                            Some((x.parse().ok()?, y.parse().ok()?))
                        }
                        _ => None,
                    }
                })
                .collect()
        };
        assert!(texts(PageNumbers::Off).is_empty());
        let left = texts(PageNumbers::Left);
        let [(left_x, y)] = left.as_slice() else {
            panic!("sin texto para Left");
        };
        let center = texts(PageNumbers::Center);
        let [(center_x, _)] = center.as_slice() else {
            panic!("sin texto para Center");
        };
        let right = texts(PageNumbers::Right);
        let [(right_x, _)] = right.as_slice() else {
            panic!("sin texto para Right");
        };
        // A4 con márgenes de 48 pt: la columna va de 48 a 547 pt y el pie, bajo el centro
        // del margen inferior (48 pt), queda cerca del borde inferior de la página.
        assert!(*left_x < 80.0, "left: {left_x}");
        assert!((200.0..400.0).contains(center_x), "center: {center_x}");
        assert!(*right_x > 450.0, "right: {right_x}");
        assert!(*y < 48.0, "el número no está en el margen inferior: y={y}");
    }

    /// Comprueba la estructura del PDF con `qpdf` cuando está instalado.
    fn check_pdf(pdf: &[u8], name: &str) {
        let path = std::env::temp_dir().join(format!("winc-pdf-{name}-{}.pdf", std::process::id()));
        std::fs::write(&path, pdf).expect("se debería poder escribir el PDF temporal");
        let checked = std::process::Command::new("qpdf")
            .arg("--check")
            .arg(&path)
            .output();
        let _ = std::fs::remove_file(path);
        match checked {
            Ok(output) => assert!(
                output.status.success(),
                "qpdf rechazó el PDF:\n{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => panic!("no se pudo ejecutar qpdf: {error}"),
        }
    }

    /// Una variante vertical de una fórmula se dibuja por su gid y queda en la fuente recortada.
    #[test]
    fn formula_glyph_is_drawn_by_id() {
        let path = PathBuf::from("/usr/share/fonts/TTF/DejaVuMathTeXGyre.ttf");
        let Ok(bytes) = std::fs::read(&path) else {
            // La fuente no está en esta máquina: no hay nada que probar.
            return;
        };
        let loaded =
            crate::font::load_bytes(bytes, 0).expect("la fuente de la prueba debería abrirse");
        // `integral.v1`: la primera variante vertical de la integral en DejaVu Math TeX Gyre.
        let gid = 4140;
        assert!(usize::from(gid) < loaded.advances.len());
        let (pdf, content, resources) = items_pdf(vec![Item::Glyph {
            rect: Rect::new(12.0, 8.0, 20.0, 36.0),
            x: 12.0,
            baseline: 40.0,
            path,
            gid,
            size: 32.0,
            color: cpui_render::Color::hex(0x202020),
        }]);
        assert_eq!(resources.fonts.len(), 1);
        let entry = &resources.fonts[0];
        assert!(entry.used.glyphs.contains(&gid));
        let subset = entry.subset.as_ref().expect("la fuente debería recortarse");
        let embedded_gid = subset.gid(gid);
        assert!(subset.map.contains_key(&gid));
        let embedded = crate::font::load_bytes(subset.bytes.clone(), 0)
            .expect("la fuente recortada debería abrirse");
        assert_eq!(embedded.advance(embedded_gid), loaded.advance(gid));
        assert!(content.contains(&format!("/{} 24 Tf\n", entry.name)));
        assert!(content.contains(&format!("<{embedded_gid:04X}> Tj\n")));
        assert!(String::from_utf8_lossy(&pdf).contains("/FontFile"));
        check_pdf(&pdf, "glyph");
    }

    /// Si el archivo de una variante ya no existe, el resto del PDF se escribe con normalidad.
    #[test]
    fn glyph_with_missing_font_file_is_skipped() {
        let (pdf, content, resources) = items_pdf(vec![Item::Glyph {
            rect: Rect::new(12.0, 8.0, 20.0, 36.0),
            x: 12.0,
            baseline: 40.0,
            path: PathBuf::from("__winc_pdf_fuente_inexistente__.ttf"),
            gid: 42,
            size: 32.0,
            color: cpui_render::Color::hex(0x202020),
        }]);
        assert!(resources.fonts.is_empty());
        assert!(!content.contains("BT\n"));
        assert!(pdf.starts_with(b"%PDF-1.7"));
        check_pdf(&pdf, "missing-font");
    }

    /// Una regla conserva el grosor fraccionario que trae en su rectángulo.
    #[test]
    fn rule_keeps_exact_thickness() {
        let rect = Rect::new(10.0, 20.0, 30.0, 0.4);
        let color = cpui_render::Color::hex(0x202020);
        let item = Item::Rule {
            rect,
            color,
            thickness: 0.4,
        };
        let geometry = geometry();
        let mut resources = Resources::default();
        let mut out = String::new();
        rule(&item, &geometry, &mut resources, &mut out);
        assert_eq!(
            out,
            format!(
                "q\n{} {} {} rg\n{} {} {} {} re f\nQ\n",
                color.r,
                color.g,
                color.b,
                geometry.x(rect.x),
                geometry.y(rect.bottom()),
                rect.w * geometry.scale,
                rect.h * geometry.scale
            )
        );
    }

    /// La maqueta y el PDF ponen los límites del integral en el mismo sitio.
    ///
    /// La x del PDF es la de la maqueta con el margen y la escala de la página: si el
    /// exportador calculara otra, los límites se irían de sitio.
    #[test]
    fn los_limites_del_integral_estan_en_el_mismo_sitio() {
        let path = PathBuf::from("/usr/share/fonts/noto/NotoSansMath-Regular.ttf");
        if !path.is_file() {
            // La fuente no está en esta máquina: no hay nada que probar.
            return;
        }
        let mut options = options();
        options.math_specs = vec![cpui_render::FontSpec::Path(path)];
        let laid = crate::layout::lay("$$\\int_0^\\infty 1$$", None, &options)
            .expect("el documento debería maquetarse");
        // Las x de los límites en la maqueta.
        let limits: Vec<f32> = laid
            .blocks
            .iter()
            .flat_map(|block| block.items.iter())
            .filter_map(|item| match item {
                Item::Text { x, text, .. } if matches!(text.as_ref(), "∞" | "0") => Some(*x),
                _ => None,
            })
            .collect();
        assert_eq!(limits.len(), 2, "应有上下两个极限：{limits:?}");
        // Y las x del PDF.
        let geometry = Geometry::new(&options);
        let pages = crate::page::paginate(&laid.blocks, geometry.content_height());
        let mut resolver = Resolver::new();
        let mut resources = Resources::default();
        let (content, _) = build(
            &pages[0],
            1,
            &options,
            &geometry,
            &mut resolver,
            &mut resources,
            &laid.images,
        );
        let drawn: Vec<f32> = content
            .lines()
            .filter_map(|line| {
                let mut parts = line.split_whitespace();
                match (
                    parts.next(),
                    parts.next(),
                    parts.next(),
                    parts.next(),
                    parts.next(),
                ) {
                    (Some("1"), Some("0"), Some(_), Some("1"), Some(x)) => x.parse().ok(),
                    _ => None,
                }
            })
            .collect();
        for x in limits {
            let expected = geometry.x(x);
            assert!(
                drawn.iter().any(|d| (d - expected).abs() < 0.01),
                "极限的 x {x} 应在 el PDF 的 {expected}；dibujados: {drawn:?}"
            );
        }
    }

    /// La ligadura «fi» se dibuja con un solo glifo, no con dos letras.
    #[test]
    fn la_ligadura_se_dibuja_con_un_solo_glifo() {
        let Some(loaded) = patrick_hand() else {
            // La fuente no está en esta máquina: no hay nada que probar.
            return;
        };
        let face = FaceUse {
            loaded: loaded.clone(),
            bold: 0.0,
            faux_italic: false,
        };
        let mut resolver = Resolver::new();
        let geometry = geometry();
        // La maqueta agrupa la «f» con la «i»: el ancho del grupo va en la «f».
        let pieces = pieces(
            &face,
            std::slice::from_ref(&face),
            &mut resolver,
            "fi",
            Some(&[7.0, 0.0]),
            12.0,
            &geometry,
        );
        assert_eq!(pieces.len(), 1, "la ligadura debería ser un solo glifo");
        assert_eq!(&"fi"[pieces[0].text.clone()], "fi");
        assert_ne!(
            Some(pieces[0].glyph),
            loaded.glyph('f'),
            "el glifo de la ligadura debería ser distinto de la letra"
        );
    }

    /// Si la maqueta no agrupa las letras, cada una va por su cuenta.
    #[test]
    fn sin_agrupar_las_letras_cada_una_va_por_su_cuenta() {
        let Some(loaded) = patrick_hand() else {
            return;
        };
        let face = FaceUse {
            loaded: loaded.clone(),
            bold: 0.0,
            faux_italic: false,
        };
        let mut resolver = Resolver::new();
        let geometry = geometry();
        let pieces = pieces(
            &face,
            std::slice::from_ref(&face),
            &mut resolver,
            "fi",
            Some(&[3.0, 3.0]),
            12.0,
            &geometry,
        );
        assert_eq!(pieces.len(), 2);
        assert_eq!(&"fi"[pieces[0].text.clone()], "f");
        assert_eq!(&"fi"[pieces[1].text.clone()], "i");
    }
}
