//! 画公式里的细线和字形。
//!
//! 细线（分数线、上划线、下划线）按设备像素对齐：上边缘落在像素网格上；不足一个设备像素时
//! 画一个像素、把颜色的透明度按比例调低，线不会消失，也不会比字体画的粗。
//!
//! 字形（公式里的大运算符用字体自带的变体时）是另一个字形编号：按它的轮廓涂色，导出的 PDF
//! 里按字形编号画，两边一样。

use std::path::Path;

use cpui_render::{Color, Frame, Rect};

/// 画一条细线：`rect` 是准确的范围（上下边缘是线的粗细），`color` 是线的颜色。
pub(crate) fn rule(frame: &mut Frame<'_>, rect: Rect, color: Color, clip: Rect) {
    let scale = frame.scale().max(1e-3);
    let hairline = 1.0 / scale;
    // 上边缘对齐到设备像素网格：横线落在像素缝里时栅格化会把它丢掉。
    let top = (rect.y * scale).floor() / scale;
    let thickness = rect.h;
    // 不足一个设备像素时画一个像素，透明度按比例调低：线不会消失，也不会比字体画的粗。
    let (height, alpha) = if thickness * scale < 1.0 {
        (hairline, color.a * thickness * scale)
    } else {
        (thickness, color.a)
    };
    frame.rect_clipped(
        Rect::new(rect.x, top, rect.w, height),
        0.0,
        color.alpha(alpha),
        clip,
    );
}

/// 画一个字形：`path` 是字体文件，`gid` 是字形编号，画在 (`x`, `baseline`)，大小 `size`。
///
/// 字形读不出来时不画（公式里的其余部分照常）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn glyph(
    frame: &mut Frame<'_>,
    path: &Path,
    gid: u16,
    x: f32,
    baseline: f32,
    size: f32,
    color: Color,
    clip: Rect,
) {
    let scale = frame.scale().max(1e-3);
    let Some(mask) = winc_typeset::glyph_mask(path, gid, size, scale) else {
        return;
    };
    // 遮罩按覆盖度着色。
    let (r, g, b) = (
        (color.r * 255.0).round() as u8,
        (color.g * 255.0).round() as u8,
        (color.b * 255.0).round() as u8,
    );
    let mut rgba = Vec::with_capacity(mask.coverage.len() * 4);
    for &coverage in &mask.coverage {
        let a = (coverage as f32 / 255.0 * color.a * 255.0).round() as u8;
        rgba.extend_from_slice(&[r, g, b, a]);
    }
    // 位置：字形的原点在设备像素里，再加遮罩自己的偏移。
    let left = ((x * scale).round() as i32 + mask.x) as f32 / scale;
    let top = ((baseline * scale).round() as i32 + mask.y) as f32 / scale;
    frame.pixels((left, top), mask.width, mask.height, &rgba, clip);
}
