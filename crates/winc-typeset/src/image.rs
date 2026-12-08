//! 图片的圆角像素：后台缩放后只处理四个角，绘制时直接复用，不改原图。

use std::ops::Deref;

use winc_preview::image::Pixels;

/// Markdown 内嵌图片的圆角半径（逻辑像素），屏幕与 PDF 共用。
pub const IMAGE_RADIUS: f32 = 5.0;

/// 按显示尺寸绘制并已裁好圆角的图片；缓存同时区分像素尺寸和显示比例。
pub struct ImagePixels {
    pixels: Pixels,
    radius: f32,
}

fn radius(width: u32, height: u32, scale: f32) -> f32 {
    (IMAGE_RADIUS * scale)
        .max(0.0)
        .min(width.min(height) as f32 / 2.0)
}

impl ImagePixels {
    /// 按显示比例裁出抗锯齿圆角；保留 RGB 和原有透明度，只减小角上的 alpha。
    pub fn new(mut pixels: Pixels, scale: f32) -> Self {
        let radius = radius(pixels.width, pixels.height, scale);
        let corner = radius.ceil() as u32;
        for y in 0..corner {
            for x in 0..corner {
                let distance = (radius - x as f32 - 0.5).hypot(radius - y as f32 - 0.5);
                let coverage = (radius - distance + 0.5).clamp(0.0, 1.0);
                if coverage >= 1.0 {
                    continue;
                }
                for py in [y, pixels.height - 1 - y] {
                    for px in [x, pixels.width - 1 - x] {
                        let at = ((py as usize * pixels.width as usize + px as usize) * 4) + 3;
                        if let Some(alpha) = pixels.rgba.get_mut(at) {
                            *alpha = (*alpha as f32 * coverage).round() as u8;
                        }
                    }
                }
            }
        }
        Self { pixels, radius }
    }

    /// 此缓存的尺寸和有效圆角是否适合 `scale` 下的显示。
    pub fn matches(&self, size: (u32, u32), scale: f32) -> bool {
        (self.width, self.height) == size && self.radius == radius(size.0, size.1, scale)
    }
}

impl Deref for ImagePixels {
    type Target = Pixels;

    fn deref(&self) -> &Pixels {
        &self.pixels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(width: u32, height: u32, alpha: u8) -> Pixels {
        Pixels {
            width,
            height,
            rgba: [12, 34, 56, alpha].repeat((width * height) as usize),
        }
    }

    #[test]
    fn image_corners_are_rounded_without_changing_the_center_or_rgb() {
        let rounded = ImagePixels::new(pixels(40, 30, 255), 1.0);
        let alpha = |x: usize, y: usize| rounded.rgba[(y * 40 + x) * 4 + 3];
        for (x, y) in [(0, 0), (39, 0), (0, 29), (39, 29)] {
            assert_eq!(alpha(x, y), 0);
        }
        assert_eq!(alpha(5, 0), 255);
        assert_eq!(alpha(20, 15), 255);
        assert!((1..255).contains(&alpha(1, 1)));
        assert!(
            rounded
                .rgba
                .chunks_exact(4)
                .all(|pixel| pixel[..3] == [12, 34, 56])
        );
    }

    #[test]
    fn image_rounding_preserves_existing_transparency() {
        let opaque = ImagePixels::new(pixels(40, 30, 255), 1.0);
        let translucent = ImagePixels::new(pixels(40, 30, 128), 1.0);
        for (a, b) in opaque
            .rgba
            .chunks_exact(4)
            .zip(translucent.rgba.chunks_exact(4))
        {
            assert!((b[3] as f32 - a[3] as f32 * 128.0 / 255.0).abs() <= 1.0);
        }
    }

    #[test]
    fn image_cache_accounts_for_display_scale_even_at_the_same_pixel_size() {
        let rounded = ImagePixels::new(pixels(40, 30, 255), 2.0);
        assert!(rounded.matches((40, 30), 2.0));
        assert!(!rounded.matches((40, 30), 1.0));
        assert!(!rounded.matches((30, 40), 2.0));
        assert_eq!(rounded.radius, 10.0);
    }

    #[test]
    fn image_rounding_clamps_to_small_and_empty_images() {
        for (width, height) in [(0, 0), (0, 4), (1, 1), (1, 8), (3, 3), (4, 7)] {
            let rounded = ImagePixels::new(pixels(width, height, 255), 2.0);
            assert!(rounded.radius <= width.min(height) as f32 / 2.0);
            assert_eq!(rounded.rgba.len(), (width * height * 4) as usize);
            assert!(rounded.rgba.chunks_exact(4).any(|pixel| pixel[3] > 0) || width * height == 0);
        }
    }
}
