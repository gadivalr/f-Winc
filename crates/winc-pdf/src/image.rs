//! Las imágenes del PDF: los píxeles y el objeto donde se ponen.
//!
//! Las imágenes se incrustan tal cual (RGB con filtro 0 de PNG, comprimido con Flate); si tienen
//! transparencia, va aparte una máscara de gris. Los SVG se dibujan con las fuentes del sistema y
//! se rasterizan al doble de su tamaño en la página.

use winc_preview::image::{Picture, Pixels, Source};

/// El lado mayor de una imagen incrustada, en píxeles.
///
/// Las imágenes más grandes se reducen: en la página se ven igual y el archivo pesa menos.
const MAX_SIDE: u32 = 2200;

/// Los datos de una imagen para el PDF.
pub(crate) struct ImageData {
    /// El ancho, en píxeles.
    pub width: u32,
    /// El alto, en píxeles.
    pub height: u32,
    /// Las filas de la imagen: cada una, un byte de filtro y los tres canales.
    pub rgb: Vec<u8>,
    /// La transparencia: cada fila, un byte de filtro y un canal. `None` si la imagen es opaca.
    pub alpha: Option<Vec<u8>>,
}

/// Los datos de la imagen de `picture`, del tamaño en que se muestra `display` (píxeles lógicos).
pub(crate) fn data(picture: &Picture, display: (u32, u32)) -> Option<ImageData> {
    let pixels = match &picture.source {
        Source::Raster(pixels) => reduced(pixels),
        Source::Vector(_) => {
            // Los SVG se rasterizan al doble: en la página se ven nítidos.
            let (w, h) = (display.0.max(1) * 2, display.1.max(1) * 2);
            picture.render(w, h)
        }
    };
    if pixels.width == 0 || pixels.height == 0 {
        return None;
    }
    let mut rgb = Vec::with_capacity(
        pixels.width as usize * pixels.height as usize * 3 + pixels.height as usize,
    );
    let mut alpha =
        Vec::with_capacity(pixels.width as usize * pixels.height as usize + pixels.height as usize);
    let mut transparent = false;
    for y in 0..pixels.height {
        rgb.push(0); // El filtro 0 de PNG: la fila va tal cual.
        alpha.push(0);
        for x in 0..pixels.width {
            let at = ((y * pixels.width + x) * 4) as usize;
            let (r, g, b, a) = (
                pixels.rgba[at],
                pixels.rgba[at + 1],
                pixels.rgba[at + 2],
                pixels.rgba[at + 3],
            );
            rgb.extend_from_slice(&[r, g, b]);
            alpha.push(a);
            transparent |= a != 255;
        }
    }
    Some(ImageData {
        width: pixels.width,
        height: pixels.height,
        rgb,
        alpha: transparent.then_some(alpha),
    })
}

/// La imagen `pixels` reducida si es muy grande.
fn reduced(pixels: &Pixels) -> Pixels {
    let long = pixels.width.max(pixels.height);
    if long <= MAX_SIDE {
        return pixels.clone();
    }
    let scale = MAX_SIDE as f32 / long as f32;
    let width = ((pixels.width as f32 * scale).round() as u32).max(1);
    let height = ((pixels.height as f32 * scale).round() as u32).max(1);
    winc_preview::image::resize(pixels, width, height)
}
