//! Los parámetros de la exportación: la página, los colores y las fuentes.

use cpui_render::{Color, FontKind, FontSet};
use winc_syntax::TokenKind;

/// El tamaño del papel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageSize {
    /// A4 (210 × 297 mm).
    A4,
    /// Carta (8,5 × 11 pulgadas).
    Letter,
    /// Legal (8,5 × 14 pulgadas).
    Legal,
    /// A5 (148 × 210 mm).
    A5,
}

impl PageSize {
    /// Todos los tamaños, en el orden en que se muestran en la interfaz.
    pub const ALL: [PageSize; 4] = [PageSize::A4, PageSize::Letter, PageSize::Legal, PageSize::A5];

    /// El nombre del tamaño, para la interfaz.
    pub fn name(self) -> &'static str {
        match self {
            PageSize::A4 => "A4",
            PageSize::Letter => "Letter",
            PageSize::Legal => "Legal",
            PageSize::A5 => "A5",
        }
    }

    /// El ancho y el alto del papel, en puntos (1/72 de pulgada), sin orientación.
    pub fn points(self) -> (f32, f32) {
        match self {
            PageSize::A4 => (595.28, 841.89),
            PageSize::Letter => (612.0, 792.0),
            PageSize::Legal => (612.0, 1008.0),
            PageSize::A5 => (419.53, 595.28),
        }
    }
}

/// La orientación de la página.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    /// Vertical.
    Portrait,
    /// Horizontal.
    Landscape,
}

/// La página del PDF.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Page {
    /// El tamaño del papel.
    pub size: PageSize,
    /// La orientación.
    pub orientation: Orientation,
    /// El margen de arriba, en puntos.
    pub margin_top: f32,
    /// El margen de abajo, en puntos.
    pub margin_bottom: f32,
    /// El margen de la izquierda, en puntos.
    pub margin_left: f32,
    /// El margen de la derecha, en puntos.
    pub margin_right: f32,
}

impl Default for Page {
    fn default() -> Page {
        Page {
            size: PageSize::A4,
            orientation: Orientation::Portrait,
            margin_top: 48.0,
            margin_bottom: 48.0,
            margin_left: 48.0,
            margin_right: 48.0,
        }
    }
}

impl Page {
    /// El ancho y el alto de la página, en puntos, con la orientación aplicada.
    pub fn points(self) -> (f32, f32) {
        let (w, h) = self.size.points();
        match self.orientation {
            Orientation::Portrait => (w, h),
            Orientation::Landscape => (h, w),
        }
    }
}

/// Los colores del documento: los mismos que usa la ventana.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    /// El color del texto.
    pub text: Color,
    /// El color del texto secundario (图注, citas,六级标题).
    pub muted: Color,
    /// El color de los enlaces.
    pub accent: Color,
    /// El color del texto sobre el color de acento.
    pub on_accent: Color,
    /// El fondo de la página.
    pub background: Color,
    /// El fondo de los bloques de código.
    pub surface: Color,
    /// Si el tema es oscuro.
    pub dark: bool,
}

/// Los parámetros de la exportación.
///
/// Los tamaños van en puntos (1/72 de pulgada), la medida del PDF: el ancho de la columna sale de
/// los márgenes de la página y el tamaño del texto es el del papel.
pub struct Options {
    /// El tamaño del texto, en puntos.
    pub body_size: f32,
    /// Las fuentes: las mismas que usa la ventana.
    pub fonts: FontSet,
    /// El tipo de fuente del texto de Markdown.
    pub prose: FontKind,
    /// El tipo de fuente de las fórmulas.
    pub math: FontKind,
    /// Los colores.
    pub theme: Theme,
    /// La página.
    pub page: Page,
    /// El color de cada clase de marca de sintaxis, para los bloques de código.
    pub syntax: Box<dyn Fn(TokenKind) -> Color + Send>,
}

/// Los puntos por píxel lógico: el papel es más pequeño que la pantalla.
pub const SCALE: f32 = 0.75;

/// Convierte milímetros en puntos.
pub fn mm_to_pt(mm: f32) -> f32 {
    mm * 72.0 / 25.4
}

/// Convierte puntos en píxeles lógicos.
pub fn pt_to_px(pt: f32) -> f32 {
    pt / SCALE
}
