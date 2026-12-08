//! Buscar las fuentes del sistema e incrustarlas en el PDF.
//!
//! Las fuentes se recortan a los glifos que se usan: el archivo pesa mucho menos y el texto
//! sigue siendo seleccionable. El texto se escribe con codificación `Identity-H`: el código de
//! cada carácter es el número de su glifo.

// Los mapas del PDF se escriben línea a línea: el salto va dentro del formato.
#![allow(
    clippy::write_with_newline,
    reason = "los mapas del PDF van uno por línea"
)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use cpui_render::{FontKind, FontSet, FontSpec, GenericFamily};
use fontdb::{Database, FaceInfo, Style};
use subsetter::GlyphRemapper;
use swash::FontRef;
use swash::shape::ShapeContext;
use ttf_parser::{Face, PlatformId};

use crate::shape::Shaped;
use crate::writer::Writer;

/// Una fuente leída del disco: el archivo entero y los datos que el PDF necesita.
pub(crate) struct Loaded {
    /// El archivo de la fuente, tal cual (se recorta al incrustarlo).
    pub bytes: Arc<Vec<u8>>,
    /// La cara de la fuente en el archivo (las colecciones tienen varias).
    pub index: u32,
    /// El nombre PostScript de la fuente.
    pub name: String,
    /// Las unidades por em.
    pub units_per_em: u16,
    /// La altura de la línea por encima de la base.
    pub ascender: i16,
    /// La altura de la línea por debajo de la base.
    pub descender: i16,
    /// El ángulo de inclinación, en grados.
    pub italic_angle: f32,
    /// El peso (400 es normal).
    pub weight: u16,
    /// Si la fuente está inclinada.
    pub italic: bool,
    /// El rectángulo que contiene todos los glifos.
    pub bbox: (i16, i16, i16, i16),
    /// Si la fuente tiene contornos CFF en vez de TrueType.
    pub cff: bool,
    /// El glifo de cada carácter.
    pub glyphs: HashMap<char, u16>,
    /// El avance de cada glifo, en unidades de la fuente.
    pub advances: Vec<f32>,
}

impl Loaded {
    /// El glifo del carácter `c`; la fuente no lo tiene si es `None`.
    pub(crate) fn glyph(&self, c: char) -> Option<u16> {
        self.glyphs.get(&c).copied()
    }

    /// El avance del glifo `id`, en unidades de la fuente.
    pub(crate) fn advance(&self, id: u16) -> f32 {
        self.advances.get(id as usize).copied().unwrap_or(0.0)
    }

    /// El avance del glifo `id` con el tamaño `size`.
    pub(crate) fn advance_of_glyph(&self, id: u16, size: f32) -> f32 {
        self.advance(id) * size / f32::from(self.units_per_em.max(1))
    }

    /// El avance del carácter `c` con el tamaño `size` (en píxeles lógicos).
    pub(crate) fn advance_of(&self, c: char, size: f32) -> f32 {
        let id = self.glyph(c).unwrap_or(0);
        self.advance_of_glyph(id, size)
    }
}

/// La fuente con la que se dibuja un texto, y cómo se dibuja.
#[derive(Clone)]
pub(crate) struct FaceUse {
    /// La fuente.
    pub loaded: Arc<Loaded>,
    /// El ensanchamiento con el que se simula la negrita, en em (0 si la fuente la tiene).
    pub bold: f32,
    /// Si la inclinación se simula inclinando el texto (la familia no tiene cursiva).
    pub faux_italic: bool,
}

/// Lo que se usa de una fuente en el PDF: los glifos escritos y el texto de cada uno.
#[derive(Default)]
pub(crate) struct Used {
    /// Los glifos usados.
    pub glyphs: BTreeSet<u16>,
    /// El texto de cada glifo, para el mapa `ToUnicode`.
    ///
    /// Una ligadura la dibuja un solo glifo pero cubre varios caracteres ("fi"), así que el
    /// texto es una cadena y no un carácter.
    pub unicode: BTreeMap<u16, String>,
}

impl Used {
    /// Anota el uso del glifo `id`, que dibuja el texto `text`.
    pub(crate) fn add(&mut self, id: u16, text: &str) {
        self.add_glyph(id);
        self.unicode.entry(id).or_insert_with(|| text.to_owned());
    }

    /// Anota un glifo del que no se conoce el texto Unicode.
    pub(crate) fn add_glyph(&mut self, id: u16) {
        self.glyphs.insert(id);
    }
}

/// Las fuentes del sistema y las que ya se han cargado.
pub(crate) struct Resolver {
    /// La base de datos de las fuentes instaladas.
    db: Database,
    /// Las fuentes ya cargadas, por clave.
    loaded: HashMap<Key, Arc<Loaded>>,
    /// La fuente de respaldo de cada carácter.
    fallback: HashMap<char, Arc<Loaded>>,
    /// El contexto que da forma al texto: guarda las tablas de las fuentes.
    shaper: ShapeContext,
}

/// De dónde sale una fuente y con qué estilo se pide.
#[derive(PartialEq, Eq, Hash)]
struct Key {
    /// La ruta del archivo o el nombre de la familia.
    pub source: String,
    /// Si la fuente viene de un archivo.
    pub file: bool,
    /// El peso pedido.
    pub weight: u16,
    /// Si se pidió inclinada.
    pub italic: bool,
}

impl Resolver {
    /// Crea el resolvedor: lee las fuentes instaladas.
    pub(crate) fn new() -> Resolver {
        let mut db = Database::new();
        db.load_system_fonts();
        Resolver {
            db,
            loaded: HashMap::new(),
            fallback: HashMap::new(),
            shaper: ShapeContext::new(),
        }
    }

    /// Da forma a `text` con la fuente `loaded` y devuelve los grupos de glifos.
    ///
    /// Los grupos son los que dibuja la fuente: una ligadura es un grupo con un solo glifo.
    pub(crate) fn shape(&mut self, loaded: &Arc<Loaded>, text: &str) -> Vec<Shaped> {
        let Some(font) = FontRef::from_index(loaded.bytes.as_slice(), loaded.index as usize) else {
            return Vec::new();
        };
        crate::shape::shape(&mut self.shaper, font, text)
    }

    /// Carga la fuente del archivo `path`, sin cambiarle el estilo.
    ///
    /// Sirve para los glifos que la maqueta identifica por su número: el archivo es exactamente
    /// el mismo que usó la pantalla.
    pub(crate) fn load_path(&mut self, path: &Path) -> Option<Arc<Loaded>> {
        self.load_file(path, 400, false)
    }

    /// Devuelve las fuentes con las que se dibuja el texto de `kind`, en el orden en que las
    /// prueba la pantalla: la del texto, las que la siguen en su pila y las de la interfaz y del
    /// terminal.
    ///
    /// Un carácter que la primera fuente no tiene sale de la siguiente, como en la pantalla: así
    /// el PDF y la vista previa enseñan el mismo glifo. Las fuentes genéricas («sans-serif») van
    /// detrás de las concretas del mismo grupo: cada sistema las resuelve distinto y conviene
    /// probar primero las que el usuario eligió.
    pub(crate) fn chain(
        &mut self,
        fonts: &FontSet,
        kind: FontKind,
        weight: u16,
        italic: bool,
    ) -> Vec<FaceUse> {
        let mut out: Vec<FaceUse> = Vec::new();
        let push = |resolver: &mut Resolver, spec: &FontSpec, out: &mut Vec<FaceUse>| {
            let Some(loaded) = resolver.load_spec(spec, weight, italic) else {
                return;
            };
            if out.iter().any(|face| Arc::ptr_eq(&face.loaded, &loaded)) {
                return;
            }
            out.push(resolver.face_use(loaded, weight, italic));
        };
        for group in [self.specs(fonts, kind), self.after(fonts, kind)] {
            // Las fuentes concretas del grupo van primero; las genéricas, detrás.
            for generic in [false, true] {
                for spec in group
                    .iter()
                    .filter(|spec| matches!(spec, FontSpec::Generic(_)) == generic)
                {
                    push(self, spec, &mut out);
                }
            }
        }
        out
    }

    /// La fuente con la que se dibuja, con la negrita y la cursiva que la fuente no tiene.
    fn face_use(&self, loaded: Arc<Loaded>, weight: u16, italic: bool) -> FaceUse {
        // La familia no tiene la negrita o la cursiva pedidas: se simulan.
        let missing = f32::from(weight.saturating_sub(loaded.weight)) / 300.0;
        let bold = missing * (1.0 / 24.0);
        let faux_italic = italic && !loaded.italic;
        FaceUse {
            loaded,
            bold,
            faux_italic,
        }
    }

    /// Devuelve la fuente de respaldo del carácter `c`: la fuente del sistema que lo tiene y la
    /// que se usa cuando la del texto no.
    pub(crate) fn fallback(&mut self, c: char) -> Option<Arc<Loaded>> {
        if let Some(found) = self.fallback.get(&c) {
            return Some(found.clone());
        }
        let found = self.find_fallback(c);
        if let Some(found) = &found {
            self.fallback.insert(c, found.clone());
        }
        found
    }

    /// Las fuentes que se prueban, en orden, para el texto de `kind`.
    fn specs(&self, fonts: &FontSet, kind: FontKind) -> Vec<FontSpec> {
        let ui = || {
            if fonts.ui.is_empty() {
                vec![FontSpec::Generic(GenericFamily::SansSerif)]
            } else {
                fonts.ui.clone()
            }
        };
        match kind {
            FontKind::Ui => ui(),
            FontKind::Mono => {
                if fonts.mono.is_empty() {
                    vec![FontSpec::Generic(GenericFamily::Monospace)]
                } else {
                    fonts.mono.clone()
                }
            }
            // La fuente de fórmulas del sistema: la primera familia cuyo nombre dice "math".
            FontKind::Math => self
                .math_family()
                .map_or_else(ui, |name| vec![FontSpec::Name(name)]),
            FontKind::Custom(index) => {
                let stack = fonts.stacks.get(index as usize);
                match stack {
                    Some(stack) if !stack.fonts.is_empty() => stack.fonts.clone(),
                    _ => ui(),
                }
            }
            _ => ui(),
        }
    }

    /// Las fuentes que van después de las del texto `kind`: las de la interfaz y las del terminal.
    ///
    /// La pantalla prueba las suyas primero y, si no tienen el carácter, las de la interfaz; el
    /// export hace lo mismo para que el glifo salga del mismo sitio.
    fn after(&self, fonts: &FontSet, kind: FontKind) -> Vec<FontSpec> {
        let ui = || {
            if fonts.ui.is_empty() {
                vec![FontSpec::Generic(GenericFamily::SansSerif)]
            } else {
                fonts.ui.clone()
            }
        };
        let mono = || {
            if fonts.mono.is_empty() {
                vec![FontSpec::Generic(GenericFamily::Monospace)]
            } else {
                fonts.mono.clone()
            }
        };
        match kind {
            FontKind::Ui => mono(),
            FontKind::Mono => ui(),
            _ => {
                let mut out = ui();
                out.extend(mono());
                out
            }
        }
    }

    /// El nombre de la familia de fórmulas del sistema, si hay alguna.
    fn math_family(&self) -> Option<String> {
        // Las familias de fórmulas se prefieren en este orden.
        const PREFERRED: [&str; 6] = [
            "Latin Modern Math",
            "STIX Two Math",
            "TeX Gyre Termes Math",
            "DejaVu Math TeX Gyre",
            "XITS Math",
            "Noto Sans Math",
        ];
        let families: Vec<String> = self
            .db
            .faces()
            .flat_map(|face| face.families.iter())
            .map(|(name, _)| name.clone())
            .collect();
        for wanted in PREFERRED {
            if let Some(found) = families
                .iter()
                .find(|name| family_key(name) == family_key(wanted))
            {
                return Some(found.clone());
            }
        }
        families
            .iter()
            .find(|name| name.to_lowercase().contains("math"))
            .cloned()
    }

    /// Carga la fuente de `spec` con el estilo pedido.
    fn load_spec(&mut self, spec: &FontSpec, weight: u16, italic: bool) -> Option<Arc<Loaded>> {
        match spec {
            FontSpec::Path(path) => self.load_file(path, weight, italic),
            FontSpec::Name(name) => self.load_named(name, weight, italic),
            FontSpec::Generic(family) => self.load_generic(*family, weight, italic),
            // Las fuentes incrustadas en el programa no se pueden leer aquí.
            _ => None,
        }
    }

    /// Carga la fuente de un archivo; el estilo forma parte de la clave del caché.
    fn load_file(&mut self, path: &Path, weight: u16, italic: bool) -> Option<Arc<Loaded>> {
        let key = Key {
            source: path.display().to_string(),
            file: true,
            weight,
            italic,
        };
        if let Some(found) = self.loaded.get(&key) {
            return Some(found.clone());
        }
        let loaded = Arc::new(load_bytes(std::fs::read(path).ok()?, 0)?);
        self.loaded.insert(key, loaded.clone());
        Some(loaded)
    }

    /// Carga la fuente de la familia `name` con el estilo pedido.
    fn load_named(&mut self, name: &str, weight: u16, italic: bool) -> Option<Arc<Loaded>> {
        let key = Key {
            source: name.to_owned(),
            file: false,
            weight,
            italic,
        };
        if let Some(found) = self.loaded.get(&key) {
            return Some(found.clone());
        }
        let id = self
            .db
            .query(&fontdb::Query {
                families: &[fontdb::Family::Name(name)],
                weight: fontdb::Weight(weight),
                stretch: fontdb::Stretch::Normal,
                style: style_of(italic),
            })
            .or_else(|| self.lenient(name, weight, italic))?;
        let loaded = self.load_face(id)?;
        self.loaded.insert(key, loaded.clone());
        Some(loaded)
    }

    /// Busca la familia `name` aunque el nombre no coincida exactamente (sin espacios ni
    /// guiones, o con el estilo añadido).
    fn lenient(&self, name: &str, weight: u16, italic: bool) -> Option<fontdb::ID> {
        let wanted = family_key(name);
        let mut best: Option<(i32, fontdb::ID)> = None;
        for face in self.db.faces() {
            let Some(family) = matching_family(face, &wanted) else {
                continue;
            };
            let value = score(face, weight, italic) + family_penalty(&family, &wanted);
            if best.as_ref().is_none_or(|(old, _)| value < *old) {
                best = Some((value, face.id));
            }
        }
        best.map(|(_, id)| id)
    }

    /// Carga la fuente del sistema de la familia genérica `family` con el estilo pedido.
    fn load_generic(
        &mut self,
        family: GenericFamily,
        weight: u16,
        italic: bool,
    ) -> Option<Arc<Loaded>> {
        let key = Key {
            source: format!("generic:{family:?}"),
            file: false,
            weight,
            italic,
        };
        if let Some(found) = self.loaded.get(&key) {
            return Some(found.clone());
        }
        let family: fontdb::Family<'_> = match family {
            GenericFamily::Serif => fontdb::Family::Serif,
            GenericFamily::SansSerif => fontdb::Family::SansSerif,
            GenericFamily::Monospace => fontdb::Family::Monospace,
            GenericFamily::Cursive => fontdb::Family::Cursive,
            GenericFamily::Fantasy => fontdb::Family::Fantasy,
            _ => fontdb::Family::SansSerif,
        };
        let id = self.db.query(&fontdb::Query {
            families: &[family],
            weight: fontdb::Weight(weight),
            stretch: fontdb::Stretch::Normal,
            style: style_of(italic),
        })?;
        let loaded = self.load_face(id)?;
        self.loaded.insert(key, loaded.clone());
        Some(loaded)
    }

    /// Lee la fuente de la base de datos.
    fn load_face(&mut self, id: fontdb::ID) -> Option<Arc<Loaded>> {
        let data = self.db.with_face_data(id, |data, index| {
            load_bytes(data.to_vec(), index).map(Arc::new)
        })??;
        Some(data)
    }

    /// Busca la fuente del sistema que tiene el carácter `c`.
    fn find_fallback(&mut self, c: char) -> Option<Arc<Loaded>> {
        // Las fuentes que según su tabla de rangos no tienen el carácter se descartan; las que no
        // la tienen (las antiguas) se prueban todas, hasta un límite.
        let mut candidates: Vec<(i32, fontdb::ID)> = Vec::new();
        let mut unknown: Vec<fontdb::ID> = Vec::new();
        for face in self.db.faces() {
            let covers = self
                .db
                .with_face_data(face.id, |data, index| {
                    Face::parse(data, index)
                        .map(|face| face.unicode_ranges().contains_char(c))
                        .unwrap_or(false)
                })
                .unwrap_or(false);
            if covers {
                candidates.push((fallback_score(face), face.id));
            } else {
                unknown.push(face.id);
            }
        }
        candidates.sort_by_key(|(score, id)| (*score, *id));
        for (_, id) in candidates {
            if let Some(loaded) = self.load_face(id)
                && loaded.glyph(c).is_some()
            {
                return Some(loaded);
            }
        }
        for id in unknown.into_iter().take(32) {
            if let Some(loaded) = self.load_face(id)
                && loaded.glyph(c).is_some()
            {
                return Some(loaded);
            }
        }
        None
    }
}

/// El estilo que se pide a la base de datos de las fuentes.
fn style_of(italic: bool) -> fontdb::Style {
    if italic {
        fontdb::Style::Italic
    } else {
        fontdb::Style::Normal
    }
}

/// El nombre de la familia, comparable sin distinguir mayúsculas, espacios ni guiones.
fn family_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// La familia de `face` que corresponde al nombre pedido, si la hay.
fn matching_family(face: &FaceInfo, wanted: &str) -> Option<String> {
    let mut loose: Option<String> = None;
    for (name, _) in &face.families {
        let key = family_key(name);
        if key == wanted {
            return Some(name.clone());
        }
        // A veces el nombre pedido lleva el estilo ("Arial Bold"): se busca la familia que lo
        // contiene.
        if loose.is_none() && (key.contains(wanted) || wanted.contains(&key)) {
            loose = Some(name.clone());
        }
    }
    loose
}

/// El castigo de una familia que sólo se parece al nombre pedido.
fn family_penalty(family: &str, wanted: &str) -> i32 {
    let key = family_key(family);
    if key == wanted {
        0
    } else if key.contains(wanted) || wanted.contains(&key) {
        50
    } else {
        100
    }
}

/// Qué tan bien encaja la fuente con el estilo pedido: menor es mejor.
fn score(face: &FaceInfo, weight: u16, italic: bool) -> i32 {
    let style = match (italic, face.style) {
        (true, Style::Normal) => 400,
        (false, Style::Italic | Style::Oblique) => 100,
        _ => 0,
    };
    let diff = (i32::from(face.weight.0) - i32::from(weight)).abs();
    style + diff
}

/// Qué tan encaja la fuente como respaldo: menor es mejor.
///
/// Se prefieren las verticales: la pantalla usa la fuente normal de la familia, no la inclinada.
fn fallback_score(face: &FaceInfo) -> i32 {
    let name = face
        .families
        .iter()
        .map(|(name, _)| name.as_str())
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let mut score = 0;
    if name.contains("emoji") || name.contains("symbol") || name.contains("dingbat") {
        score += 300;
    }
    if name.contains("mono") {
        score += 200;
    }
    if name.contains("serif") {
        score += 50;
    }
    if name.contains("noto sans") || name.contains("dejavu sans") {
        score -= 50;
    }
    if face.style != Style::Normal {
        score += 100;
    }
    score + i32::from(face.weight.0) / 100
}

/// Lee la fuente de los bytes `bytes` (la cara `index` del archivo).
pub(crate) fn load_bytes(bytes: Vec<u8>, index: u32) -> Option<Loaded> {
    // El mapa de caracteres (el glifo de cada carácter) y el avance de cada glifo, en unidades
    // de la fuente.
    let (glyphs, advances) = {
        let font = FontRef::from_index(&bytes, index as usize)?;
        let charmap = font.charmap();
        let mut glyphs = HashMap::new();
        charmap.enumerate(|code, id| {
            if let Some(c) = char::from_u32(code) {
                glyphs.entry(c).or_insert(id);
            }
        });
        let metrics = font.glyph_metrics(&[]);
        let advances: Vec<f32> = (0..metrics.glyph_count())
            .map(|id| metrics.advance_width(id))
            .collect();
        (glyphs, advances)
    };
    // Los metadatos los da el lector de TrueType.
    let (name, units_per_em, ascender, descender, italic_angle, weight, italic, bbox) = {
        let face = Face::parse(&bytes, index).ok()?;
        let bbox = face.global_bounding_box();
        (
            post_script_name(&face).unwrap_or_else(|| "Font".to_owned()),
            face.units_per_em(),
            face.ascender(),
            face.descender(),
            face.italic_angle(),
            face.weight().to_number(),
            face.is_italic() || face.is_oblique(),
            (bbox.x_min, bbox.y_min, bbox.x_max, bbox.y_max),
        )
    };
    // `OTTO` es una fuente con contornos CFF; el resto tiene contornos TrueType.
    let cff = has_cff(&bytes, index);
    Some(Loaded {
        bytes: Arc::new(bytes),
        index,
        name,
        units_per_em,
        ascender,
        descender,
        italic_angle,
        weight,
        italic,
        bbox,
        cff,
        glyphs,
        advances,
    })
}

/// Si la cara `index` del archivo tiene contornos CFF (en vez de TrueType).
///
/// Las colecciones de fuentes (`.ttc`) pueden tener caras de los dos tipos: hay que mirar la
/// tabla de la cara, no el beginning del archivo.
fn has_cff(bytes: &[u8], index: u32) -> bool {
    let directory = if bytes.starts_with(b"ttcf") {
        // Las colecciones: la lista de las caras, cada una con su tabla de tablas.
        let at = 12 + index as usize * 4;
        let Some(offset) = bytes.get(at..at + 4).and_then(be_u32) else {
            return false;
        };
        offset as usize
    } else {
        0
    };
    let Some(tables) = bytes.get(directory..) else {
        return false;
    };
    let Some(count) = tables.get(4..6).and_then(be_u16) else {
        return false;
    };
    (0..count as usize).any(|i| {
        tables
            .get(12 + i * 16..16 + i * 16)
            .is_some_and(|record| &record[0..4] == b"CFF " || &record[0..4] == b"CFF2")
    })
}

/// Los cuatro bytes de `bytes`, como un número grande.
fn be_u32(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

/// Los dos bytes de `bytes`, como un número grande.
fn be_u16(bytes: &[u8]) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.try_into().ok()?))
}

/// El nombre PostScript de la fuente.
fn post_script_name(face: &Face<'_>) -> Option<String> {
    let mut best: Option<(u8, String)> = None;
    for name in face.names() {
        if name.name_id != 6 {
            continue;
        }
        let Some(text) = name.to_string() else {
            continue;
        };
        let rank = match name.platform_id {
            PlatformId::Windows => 2,
            PlatformId::Unicode => 1,
            _ => 0,
        };
        if best.as_ref().is_none_or(|(old, _)| rank > *old) {
            best = Some((rank, text));
        }
    }
    best.map(|(_, name)| name)
}

/// El subconjunto de una fuente: los glifos que se usan y el archivo ya recortado.
pub(crate) struct Subset {
    /// El archivo de la fuente con solo los glifos usados.
    pub bytes: Vec<u8>,
    /// El glifo del subconjunto de cada glifo de la fuente entera.
    pub map: HashMap<u16, u16>,
}

impl Subset {
    /// El glifo del subconjunto que corresponde al glifo `old` de la fuente entera.
    pub(crate) fn gid(&self, old: u16) -> u16 {
        self.map.get(&old).copied().unwrap_or(old)
    }
}

/// Recorta la fuente `loaded` a los glifos de `used`.
///
/// Si la fuente no se puede recortar, se devuelve `None` y se incrusta entera.
pub(crate) fn subset(loaded: &Loaded, used: &Used) -> Option<Subset> {
    let mut remapper = GlyphRemapper::new();
    for &glyph in &used.glyphs {
        remapper.remap(glyph);
    }
    let bytes = subsetter::subset(&loaded.bytes, loaded.index, &remapper).ok()?;
    let mut map = HashMap::new();
    for old in remapper.remapped_gids() {
        if let Some(new) = remapper.get(old) {
            map.insert(old, new);
        }
    }
    Some(Subset { bytes, map })
}

/// Una fuente incrustada en el PDF.
pub(crate) struct Embedded {
    /// El número del objeto de la fuente.
    pub id: usize,
}

impl Embedded {
    /// Escribe en el PDF la fuente `loaded`, con los glifos de `used`.
    ///
    /// `subset` es el recorte de la fuente; si no hay, se incrusta la fuente entera.
    pub(crate) fn write(
        writer: &mut Writer,
        loaded: &Loaded,
        used: &Used,
        subset: Option<&Subset>,
    ) -> Embedded {
        let em = f64::from(loaded.units_per_em.max(1));
        let scale = |value: i16| (f64::from(value) * 1000.0 / em).round() as i64;
        // El número de cada glifo en el PDF: el del subconjunto, si lo hay.
        let gid = |old: u16| subset.map_or(old, |subset| subset.gid(old));
        // El archivo de la fuente, comprimido.
        let bytes: &[u8] = subset.map_or(&loaded.bytes, |subset| &subset.bytes);
        let file = if loaded.cff {
            writer.stream_with_extra(
                bytes,
                &format!("/Subtype /OpenType /Length1 {}", bytes.len()),
            )
        } else {
            writer.stream_with_extra(bytes, &format!("/Length1 {}", bytes.len()))
        };
        let mut flags = 32; // Nonsymbolic.
        if loaded.italic_angle.abs() > 0.01 {
            flags |= 64; // Italic.
        }
        let (x0, y0, x1, y1) = loaded.bbox;
        let descriptor = writer.object(&format!(
            "<< /Type /FontDescriptor /FontName /{} /Flags {flags} \
             /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} \
             /StemV 80 /FontFile{} {file} 0 R >>",
            escape(&loaded.name),
            scale(x0),
            scale(y0),
            scale(x1),
            scale(y1),
            loaded.italic_angle,
            scale(loaded.ascender),
            scale(loaded.descender),
            scale((f64::from(loaded.ascender) * 0.7) as i16),
            if loaded.cff { 3 } else { 2 },
        ));
        let subtype = if loaded.cff {
            "/CIDFontType0"
        } else {
            "/CIDFontType2"
        };
        let mut body = format!(
            "<< /Type /Font /Subtype {subtype} /BaseFont /{} \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
             /FontDescriptor {descriptor} 0 R /DW 0 /W [",
            escape(&loaded.name)
        );
        body.push_str(&widths(loaded, used, &gid));
        body.push_str(" ]");
        if !loaded.cff {
            body.push_str(" /CIDToGIDMap /Identity");
        }
        body.push_str(" >>");
        let descendant = writer.object(&body);
        let to_unicode = writer.stream(to_unicode_cmap(used, &gid).as_bytes());
        let id = writer.object(&format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /{} /Encoding /Identity-H \
             /DescendantFonts [{descendant} 0 R] /ToUnicode {to_unicode} 0 R >>",
            escape(&loaded.name)
        ));
        Embedded { id }
    }
}

/// Los anchos de los glifos usados, en la forma `/W [...]`.
fn widths(loaded: &Loaded, used: &Used, gid: &dyn Fn(u16) -> u16) -> String {
    let mut out = String::new();
    let em = f64::from(loaded.units_per_em.max(1));
    let mut run: Option<(u16, Vec<i64>)> = None;
    for &old in &used.glyphs {
        let id = gid(old);
        let width = (f64::from(loaded.advance(old)) * 1000.0 / em).round() as i64;
        match &mut run {
            Some((start, list)) if *start + list.len() as u16 == id => list.push(width),
            _ => {
                if let Some((start, list)) = run.take() {
                    push_widths(&mut out, start, &list);
                }
                run = Some((id, vec![width]));
            }
        }
    }
    if let Some((start, list)) = run {
        push_widths(&mut out, start, &list);
    }
    out
}

/// Escribe un rango de anchos: `/id [w1 w2 ...]`.
fn push_widths(out: &mut String, start: u16, list: &[i64]) {
    use std::fmt::Write as _;
    if list.is_empty() {
        return;
    }
    let _ = write!(out, " {start} [");
    for width in list {
        let _ = write!(out, " {width}");
    }
    out.push_str(" ]");
}

/// El mapa `ToUnicode`: del número del glifo al carácter Unicode.
fn to_unicode_cmap(used: &Used, gid: &dyn Fn(u16) -> u16) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    out.push_str("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n");
    out.push_str("/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n");
    out.push_str("/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n");
    out.push_str("1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    let mut chunk = String::new();
    let mut count = 0;
    for (&old, text) in &used.unicode {
        let id = gid(old);
        // El texto entero va en un solo destino: una ligadura cubre varios caracteres.
        let mut units = String::new();
        for unit in text.encode_utf16() {
            let _ = write!(units, "{unit:04X}");
        }
        let _ = write!(chunk, "<{id:04X}> <{units}>\n");
        count += 1;
        if count % 100 == 0 {
            let _ = write!(out, "{count} beginbfchar\n{chunk}endbfchar\n");
            chunk.clear();
            count = 0;
        }
    }
    if count > 0 {
        let _ = write!(out, "{count} beginbfchar\n{chunk}endbfchar\n");
    }
    out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out
}

/// Escapa un nombre para un objeto del PDF.
fn escape(name: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '.') {
            out.push(c);
        } else {
            let _ = write!(out, "#{:02X}", c as u32 & 0xff);
        }
    }
    if out.is_empty() {
        out.push_str("Font");
    }
    out
}
