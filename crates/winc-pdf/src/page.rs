//! Repartir el contenido maquetado en páginas.
//!
//! Los bloques se mantienen enteros: un bloque que no cabe en lo que queda de la página pasa a la
//! siguiente. Un bloque más alto que una página (una tabla larga, un bloque de código) se parte
//! por sus elementos.

use cpui_render::Rect;
use winc_typeset::Item;

use crate::layout::Block;

/// Una página: los elementos, con las coordenadas relativas a la esquina superior izquierda del
/// área de contenido de la página.
pub(crate) struct Page {
    /// Los elementos.
    pub items: Vec<Item>,
}

/// Reparte los bloques `blocks` en páginas de alto `height` (píxeles lógicos).
pub(crate) fn paginate(blocks: &[Block], height: f32) -> Vec<Page> {
    let mut pages: Vec<Page> = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    // La posición vertical del cursor en la página actual.
    let mut y = 0.0;
    // El final del bloque anterior, para saber cuánto espacio hay entre bloques.
    let mut prev_bottom = 0.0;
    for block in blocks {
        let gap = (block.top - prev_bottom).max(0.0);
        // ¿Cabe el bloque entero en lo que queda de la página?
        if !items.is_empty() && y + gap + block.height > height {
            pages.push(Page {
                items: std::mem::take(&mut items),
            });
            y = 0.0;
        } else {
            y += gap;
        }
        // Colocar los elementos del bloque; si no caben, se pasa a la página siguiente.
        let mut offset = y;
        for item in &block.items {
            let (top, bottom) = item.span_y();
            if !items.is_empty() && offset + bottom > height {
                pages.push(Page {
                    items: std::mem::take(&mut items),
                });
                offset = -top;
            }
            items.push(moved(item.clone(), offset));
        }
        y = offset + block.height;
        prev_bottom = block.top + block.height;
    }
    pages.push(Page { items });
    pages
}

/// El elemento `item` movido `dy` píxeles hacia abajo.
fn moved(item: Item, dy: f32) -> Item {
    match item {
        Item::Text {
            x,
            baseline,
            text,
            font,
            color,
            span,
        } => Item::Text {
            x,
            baseline: baseline + dy,
            text,
            font,
            color,
            span,
        },
        Item::Glyph {
            rect,
            x,
            baseline,
            path,
            gid,
            size,
            color,
        } => Item::Glyph {
            rect: shifted(rect, dy),
            x,
            baseline: baseline + dy,
            path,
            gid,
            size,
            color,
        },
        Item::Rule {
            rect,
            color,
            thickness,
        } => Item::Rule {
            rect: shifted(rect, dy),
            color,
            thickness,
        },
        Item::Fill {
            rect,
            color,
            radius,
        } => Item::Fill {
            rect: shifted(rect, dy),
            color,
            radius,
        },
        Item::Corners { rect, color, radii } => Item::Corners {
            rect: shifted(rect, dy),
            color,
            radii,
        },
        Item::Image {
            rect,
            path,
            at,
            title,
        } => Item::Image {
            rect: shifted(rect, dy),
            title,
            path,
            at,
        },
        Item::Link {
            rect,
            url,
            text,
            title,
        } => Item::Link {
            rect: shifted(rect, dy),
            title,
            url,
            text,
        },
        Item::Spot { rect, at } => Item::Spot {
            rect: shifted(rect, dy),
            at,
        },
        Item::Check {
            rect,
            checked,
            source,
        } => Item::Check {
            rect: shifted(rect, dy),
            checked,
            source,
        },
        Item::Code {
            rect,
            text,
            diagram,
            command,
            source,
            chars,
        } => Item::Code {
            rect: shifted(rect, dy),
            text,
            diagram,
            command,
            source,
            chars,
        },
        Item::Table {
            rect,
            align,
            caret_prefix,
            cols,
            rows,
        } => Item::Table {
            rect: shifted(rect, dy),
            align,
            caret_prefix,
            cols,
            rows,
        },
        Item::Path {
            rect,
            strokes,
            width,
            color,
        } => Item::Path {
            rect: shifted(rect, dy),
            strokes: moved_strokes(&strokes, dy),
            width,
            color,
        },
        Item::Polygon {
            rect,
            points,
            color,
        } => Item::Polygon {
            rect: shifted(rect, dy),
            points: moved_points(&points, dy),
            color,
        },
    }
}

/// El rectángulo `rect` movido `dy` píxeles hacia abajo.
fn shifted(rect: Rect, dy: f32) -> Rect {
    Rect::new(rect.x, rect.y + dy, rect.w, rect.h)
}

/// Las líneas de `strokes` movidas `dy` píxeles hacia abajo.
fn moved_strokes(
    strokes: &[cpui_render::Stroke],
    dy: f32,
) -> std::sync::Arc<[cpui_render::Stroke]> {
    let moved: Vec<cpui_render::Stroke> = strokes
        .iter()
        .map(|&stroke| winc_typeset::shift(stroke, 0.0, dy))
        .collect();
    moved.into()
}

/// Los vértices de `points` movidos `dy` píxeles hacia abajo.
fn moved_points(points: &[(f32, f32)], dy: f32) -> std::sync::Arc<[(f32, f32)]> {
    let moved: Vec<(f32, f32)> = points.iter().map(|&(x, y)| (x, y + dy)).collect();
    moved.into()
}
