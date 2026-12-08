//! Dar forma al texto: los grupos de caracteres y los glifos que los dibujan.
//!
//! La vista previa dibuja el texto ya formado: las letras que la fuente puede unir (las
//! ligaduras) se dibujan con un solo glifo, no con dos. El PDF tiene que dibujar los mismos
//! glifos, así que aquí se da forma al texto con `swash` y se sacan los números de los glifos.

use swash::FontRef;
use swash::shape::ShapeContext;
use swash::text::{Codepoint, Script};

/// Un grupo de caracteres con los glifos que forman.
pub(crate) struct Shaped {
    /// El primer byte del grupo en el texto.
    pub start: usize,
    /// El byte siguiente al grupo.
    pub end: usize,
    /// Los números de los glifos del grupo, en orden de dibujo.
    pub glyphs: Vec<u16>,
}

impl Shaped {
    /// El número del glifo del grupo, si el grupo se dibuja con un solo glifo.
    ///
    /// Una ligadura se dibuja con un glifo; un grupo con varios glifos (un signo de
    /// puntuación con un acento, por ejemplo) no se puede usar tal cual.
    pub(crate) fn single(&self) -> Option<u16> {
        match self.glyphs.as_slice() {
            [glyph] => Some(*glyph),
            _ => None,
        }
    }
}

/// Da forma a `text` con la fuente `font` y devuelve los grupos de glifos.
///
/// `font` es la fuente con la que se va a dibujar el texto; el contexto `context` se guarda
/// entre llamadas porque guarda las tablas de la fuente.
pub(crate) fn shape(context: &mut ShapeContext, font: FontRef<'_>, text: &str) -> Vec<Shaped> {
    let mut out = Vec::new();
    let mut shaper = context.builder(font).script(script_of(text)).build();
    shaper.add_str(text);
    shaper.shape_with(|cluster| {
        out.push(Shaped {
            start: cluster.source.start as usize,
            end: cluster.source.end as usize,
            glyphs: cluster.glyphs.iter().map(|glyph| glyph.id).collect(),
        });
    });
    out
}

/// El guion del texto: el del primer carácter que tiene guion propio.
///
/// Los caracteres comunes (los espacios, los signos) no dicen nada del guion; los heredados
/// (los acentos) dependen de la letra que los acompaña.
fn script_of(text: &str) -> Script {
    for c in text.chars() {
        let script = c.script();
        if !matches!(script, Script::Common | Script::Inherited | Script::Unknown) {
            return script;
        }
    }
    Script::Latin
}
