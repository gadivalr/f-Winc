//! Los parámetros de la exportación: la página, los colores y las fuentes.

use cpui_render::{Color, FontKind, FontSet, FontSpec};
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
    pub const ALL: [PageSize; 4] = [
        PageSize::A4,
        PageSize::Letter,
        PageSize::Legal,
        PageSize::A5,
    ];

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

impl Theme {
    /// El tema clásico: papel blanco, texto negro y el código sobre un gris muy claro.
    ///
    /// No depende de la paleta de la ventana: el PDF se ve igual con el tema claro y con el
    /// oscuro.
    pub fn classic() -> Theme {
        Theme {
            text: Color::hex(0x000000),
            muted: Color::hex(0x595959),
            accent: Color::hex(0x0563c1),
            on_accent: Color::hex(0xffffff),
            background: Color::hex(0xffffff),
            surface: Color::hex(0xf5f5f5),
            dark: false,
        }
    }
}

/// Los colores del resaltado de sintaxis del tema clásico: pensados para papel blanco.
///
/// Los mismos que usa el tema claro de la ventana, para que el código se lea en los dos casos.
pub fn classic_syntax(kind: TokenKind) -> Color {
    match kind {
        TokenKind::Text | TokenKind::Operator => Color::hex(0x000000),
        TokenKind::Keyword | TokenKind::Tag | TokenKind::Strong => Color::hex(0x0000ff),
        TokenKind::Builtin | TokenKind::Type | TokenKind::Emphasis => Color::hex(0x267f99),
        TokenKind::String | TokenKind::Inserted => Color::hex(0xa31515),
        TokenKind::Number | TokenKind::Escape => Color::hex(0x098658),
        TokenKind::Comment => Color::hex(0x008000),
        TokenKind::Function | TokenKind::Macro | TokenKind::Link => Color::hex(0x795e26),
        TokenKind::Decorator | TokenKind::Heading => Color::hex(0xaf00db),
        TokenKind::Property
        | TokenKind::Variable
        | TokenKind::Parameter
        | TokenKind::Namespace
        | TokenKind::Constant
        | TokenKind::Interpolation
        | TokenKind::Attribute => Color::hex(0x001080),
        TokenKind::Deleted => Color::hex(0xcd3131),
        TokenKind::Warning => Color::hex(0xbf8803),
        TokenKind::Separator => Color::hex(0x6a737d),
    }
}

/// Dónde se dibuja el número de página: en el pie, dentro del margen inferior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageNumbers {
    /// Sin numeración.
    #[default]
    Off,
    /// Centrado en la columna de texto.
    Center,
    /// A la derecha de la columna de texto.
    Right,
    /// A la izquierda de la columna de texto.
    Left,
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
    /// El grupo de fuentes de las fórmulas: se usa para leer la tabla MATH del archivo de la
    /// fuente (el grosor de la línea de fracción, la altura mínima de los operadores grandes).
    pub math_specs: Vec<FontSpec>,
    /// Los colores.
    pub theme: Theme,
    /// La página.
    pub page: Page,
    /// El número de página en el pie de cada página.
    pub page_numbers: PageNumbers,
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

#[cfg(test)]
mod tests {
    use super::classic_syntax;
    use winc_syntax::TokenKind;

    #[test]
    fn interpolation_uses_the_variable_color() {
        assert_eq!(
            classic_syntax(TokenKind::Interpolation),
            classic_syntax(TokenKind::Variable)
        );
    }
}
