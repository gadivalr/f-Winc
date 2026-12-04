//! 公式字体的文件：读 OpenType MATH 表的常数、纵向变体和字形轮廓。
//!
//! MATH 表里的值都是字体单位，这里统一换算成 em（除以 `units_per_em`）；轮廓的坐标同样
//! 换算成 em，并把 y 取负（字体 y 向上，屏幕 y 向下）。文件按路径记住，排版一条公式要取
//! 很多回字形，不能每回都重读一遍。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use cpui_render::FontSpec;
#[cfg(not(target_os = "linux"))]
use fontdb::{Database, Family, Query, Source};
use ttf_parser::math::MathValue;
use ttf_parser::{Face, GlyphId, OutlineBuilder};
use zeno::Command;

/// 一份字体里的数学参数，单位都是 em。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MathParams {
    /// 数学轴（分数线、减号）在基线上方的高度。
    /// （排版的数学轴还是取字号的 0.25，先用不上；先记下。）
    #[allow(dead_code)]
    pub axis_height: Option<f32>,
    /// 分数线的粗细。
    pub fraction_rule_thickness: Option<f32>,
    /// 根号上横线的粗细。
    pub radical_rule_thickness: Option<f32>,
    /// `\bar` 上划线的粗细。
    pub overbar_rule_thickness: Option<f32>,
    /// `\underline` 下划线的粗细。
    pub underbar_rule_thickness: Option<f32>,
    /// 上限（`\sum` 上面的式子）与运算符之间至少留的空。
    pub upper_limit_gap_min: Option<f32>,
    /// 下限与运算符之间至少留的空。
    pub lower_limit_gap_min: Option<f32>,
    /// display 样式的大运算符至少多高。
    pub display_operator_min_height: Option<f32>,
    /// 上下标之后留的空（`SpaceAfterScript`）。
    pub space_after_script: Option<f32>,
}

/// 一个纵向变体（MATH 的 `MathVariants`）。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Variant {
    /// 字形编号。
    /// （画字形变体时用它取轮廓；这里只量高度、排好顺序。）
    #[allow(dead_code)]
    pub gid: u16,
    /// 墨迹的高度（em）。
    pub height: f32,
    /// 前进宽度（em）。
    /// （画字形变体时用它摆位置；这里只量高度、排好顺序。）
    #[allow(dead_code)]
    pub advance: f32,
}

/// 一份有 MATH 表的字体。
pub(crate) struct MathFont {
    /// 字体文件。
    pub path: PathBuf,
    /// MATH 表里的参数。
    pub params: MathParams,
    /// `post` 表里的下划线粗细（em）。
    pub underline_thickness: Option<f32>,
}

/// 按路径记一份字体。
type FontCache = HashMap<PathBuf, Option<Arc<MathFont>>>;
/// 按路径记一个文件的内容。
type DataCache = HashMap<PathBuf, Option<Arc<Vec<u8>>>>;
/// 按（文件，字形编号）记一份轮廓。
type OutlineCache = HashMap<(PathBuf, u16), Option<Arc<[Command]>>>;

/// 已经打开过的字体，按文件路径记住（读不出字体的也记住，免得每回排版都重读一遍）。
static CACHE: OnceLock<Mutex<FontCache>> = OnceLock::new();

/// 已经读进内存的字体文件，按路径记住：量变体高度、取轮廓都开着 `Face` 干活。
static DATA: OnceLock<Mutex<DataCache>> = OnceLock::new();

/// 已经换算好的轮廓，按（文件，字形编号）记住：一条公式里同一个字形会取很多回。
static OUTLINES: OnceLock<Mutex<OutlineCache>> = OnceLock::new();

/// 量过的笔画粗细，按（文件，字形编号）记住：量一次要涂一遍轮廓，排版时只量一次。
type StemCache = HashMap<(PathBuf, u16), Option<f32>>;

/// 量过的笔画粗细，按（文件，字形编号）记住：量一次要涂一遍轮廓，排版时只量一次。
static STEMS: OnceLock<Mutex<StemCache>> = OnceLock::new();

/// 量笔画粗细时一个 em 折算多少像素：够细（不到 0,005 em 的误差）又不至于太大。
const STEM_PX_PER_EM: f32 = 256.0;

/// 已经按家族名查到（或没查到）的字体文件。
static RESOLVED: OnceLock<Mutex<HashMap<Box<str>, Option<PathBuf>>>> = OnceLock::new();

impl MathFont {
    /// 按名字或路径找字体：名字通过系统字体查询按家族名解析，路径直接读文件。
    ///
    /// 内嵌的字体字节和系统挑的通用字体没有文件可读，返回 `None`。文件里没有 MATH 表也
    /// 能打开：参数都为 `None`，`post` 的下划线粗细和字形轮廓仍然可读（横线粗细、高括号
    /// 描边的后备都用到它们）。
    pub(crate) fn open(spec: &FontSpec) -> Option<Arc<Self>> {
        let path = match spec {
            FontSpec::Path(path) => Some(path.clone()),
            FontSpec::Name(name) => Self::by_name(name),
            // 内嵌的字体没有文件可读；系统挑的通用字体查不到文件。
            _ => None,
        }?;
        Self::cached(path)
    }

    /// 这个字体的字形 `c` 的纵向变体，按高度从小到大。
    ///
    /// MATH 表里只记了每个变体的前进宽度，高度得拿轮廓的墨迹量出来。
    /// （大运算符换字体变体的那一步才用；先备好接口。）
    #[allow(dead_code)]
    pub(crate) fn variants(&self, c: char) -> Vec<Variant> {
        let mut variants = Vec::new();
        with_face(&self.path, |face| {
            let gid = face.glyph_index(c)?;
            let construction = face
                .tables()
                .math?
                .variants?
                .vertical_constructions
                .get(gid)?;
            let upem = f32::from(face.units_per_em());
            for v in construction.variants {
                let height = face
                    .glyph_bounding_box(v.variant_glyph)
                    .map_or(0.0, |r| f32::from(r.y_max - r.y_min) / upem);
                variants.push(Variant {
                    gid: v.variant_glyph.0,
                    height,
                    advance: f32::from(v.advance_measurement) / upem,
                });
            }
            Some(())
        });
        variants.sort_by(|a, b| a.height.total_cmp(&b.height));
        variants
    }

    /// 字形 `gid` 的轮廓，单位 em，原点在基线左侧，y 向下（与屏幕一致）。
    pub(crate) fn outline(&self, gid: u16) -> Option<Arc<[Command]>> {
        let cache = OUTLINES.get_or_init(|| Mutex::new(HashMap::new()));
        let mut cache = cache.lock().unwrap();
        let key = (self.path.clone(), gid);
        if let Some(hit) = cache.get(&key) {
            return hit.clone();
        }
        let outline = with_face(&self.path, |face| {
            let mut builder = Builder {
                upem: f32::from(face.units_per_em()),
                commands: Vec::new(),
            };
            face.outline_glyph(GlyphId(gid), &mut builder)?;
            Some(Arc::from(builder.commands.into_boxed_slice()))
        });
        cache.insert(key, outline.clone());
        outline
    }

    /// 字形 `gid` 的墨迹范围（em），原点同上。
    pub(crate) fn ink(&self, gid: u16) -> Option<(f32, f32, f32, f32)> {
        with_face(&self.path, |face| {
            let r = face.glyph_bounding_box(GlyphId(gid))?;
            let upem = f32::from(face.units_per_em());
            Some((
                f32::from(r.x_min) / upem,
                f32::from(-r.y_max) / upem,
                (f32::from(r.x_max) - f32::from(r.x_min)) / upem,
                (f32::from(r.y_max) - f32::from(r.y_min)) / upem,
            ))
        })
    }

    /// 字形 `c` 的编号。
    pub(crate) fn glyph_id(&self, c: char) -> Option<u16> {
        with_face(&self.path, |face| Some(face.glyph_index(c)?.0))
    }

    /// 这份字体有没有 MATH 表里的参数（没有的话只能当普通字体用）。
    pub(crate) fn has_math(&self) -> bool {
        let p = &self.params;
        p.axis_height.is_some()
            || p.fraction_rule_thickness.is_some()
            || p.radical_rule_thickness.is_some()
            || p.overbar_rule_thickness.is_some()
            || p.underbar_rule_thickness.is_some()
            || p.upper_limit_gap_min.is_some()
            || p.lower_limit_gap_min.is_some()
            || p.display_operator_min_height.is_some()
            || p.space_after_script.is_some()
    }

    /// 字形 `gid` 的前进宽度（em）。
    pub(crate) fn advance(&self, gid: u16) -> Option<f32> {
        with_face(&self.path, |face| {
            let upem = f32::from(face.units_per_em());
            Some(f32::from(face.glyph_hor_advance(GlyphId(gid))?) / upem)
        })
    }

    /// 字形 `gid` 的斜体校正（em）：MATH 表里记的上标往外挪的距离。
    pub(crate) fn italic_correction(&self, gid: u16) -> Option<f32> {
        with_face(&self.path, |face| {
            let math = face.tables().math?;
            let values = math.glyph_info?.italic_corrections?;
            let upem = f32::from(face.units_per_em());
            Some(f32::from(values.get(GlyphId(gid))?.value) / upem)
        })
    }

    /// 字形 `gid` 右上角的 kern（em），a la altura `height`（em）。
    ///
    /// La tabla MATH da el kern por tramos de altura: se usa el del tramo que contiene la
    /// altura dada.
    pub(crate) fn kern_top_right(&self, gid: u16, height: f32) -> Option<f32> {
        self.kern(gid, height, true)
    }

    /// 字形 `gid` 右下角的 kern（em），a la altura `height`（em）。
    pub(crate) fn kern_bottom_right(&self, gid: u16, height: f32) -> Option<f32> {
        self.kern(gid, height, false)
    }

    /// El kern del lado indicado (em).
    fn kern(&self, gid: u16, height: f32, top: bool) -> Option<f32> {
        with_face(&self.path, |face| {
            let math = face.tables().math?;
            let infos = math.glyph_info?.kern_infos?;
            let info = infos.get(GlyphId(gid))?;
            let kern = if top {
                info.top_right?
            } else {
                info.bottom_right?
            };
            let upem = f32::from(face.units_per_em());
            let height = height * upem;
            // El kern se aplica por tramos: el último whose height is not greater than the
            // given one.
            let mut index = 0;
            for i in 0..kern.count() {
                if f32::from(kern.height(i)?.value) <= height {
                    index = i;
                }
            }
            Some(f32::from(kern.kern(index)?.value) / upem)
        })
    }

    /// 字形 `gid` 的墨迹在纵向区间 `top`..`bottom`（em）里的最右边缘（em）。
    ///
    /// Las curvas se aplanan en varios pasos para no perder el punto más a la derecha.
    pub(crate) fn ink_right_in_band(&self, gid: u16, top: f32, bottom: f32) -> Option<f32> {
        let outline = self.outline(gid)?;
        let (top, bottom) = if top <= bottom {
            (top, bottom)
        } else {
            (bottom, top)
        };
        let mut right: Option<f32> = None;
        let mut consider = |x: f32, y: f32| {
            if (top..=bottom).contains(&y) {
                right = Some(right.map_or(x, |r: f32| r.max(x)));
            }
        };
        let mut current = zeno::Point::new(0.0, 0.0);
        for command in outline.iter() {
            match command {
                zeno::Command::MoveTo(p) => {
                    consider(p.x, p.y);
                    current = *p;
                }
                zeno::Command::LineTo(p) => {
                    consider(p.x, p.y);
                    current = *p;
                }
                zeno::Command::QuadTo(a, b) => {
                    for (x, y) in quad(current, *a, *b, 8) {
                        consider(x, y);
                    }
                    current = *b;
                }
                zeno::Command::CurveTo(a, b, c) => {
                    for (x, y) in cubic(current, *a, *b, *c, 12) {
                        consider(x, y);
                    }
                    current = *c;
                }
                zeno::Command::Close => {}
            }
        }
        right
    }

    /// 字形 `gid` 的竖笔画粗细（em）：每行墨迹最长连续段的中位数。
    ///
    /// 量的是笔画本身的粗细，不是字的外框宽度：手写体（Patrick Hand）和带弯钩的
    /// 「l」外框宽到 0,23 em，拿外框当线宽，画出来的括号和竖线就粗得离谱。
    /// 逐行取最长的一段再取中位数：衬线只占上下几行，带弯钩的部分也只占一段，
    /// 中位数仍是笔画本身的粗细。
    pub(crate) fn stem_thickness(&self, gid: u16) -> Option<f32> {
        let cache = STEMS.get_or_init(|| Mutex::new(HashMap::new()));
        let key = (self.path.clone(), gid);
        let mut cache = cache.lock().unwrap();
        if let Some(hit) = cache.get(&key) {
            return *hit;
        }
        let measured = self.measure_stem(gid);
        cache.insert(key, measured);
        measured
    }

    /// 把字形涂成遮罩，量每一行墨迹最长的一段，取中位数（em）。
    fn measure_stem(&self, gid: u16) -> Option<f32> {
        let outline = self.outline(gid)?;
        // 轮廓以 em 为单位，放大到固定的分辨率再涂。
        let scaled: Vec<Command> = outline
            .iter()
            .map(|command| crate::glyph::scale_command(command, STEM_PX_PER_EM))
            .collect();
        let mut mask = zeno::Mask::new(scaled.as_slice());
        mask.style(zeno::Fill::NonZero);
        let (coverage, placement) = mask.render();
        if placement.width == 0 || placement.height == 0 {
            return None;
        }
        let width = placement.width as usize;
        let mut runs: Vec<f32> = Vec::new();
        for y in 0..placement.height as usize {
            let row = &coverage[y * width..(y + 1) * width];
            let mut longest = 0usize;
            let mut current = 0usize;
            for &c in row {
                if c > 127 {
                    current += 1;
                    longest = longest.max(current);
                } else {
                    current = 0;
                }
            }
            if longest > 0 {
                runs.push(longest as f32 / STEM_PX_PER_EM);
            }
        }
        if runs.is_empty() {
            return None;
        }
        runs.sort_by(f32::total_cmp);
        Some(runs[runs.len() / 2])
    }

    /// 按家族名在系统字体里找文件，查到或没查到的结果都记住。
    fn by_name(name: &str) -> Option<PathBuf> {
        let resolved = RESOLVED.get_or_init(|| Mutex::new(HashMap::new()));
        let mut resolved = resolved.lock().unwrap();
        if let Some(hit) = resolved.get(name) {
            return hit.clone();
        }
        let path = Self::query(name);
        resolved.insert(name.into(), path.clone());
        path
    }

    /// Linux 上按家族名查询 Fontconfig 的缓存；首条公式不能在绘制线程上扫描所有字体。
    #[cfg(target_os = "linux")]
    fn query(name: &str) -> Option<PathBuf> {
        let fc = fontconfig::Fontconfig::new()?;
        let mut pattern = fontconfig::Pattern::new(&fc).ok()?;
        let family = std::ffi::CString::new(name).ok()?;
        pattern.add_string(fontconfig::FC_FAMILY, &family).ok()?;
        let matched = pattern.font_match().ok()?;
        // Fontconfig 对不存在的家族也会给出通用后备；这里必须保留「没找到」，
        // 让数学字体的后备列表继续尝试，而不是把无关字体当成配置的字体。
        // 比较家族名，而不是带有 Regular / Bold 的完整字体名。
        if !matched
            .get_string(fontconfig::FC_FAMILY)
            .ok()?
            .eq_ignore_ascii_case(name)
        {
            return None;
        }
        Some(PathBuf::from(matched.filename().ok()?))
    }

    /// 其余平台按家族名查 fontdb，返回字体文件的路径。
    #[cfg(not(target_os = "linux"))]
    fn query(name: &str) -> Option<PathBuf> {
        static DATABASE: OnceLock<Database> = OnceLock::new();
        let db = DATABASE.get_or_init(|| {
            let mut db = Database::new();
            db.load_system_fonts();
            db
        });
        let id = db.query(&Query {
            families: &[Family::Name(name)],
            ..Query::default()
        })?;
        match &db.face(id)?.source {
            Source::File(path) | Source::SharedFile(path, _) => Some(path.clone()),
            Source::Binary(_) => None,
        }
    }

    /// 打开过的字体从缓存里取，没有才读文件。
    fn cached(path: PathBuf) -> Option<Arc<Self>> {
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let mut cache = cache.lock().unwrap();
        if let Some(hit) = cache.get(&path) {
            return hit.clone();
        }
        let font = Self::read(&path);
        cache.insert(path, font.clone());
        font
    }

    /// 读字体文件，取出 MATH 表的参数和 `post` 的下划线粗细。
    fn read(path: &Path) -> Option<Arc<Self>> {
        let data = data(path)?;
        let face = Face::parse(&data, 0).ok()?;
        let upem = f32::from(face.units_per_em());
        // MATH 表里没有的常数 ttf-parser 记 0，0 当作没有（没有哪份字体的线粗真是 0）。
        let params = face
            .tables()
            .math
            .and_then(|math| math.constants)
            .map(|constants| MathParams {
                axis_height: value(constants.axis_height(), upem),
                fraction_rule_thickness: value(constants.fraction_rule_thickness(), upem),
                radical_rule_thickness: value(constants.radical_rule_thickness(), upem),
                overbar_rule_thickness: value(constants.overbar_rule_thickness(), upem),
                underbar_rule_thickness: value(constants.underbar_rule_thickness(), upem),
                upper_limit_gap_min: value(constants.upper_limit_gap_min(), upem),
                lower_limit_gap_min: value(constants.lower_limit_gap_min(), upem),
                display_operator_min_height: {
                    let height = f32::from(constants.display_operator_min_height());
                    (height > 0.0).then(|| height / upem)
                },
                space_after_script: value(constants.space_after_script(), upem),
            })
            .unwrap_or_default();
        let underline_thickness = face
            .tables()
            .post
            .map(|post| post.underline_metrics.thickness)
            .filter(|thickness| *thickness > 0)
            .map(|thickness| f32::from(thickness) / upem);
        Some(Arc::new(Self {
            path: path.to_owned(),
            params,
            underline_thickness,
        }))
    }
}

/// 二次贝塞尔曲线 `p0`→`p2`（控制点 `p1`）上的点。
fn quad(p0: zeno::Point, p1: zeno::Point, p2: zeno::Point, steps: u32) -> Vec<(f32, f32)> {
    (1..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            (
                u * u * p0.x + 2.0 * u * t * p1.x + t * t * p2.x,
                u * u * p0.y + 2.0 * u * t * p1.y + t * t * p2.y,
            )
        })
        .collect()
}

/// 三次贝塞尔曲线 `p0`→`p3`（控制点 `p1`、`p2`）上的点。
fn cubic(
    p0: zeno::Point,
    p1: zeno::Point,
    p2: zeno::Point,
    p3: zeno::Point,
    steps: u32,
) -> Vec<(f32, f32)> {
    (1..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            (
                u * u * u * p0.x
                    + 3.0 * u * u * t * p1.x
                    + 3.0 * u * t * t * p2.x
                    + t * t * t * p3.x,
                u * u * u * p0.y
                    + 3.0 * u * u * t * p1.y
                    + 3.0 * u * t * t * p2.y
                    + t * t * t * p3.y,
            )
        })
        .collect()
}

/// 一个 MATH 常数换算成 em；0 表示表里没有这个值。
fn value(record: MathValue, upem: f32) -> Option<f32> {
    (record.value != 0).then(|| f32::from(record.value) / upem)
}

/// 读字体文件：读过的留在内存里，读不出或不是字体的也记住，免得每回重读。
fn data(path: &Path) -> Option<Arc<Vec<u8>>> {
    let cache = DATA.get_or_init(|| Mutex::new(HashMap::new()));
    let mut cache = cache.lock().unwrap();
    if let Some(hit) = cache.get(path) {
        return hit.clone();
    }
    let data = std::fs::read(path).ok().map(Arc::new);
    cache.insert(path.to_owned(), data.clone());
    data
}

/// 打开字体文件跑一遍 `f`：`Face` 借着文件数据，只能在函数里用完。
fn with_face<T>(path: &Path, f: impl FnOnce(&Face) -> Option<T>) -> Option<T> {
    let data = data(path)?;
    let face = Face::parse(&data, 0).ok()?;
    f(&face)
}

/// 把 ttf-parser 的轮廓命令换成 zeno 的：坐标换算成 em，y 向下。
struct Builder {
    /// 每个字体单位是多少 em 的倒数（`units_per_em`）。
    upem: f32,
    /// 收集到的轮廓命令。
    commands: Vec<Command>,
}

/// 字体坐标换算成 em、y 向下的一个点。
fn at(x: f32, y: f32, upem: f32) -> zeno::Point {
    zeno::Point::new(x / upem, -y / upem)
}

impl OutlineBuilder for Builder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.commands.push(Command::MoveTo(at(x, y, self.upem)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.commands.push(Command::LineTo(at(x, y, self.upem)));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.commands
            .push(Command::QuadTo(at(x1, y1, self.upem), at(x, y, self.upem)));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.commands.push(Command::CurveTo(
            at(x1, y1, self.upem),
            at(x2, y2, self.upem),
            at(x, y, self.upem),
        ));
    }

    fn close(&mut self) {
        self.commands.push(Command::Close);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_render::GenericFamily;

    /// 这台机器上的两份数学字体（有 MATH 表）；没有时测试跳过。
    const NOTO: &str = "/usr/share/fonts/noto/NotoSansMath-Regular.ttf";
    const DEJAVU: &str = "/usr/share/fonts/TTF/DejaVuMathTeXGyre.ttf";

    fn open(path: &str) -> Option<Arc<MathFont>> {
        MathFont::open(&FontSpec::Path(path.into()))
    }

    /// MATH 表的常数按 em 读出来：Noto Sans Math 的分数线粗细是 71/1000 em。
    #[test]
    fn math_constants_come_out_in_em() {
        let Some(font) = open(NOTO) else { return };
        let thickness = font
            .params
            .fraction_rule_thickness
            .expect("Noto Sans Math 有 FractionRuleThickness");
        assert!(
            (thickness - 0.071).abs() < 0.002,
            "分数线粗细 {thickness} 应为 0.071 em"
        );
        assert!(
            font.params.axis_height.is_some_and(|a| a > 0.2 && a < 0.4),
            "数学轴应在 0.2–0.4 em：{:?}",
            font.params.axis_height
        );
    }

    /// 没有文件路径可查的字体打开成 `None`；不是字体的文件也是。
    #[test]
    fn unresolvable_specs_and_broken_files_open_to_nothing() {
        assert!(MathFont::open(&FontSpec::Generic(GenericFamily::SansSerif)).is_none());
        assert!(open("/no/such/font.ttf").is_none());
        assert!(open(NOTO).is_some());
    }

    /// `∫` 的纵向变体按高度从小到大，最大的明显比基础字形高。
    #[test]
    fn integral_variants_are_sorted_by_height() {
        let Some(font) = open(NOTO) else { return };
        let variants = font.variants('∫');
        assert!(variants.len() >= 2, "∫ 应有纵向变体：{:?}", variants);
        assert!(
            variants.windows(2).all(|w| w[0].height <= w[1].height),
            "变体应按高度从小到大：{:?}",
            variants
        );
        assert!(
            variants.last().unwrap().height > variants[0].height * 1.5,
            "最大的变体应明显更高：{:?}",
            variants
        );
        // 前进宽度是表里的值（em），都为正。
        assert!(variants.iter().all(|v| v.advance > 0.0));
        // 另一份有 MATH 表的字体同样有变体。
        if let Some(font) = open(DEJAVU) {
            assert!(!font.variants('∫').is_empty(), "DejaVu Math 的 ∫ 应有变体");
        }
    }

    /// 轮廓是 em 坐标、y 向下：`l` 的墨迹从基线往上，包围盒和轮廓的端点一致。
    #[test]
    fn outlines_are_in_em_with_y_down() {
        let Some(font) = open(NOTO) else { return };
        let gid = font.glyph_id('l').expect("l 有字形");
        let (x, y, w, h) = font.ink(gid).expect("l 有轮廓");
        assert!(y <= 0.0 && h > 0.0, "l 的墨迹应从基线向上：y {y} 高 {h}");
        assert!(w > 0.0 && w < 0.5, "l 的宽度应在 0–0.5 em：{w}");
        let outline = font.outline(gid).expect("l 有轮廓命令");
        assert!(matches!(outline.first(), Some(Command::MoveTo(_))));
        // 曲线的控制点能伸到墨迹外一点，包围盒的容差放宽。
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let mut grow = |p: zeno::Point| {
            (x0, y0) = (x0.min(p.x), y0.min(p.y));
            (x1, y1) = (x1.max(p.x), y1.max(p.y));
        };
        for command in outline.iter() {
            match command {
                Command::MoveTo(p) | Command::LineTo(p) => grow(*p),
                Command::QuadTo(a, b) => {
                    grow(*a);
                    grow(*b);
                }
                Command::CurveTo(a, b, c) => {
                    grow(*a);
                    grow(*b);
                    grow(*c);
                }
                Command::Close => {}
            }
        }
        assert!(
            (x0 - x).abs() < 0.01 && (y0 - y).abs() < 0.01,
            "轮廓包围盒 ({x0}, {y0}) 应与墨迹 ({x}, {y}) 一致"
        );
        assert!(
            (x1 - x0 - w).abs() < 0.01 && (y1 - y0 - h).abs() < 0.01,
            "轮廓包围盒 {}×{} 应与墨迹 {w}×{h} 一致",
            x1 - x0,
            y1 - y0
        );
    }

    /// 量同一个字形两回得到同一份轮廓（缓存生效，不会重读文件）。
    #[test]
    fn outlines_are_cached_by_glyph() {
        let Some(font) = open(NOTO) else { return };
        let gid = font.glyph_id('∫').expect("∫ 有字形");
        let first = font.outline(gid).expect("∫ 有轮廓");
        let second = font.outline(gid).expect("∫ 有轮廓");
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_family_lookup_preserves_the_selected_font_and_cache() {
        let fc = fontconfig::Fontconfig::new().expect("Fontconfig 应可初始化");
        let mut pattern = fontconfig::Pattern::new(&fc).unwrap();
        pattern
            .add_string(fontconfig::FC_FAMILY, c"sans-serif")
            .unwrap();
        let selected = pattern.font_match().expect("系统应有 sans-serif 字体");
        let spec = FontSpec::Name(
            selected
                .get_string(fontconfig::FC_FAMILY)
                .unwrap()
                .to_owned(),
        );
        let first = MathFont::open(&spec).expect("选中的字体应能读出轮廓和参数");
        let second = MathFont::open(&spec).expect("再次读取应命中缓存");
        assert_eq!(first.path, PathBuf::from(selected.filename().unwrap()));
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_math_family_lookup_does_not_compare_the_full_style_name() {
        let fc = fontconfig::Fontconfig::new().expect("Fontconfig 应可初始化");
        for name in ["Patrick Hand", "Noto Sans Math", "STIX Two Math"] {
            let mut pattern = fontconfig::Pattern::new(&fc).unwrap();
            let family = std::ffi::CString::new(name).unwrap();
            pattern.add_string(fontconfig::FC_FAMILY, &family).unwrap();
            let matched = pattern.font_match().unwrap();
            if !matched
                .get_string(fontconfig::FC_FAMILY)
                .unwrap()
                .eq_ignore_ascii_case(name)
            {
                continue;
            }
            assert_eq!(
                MathFont::query(name),
                Some(PathBuf::from(matched.filename().unwrap())),
                "{name} 应按家族名解析，不受 Regular 等后缀影响"
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_missing_family_does_not_silently_use_an_unrelated_font() {
        assert!(MathFont::query("Winc Missing Math Family 64937").is_none());
        assert!(MathFont::query("invalid\0family").is_none());
    }
}
