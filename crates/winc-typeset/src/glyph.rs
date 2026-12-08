//! 把字体里的一个字形画成像素遮罩。
//!
//! 公式里的大运算符用字体自带的变体时（表的 MATH），变体是另一个字形编号，字符里没有它：
//! 屏幕上按它的轮廓涂色，导出的 PDF 里按字形编号画（同一个字形，两边一样）。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use cpui_render::FontSpec;
use zeno::Command;

/// 一张字形的遮罩：每个像素的覆盖度。
///
/// 位置是相对字形的原点（基线的左端），单位是设备像素。
pub struct GlyphMask {
    /// 遮罩左上角的横向偏移（设备像素）。
    pub x: i32,
    /// 遮罩左上角的纵向偏移（设备像素）。
    pub y: i32,
    /// 宽（设备像素）。
    pub width: u32,
    /// 高（设备像素）。
    pub height: u32,
    /// 覆盖度：一个字节一个像素，0 是空白，255 是全满。
    pub coverage: Vec<u8>,
}

/// 缓存里的一项：字体文件、字形编号、字号、缩放和画好的遮罩。
type MaskEntry = (PathBuf, u16, u32, u32, Arc<GlyphMask>);

/// 缓存的遮罩：同一个字形、同样的字号和缩放，只画一次。
fn cache() -> &'static Mutex<Vec<MaskEntry>> {
    static CACHE: OnceLock<Mutex<Vec<MaskEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Vec::new()))
}

/// 缓存里最多留多少张遮罩；超出时丢掉最旧的。
const CACHE_LIMIT: usize = 64;

/// 把字体文件 `path` 里的字形 `gid` 画成遮罩：字号 `size`（逻辑像素），缩放 `scale`。
///
/// 字体读不了、字形没有轮廓或太小（画不出一个像素）时返回 `None`。
pub fn glyph_mask(path: &Path, gid: u16, size: f32, scale: f32) -> Option<Arc<GlyphMask>> {
    let size = size.max(0.0);
    let scale = scale.max(1e-3);
    if size <= 0.0 {
        return None;
    }
    let key = (path.to_path_buf(), gid, size.to_bits(), scale.to_bits());
    if let Some(found) = cache().lock().ok().and_then(|cache| {
        cache
            .iter()
            .find(|entry| {
                entry.0 == key.0 && entry.1 == key.1 && entry.2 == key.2 && entry.3 == key.3
            })
            .map(|entry| entry.4.clone())
    }) {
        return Some(found);
    }
    let mask = draw(path, gid, size, scale)?;
    if let Ok(mut cache) = cache().lock() {
        cache.push((key.0, key.1, key.2, key.3, mask.clone()));
        // 太多时丢掉最旧的：留下的都是刚用过的。
        if cache.len() > CACHE_LIMIT {
            let extra = cache.len() - CACHE_LIMIT;
            cache.drain(0..extra);
        }
    }
    Some(mask)
}

/// 读字体的轮廓并涂成遮罩。
fn draw(path: &Path, gid: u16, size: f32, scale: f32) -> Option<Arc<GlyphMask>> {
    let font = crate::math::font::MathFont::open(&FontSpec::Path(path.to_path_buf()))?;
    let outline = font.outline(gid)?;
    // 每个 em 有多少个设备像素。
    let px = size * scale;
    if px <= 0.0 {
        return None;
    }
    // 轮廓以 em 为单位（y 向下），这里换成设备像素。
    let scaled: Vec<Command> = outline
        .iter()
        .map(|command| scale_command(command, px))
        .collect();
    let mut mask = zeno::Mask::new(scaled.as_slice());
    mask.style(zeno::Fill::NonZero);
    let (coverage, placement) = mask.render();
    if placement.width == 0 || placement.height == 0 {
        return None;
    }
    Some(Arc::new(GlyphMask {
        x: placement.left,
        y: placement.top,
        width: placement.width,
        height: placement.height,
        coverage,
    }))
}

/// 把轮廓里的一个命令放大 `px` 倍（每个 em 的设备像素数）。
pub(crate) fn scale_command(command: &Command, px: f32) -> Command {
    let point = |p: &zeno::Point| zeno::Point::new(p.x * px, p.y * px);
    match command {
        Command::MoveTo(p) => Command::MoveTo(point(p)),
        Command::LineTo(p) => Command::LineTo(point(p)),
        Command::QuadTo(a, b) => Command::QuadTo(point(a), point(b)),
        Command::CurveTo(a, b, c) => Command::CurveTo(point(a), point(b), point(c)),
        Command::Close => Command::Close,
    }
}
