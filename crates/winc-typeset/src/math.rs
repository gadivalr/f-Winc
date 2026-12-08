//! 公式的排版：把 [`math::parse`] 解析出的树排成一块（宽、基线上方的高、下方的深和要画的
//! 项）。
//!
//! 按 TeX 的排版规则简化：符号按类别（普通、运算、关系……）在中间留不同宽的空，上下标、
//! 分式按「数学轴」（减号的高度）定位置，括号、根号按内容的墨迹高度变高。字用应用配置的数学字体，
//! 单个字母换成 Unicode 数学斜体字母。
//!
//! 坐标和尺寸都是逻辑像素。

use std::sync::Arc;

use cpui_render::{Color, FontKind, FontSpec, Rect, Stroke};
use winc_preview::markdown::math::{self, Accent, Arrow, Class, Dim, Font, Grid, Node, Unit};

use super::{Cx, Item};

pub(crate) mod font;
mod support;

use font::{MathFont, MathParams};
pub(crate) use support::polyline;
use support::{
    arrow_strokes, drawn_delimiter, drawn_integral, italic_letter, letter, named_color,
    single_glyph, snap_v, spacing,
};

/// 括号用放大的字绘制时的最大放大倍数（无量纲，相对于字的自然高度）；更高的括号画出来。
const GLYPH_STRETCH: f32 = 2.2;

/// 横线粗细的最后后备（em 的比例）：字体文件读不出、也没有别的可量时的值，
/// 接近常见数学字体 MATH 表里的 `FractionRuleThickness`。
const RULE_FALLBACK: f32 = 0.04;

/// 量减号墨迹用的字号（逻辑像素）：量出来的高度除以它就是 em。
const MEASURE_SIZE: f32 = 100.0;

/// 上下标叠在一起时（`x_i^j`）两者之间至少留的空（em 的比例）：MATH 表里没有可用的
/// 间距时的后备值。TeX 用四倍线粗（0.04 × 4）；这里直接用比例，改线粗不再牵动间距。
const LIMIT_GAP_MIN: f32 = 0.16;

/// 后备的数学字体（按家族名在系统里找），按顺序试：配置的字体没有 MATH 表时，大运算符的
/// 纵向变体和 MATH 常数都从这些字体里取。
///
/// 改成别的字体名就行（比如 ["STIX Two Math"]）。
const FALLBACK_FONTS: [&str; 2] = ["Noto Sans Math", "STIX Two Math"];

/// `\partial`（∂）用的字体（按家族名在系统里找）：XITS Math 的 ∂ 画得比 Noto Sans Math
/// 好，所以这一个符号从它那里取，别的符号还是用配置的字体。
///
/// 改成别的字体名就行（比如 "STIX Two Math"）；找不到就用配置的字体画。
pub(crate) const PARTIAL_FONT: &str = "XITS Math";

/// display 样式的大运算符至少多高（em）：MATH 表里没有这个常数时用 OpenType 的默认值。
const DISPLAY_OPERATOR_MIN_HEIGHT: f32 = 1.2;

/// 没有字体变体时的积分号多高（em 的比例）：display 用 2.5、行内用 1.25，
/// 和以前放大字号时的大小一样。
const INTEGRAL_HEIGHT_DISPLAY: f32 = 2.5;
const INTEGRAL_HEIGHT_TEXT: f32 = 1.25;

/// 上下标与运算符的墨迹之间的余量（em 的比例）：字体没有 kerns 时用这个，
/// 把上下标贴在墨迹的边上。
const SCRIPT_MARGIN: f32 = 0.04;

/// 上下标之后留的空（em 的比例）：字体没有 `SpaceAfterScript` 时的后备值。
const SPACE_AFTER_SCRIPT: f32 = 0.04;

/// 排好的一块公式：项的坐标以左端、基线为原点（y 向下）。
#[derive(Default)]
pub(crate) struct MathBox {
    /// 宽度（逻辑像素）。
    pub(crate) w: f32,
    /// 基线上方多高。
    pub(crate) asc: f32,
    /// 基线下方多深。
    pub(crate) desc: f32,
    /// 要画的项，坐标以左端、基线为原点。
    pub(crate) items: Vec<Item>,
}

/// 公式字号的放大系数（无量纲）：数学字体的字面比界面字体小，放大后小写字母的高度
/// 与正文接近。
const SCALE: f32 = 1.1;

/// 公式里的大小层级（TeX 的 display、text、script、scriptscript）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    Display,
    Text,
    Script,
    Tiny,
}

impl Level {
    fn scale(self) -> f32 {
        match self {
            Level::Display | Level::Text => 1.0,
            Level::Script => 0.7,
            Level::Tiny => 0.5,
        }
    }

    /// 上下标用的层级。
    fn script(self) -> Level {
        match self {
            Level::Display | Level::Text => Level::Script,
            _ => Level::Tiny,
        }
    }

    /// 分子、分母用的层级。
    fn frac(self) -> Level {
        match self {
            Level::Display => Level::Text,
            Level::Text => Level::Script,
            _ => Level::Tiny,
        }
    }
}

/// 排一个节点时继承的条件：大小层级和文字颜色。
#[derive(Clone, Copy)]
struct Env {
    /// 当前的大小层级。
    level: Level,
    /// 当前文字的颜色。
    color: Color,
}

/// 排好的一个节点和它左右两端算作什么类别（定和旁边留多宽）。
struct Laid {
    /// 排好的项与宽高。
    b: MathBox,
    /// 左右两端当作的类别。
    class: Class,
}

impl Laid {
    fn new(b: MathBox, class: Class) -> Laid {
        Laid { b, class }
    }
}

impl MathBox {
    /// 把 `other` 放到 `(x, y)`（它的基线左端），并撑大自己。
    fn put(&mut self, other: MathBox, x: f32, y: f32) {
        self.asc = self.asc.max(other.asc - y);
        self.desc = self.desc.max(other.desc + y);
        self.w = self.w.max(x + other.w);
        self.items
            .extend(other.items.iter().map(|item| item.moved(x, y, 0)));
    }
}

/// 一个上下标在运算符旁边的位置：基线（相对运算符盒子的基线）、纵向范围（逻辑像素，
/// 相对运算符盒子的基线）和是不是上标。
struct LimitSpot {
    /// 上限/下限的基线，相对运算符盒子的基线。
    baseline: f32,
    /// 上限/下限的纵向范围，相对运算符盒子的基线。
    band: (f32, f32),
    /// 是不是上标（上限）。
    upper: bool,
}

impl Cx<'_, '_> {
    /// 排公式 `tex`：正文字号 `size`，`display` 为真时是单独成行的（大运算符更大，上下限放在
    /// 正上下方）。
    pub(crate) fn math(&mut self, tex: &str, size: f32, display: bool, color: Color) -> MathBox {
        let node = math::parse(tex);
        let level = if display { Level::Display } else { Level::Text };
        let mut m = Math {
            cx: self,
            size: size * SCALE,
        };
        m.node(&node, Env { level, color }).b
    }
}

struct Math<'c, 'a, 'f> {
    cx: &'c mut Cx<'a, 'f>,
    /// 正文层级的字号（逻辑像素）。
    size: f32,
}

impl Math<'_, '_, '_> {
    /// 当前层级的字号（逻辑像素）。
    fn size(&self, level: Level) -> f32 {
        self.size * level.scale()
    }

    /// 数学轴（分数线、减号）在基线上方多高（逻辑像素）。
    ///
    /// 取字号（TeX 的 axis height 约 0.25 em）的 0.25 倍。
    fn axis(&self, level: Level) -> f32 {
        self.size(level) * 0.25
    }

    /// 公式字体的文件：按配置的字体组找第一份读得出来的。
    fn font_file(&self) -> Option<Arc<MathFont>> {
        self.cx.math_specs.iter().find_map(MathFont::open)
    }

    /// 带 MATH 表、又能画出轮廓的字体：先看配置的字体组，再看后备的数学字体。
    ///
    /// 后备的字体（Noto Sans Math、STIX Two Math）只在配置的字体没有 MATH 表时用；
    /// 轮廓读不出来（CFF 的字体）的也不算。
    fn math_font(&self) -> Option<Arc<MathFont>> {
        let specs = self.cx.math_specs.iter().cloned().chain(
            FALLBACK_FONTS
                .iter()
                .map(|name| FontSpec::Name((*name).to_owned())),
        );
        specs.into_iter().find_map(|spec| {
            let font = MathFont::open(&spec)?;
            if !font.has_math() {
                return None;
            }
            Some(font)
        })
    }

    /// MATH 表里的一个间距（em）：按字体组找到第一份有这个值的字体。
    fn math_value(&self, param: impl Fn(&MathParams) -> Option<f32>) -> Option<f32> {
        self.cx
            .math_specs
            .iter()
            .find_map(|spec| MathFont::open(spec).and_then(|f| param(&f.params)))
    }

    /// 上下标之后留的空（em）：MATH 表里的 `SpaceAfterScript`。
    fn space_after_script(&self) -> Option<f32> {
        self.math_value(|p| p.space_after_script)
    }

    /// 横线的粗细（em）：MATH 表里 `param` 对应的常数，退到字体里竖笔画的粗细或
    /// `post.underlineThickness`，再退到量出来的减号墨迹粗细，最后是 [`RULE_FALLBACK`]。
    ///
    /// 没有 MATH 表时，`post` 的下划线粗细常常只是占位值（Excalifont 是 0,005 em），
    /// 比字体的笔画细一半以上就是占位，照它画分数线，细得跟头发一样；这时按笔画画。
    fn rule_thickness(&mut self, param: impl Fn(&MathParams) -> Option<f32>) -> f32 {
        for spec in self.cx.math_specs {
            let Some(font) = MathFont::open(spec) else {
                continue;
            };
            if let Some(em) = param(&font.params) {
                return em;
            }
            let stem = font
                .glyph_id('l')
                .and_then(|gid| font.stem_thickness(gid))
                .filter(|em| *em > 0.0);
            if let Some(post) = font.underline_thickness
                && stem.is_none_or(|s| post >= s / 2.0)
            {
                return post;
            }
            if let Some(em) = stem {
                return em;
            }
        }
        // 字体文件读不出来（没有文件、名字查不到）：量屏幕上减号的墨迹，它的竖向
        // 高度就是笔画粗细。
        let font = cpui_render::Font::new(self.cx.math_font, MEASURE_SIZE);
        if let Some((top, bottom)) = self.cx.frame.ink(font, '−') {
            let thickness = (top + bottom) / MEASURE_SIZE;
            if thickness > 0.0 {
                return thickness;
            }
        }
        RULE_FALLBACK
    }

    /// 分数线的粗细（逻辑像素）：字号乘以 [`Math::rule_thickness`] 量出的比例。
    fn fraction_rule(&mut self, level: Level) -> f32 {
        self.rule_thickness(|p| p.fraction_rule_thickness) * self.size(level)
    }

    /// 根号上横线的粗细（逻辑像素）。
    fn radical_rule(&mut self, level: Level) -> f32 {
        self.rule_thickness(|p| p.radical_rule_thickness) * self.size(level)
    }

    /// `\bar` 上划线的粗细（逻辑像素）。
    fn overbar_rule(&mut self, level: Level) -> f32 {
        self.rule_thickness(|p| p.overbar_rule_thickness) * self.size(level)
    }

    /// `\underline` 下划线的粗细（逻辑像素）。
    fn underbar_rule(&mut self, level: Level) -> f32 {
        self.rule_thickness(|p| p.underbar_rule_thickness) * self.size(level)
    }

    /// 没有对应 MATH 常数的线（`\boxed` 的框、帽子和箭头一类的重音）的粗细（逻辑像素）。
    fn generic_rule(&mut self, level: Level) -> f32 {
        self.rule_thickness(|_| None) * self.size(level)
    }

    /// 高括号描边的粗细（逻辑像素）：取字体里竖线的笔画粗细，量「l」（或「|」）的
    /// 笔画粗细，换算到当前字号；读不到字体文件时退到 [`Math::generic_rule`]。
    ///
    /// 量的是笔画本身的粗细，不是字的外框宽度：手写体（Patrick Hand）和带弯钩的
    /// 「l」外框宽到 0,23 em，拿外框当线宽，括号和竖线会粗得离谱。
    fn delimiter_rule(&mut self, level: Level) -> f32 {
        let s = self.size(level);
        self.font_file()
            .and_then(|font| {
                ['l', '|']
                    .iter()
                    .find_map(|&c| {
                        let gid = font.glyph_id(c)?;
                        font.stem_thickness(gid)
                    })
                    .filter(|w| *w > 0.0)
                    .map(|w| w * s)
            })
            .unwrap_or_else(|| self.generic_rule(level))
    }

    /// 上下标叠在一起时（`x_i^j`）中间至少留的空（逻辑像素）：MATH 表的上限、下限间距，
    /// 没有表时取 [`LIMIT_GAP_MIN`]。与线粗解耦：改分数线粗细不牵动这里的间距。
    fn limit_gap(&self, level: Level) -> f32 {
        self.math_value(|p| p.upper_limit_gap_min.or(p.lower_limit_gap_min))
            .unwrap_or(LIMIT_GAP_MIN)
            * self.size(level)
    }

    /// 把纵向的 `[top, top + h]`（逻辑像素）对齐到设备像素网格，高度原样带回：返回
    /// 对齐后的 `(top, h)`。横线落在像素缝里时栅格化会丢掉，盖不满一个设备像素时
    /// 由绘制那边补底。
    fn snap_v(&self, top: f32, h: f32) -> (f32, f32) {
        snap_v(self.cx.frame.scale(), top, h)
    }

    /// `\\[<dimensión>]` 的额外行距换算成逻辑像素：`em`、`ex` 相对当前字号 `s`
    /// （`ex` 取数学字体小写 x 的实际高度），其余是绝对单位（1 px = 1 逻辑像素，
    /// 1 pt = 4/3 px，1 in = 96 px，1 cm = 96/2.54 px，1 mm = 96/25.4 px）。
    fn dim_px(&self, dim: &Dim, s: f32) -> f32 {
        match dim.unit {
            Unit::Em => dim.value * s,
            Unit::Ex => {
                dim.value
                    * self
                        .cx
                        .frame
                        .metrics(cpui_render::Font::new(self.cx.math_font, s))
                        .x_height
            }
            Unit::Px => dim.value,
            Unit::Pt => dim.value * 4.0 / 3.0,
            Unit::Mm => dim.value * 96.0 / 25.4,
            Unit::Cm => dim.value * 96.0 / 2.54,
            Unit::In => dim.value * 96.0,
        }
    }

    /// 排一个节点。
    fn node(&mut self, node: &Node, env: Env) -> Laid {
        match node {
            Node::Sym(text, class, font) => Laid::new(self.glyphs(text, *font, env), *class),
            Node::Row(nodes) => Laid::new(self.hlist(nodes, env, false), Class::Ord),
            Node::Frac(num, den, bar, force) => self.frac(num, den, *bar, *force, env),
            Node::Sqrt(index, body) => self.sqrt(index.as_deref(), body, env),
            Node::Scripts(base, sup, sub) => {
                self.scripts(base, sup.as_deref(), sub.as_deref(), env)
            }
            Node::Op(text, big, _) => self.op(text, *big, env),
            Node::Fenced(left, body, right) => {
                let body = self.node(body, env).b;
                let target = self.fence_height(&body, env.level);
                let left = self.delimiter(left, target, env);
                let right = self.delimiter(right, target, env);
                let mut out = MathBox::default();
                let (lw, bw) = (left.w, body.w);
                out.put(left, 0.0, 0.0);
                out.put(body, lw, 0.0);
                out.put(right, lw + bw, 0.0);
                Laid::new(out, Class::Ord)
            }
            Node::Big(delim, level, class) => {
                let target = self.size(env.level) * [1.2, 1.8, 2.4, 3.0][*level as usize - 1];
                Laid::new(self.delimiter(delim, target, env), *class)
            }
            Node::Accent(accent, body) => self.accent(*accent, body, env),
            Node::Stack(base, over, under) => {
                let base = self.node(base, env).b;
                let s = self.size(env.level);
                Laid::new(
                    self.limits(base, over.as_deref(), under.as_deref(), s * 0.1, env),
                    Class::Ord,
                )
            }
            Node::XArrow(arrow, above, below) => Laid::new(
                self.x_arrow(*arrow, above, below.as_deref(), env),
                Class::Rel,
            ),
            Node::Space(n) => {
                // `\!` 记成 0：往回退一点。
                let mu = if *n == 0 { -3.0 } else { f32::from(*n) };
                let b = MathBox {
                    w: self.size(env.level) * mu / 18.0,
                    ..MathBox::default()
                };
                Laid::new(b, Class::Ord)
            }
            Node::Grid(grid) => Laid::new(self.grid(grid, env), Class::Ord),
            Node::Style(display, body) => {
                let level = match (display, env.level) {
                    (true, _) => Level::Display,
                    (false, Level::Display) => Level::Text,
                    (false, level) => level,
                };
                self.node(body, Env { level, ..env })
            }
            Node::Color(name, body) => {
                let color = named_color(name).unwrap_or(env.color);
                self.node(body, Env { color, ..env })
            }
            Node::Class(class, body) => Laid::new(self.node(body, env).b, *class),
            Node::Boxed(body) => {
                let b = self.node(body, env).b;
                let s = self.size(env.level);
                let (pad, t) = (s * 0.25, self.generic_rule(env.level));
                let (w, top, bottom) = (b.w + pad * 2.0, -(b.asc + pad), b.desc + pad);
                let mut out = MathBox::default();
                out.put(b, pad, 0.0);
                out.items.push(Item::path(
                    vec![
                        Stroke::Line(0.0, top, w, top),
                        Stroke::Line(w, top, w, bottom),
                        Stroke::Line(w, bottom, 0.0, bottom),
                        Stroke::Line(0.0, bottom, 0.0, top),
                    ],
                    t,
                    env.color,
                ));
                out.asc = -top + t;
                out.desc = bottom + t;
                Laid::new(out, Class::Ord)
            }
            Node::Phantom(body) => {
                let mut b = self.node(body, env).b;
                b.items.clear();
                Laid::new(b, Class::Ord)
            }
            Node::Error(text) => {
                let red = Color::hex(if self.cx.dark { 0xff7b72 } else { 0xcf222e });
                let env = Env { color: red, ..env };
                Laid::new(self.glyphs(text, Font::Text, env), Class::Ord)
            }
        }
    }

    /// 一串字：量宽度和墨迹的高低，成一项文字。
    fn glyphs(&mut self, text: &str, font: Font, env: Env) -> MathBox {
        // El `\partial` sale de la fuente de respaldo (see `PARTIAL_FONT`) cuando la fuente
        // elegida no lo tiene.
        if font == Font::Roman
            && text == "∂"
            && !self.has_partial()
            && let Some(b) = self.partial_glyph(env)
        {
            return b;
        }
        let size = self.size(env.level);
        // 手写字体通常没有 Unicode 数学字母区；保留原字符，避免变量回退到界面字体。
        let custom_math = self.cx.math_font != FontKind::Math && font != Font::Text;
        let kind = if font == Font::Text {
            self.cx.prose
        } else if custom_math && font == Font::Mono {
            FontKind::Mono
        } else {
            self.cx.math_font
        };
        let shown: String = text
            .chars()
            .map(|c| if custom_math { c } else { letter(c, font) })
            .collect();
        let mut text_font = cpui_render::Font::new(kind, size);
        if custom_math {
            if matches!(font, Font::Bold | Font::BoldItalic) {
                text_font = text_font.bold();
            }
            if matches!(font, Font::Italic | Font::BoldItalic) {
                text_font = text_font.italic();
            }
        } else if matches!(font, Font::Bold | Font::BoldItalic) && shown == text {
            text_font = text_font.bold();
        }
        let frame = &mut *self.cx.frame;
        let w = frame.measure(text_font, &shown);
        let (mut asc, mut desc) = (0f32, 0f32);
        for c in shown.chars() {
            if let Some((top, bottom)) = frame.ink(text_font, c) {
                asc = asc.max(top);
                desc = desc.max(bottom);
            }
        }
        let item = Item::Text {
            x: 0.0,
            baseline: 0.0,
            text: shown.into(),
            font: text_font,
            color: env.color,
            span: None,
        };
        MathBox {
            w,
            asc,
            desc,
            items: vec![item],
        }
    }

    /// La fuente de fórmulas elegida (la primera de la lista); `None` si no hay ninguna
    /// configurada.
    fn chosen_font(&self) -> Option<Arc<MathFont>> {
        self.cx.math_specs.iter().find_map(MathFont::open)
    }

    /// La fuente elegida tiene el símbolo `∂`.
    fn has_partial(&self) -> bool {
        self.chosen_font()
            .and_then(|font| font.glyph_id('∂'))
            .is_some()
    }

    /// El `\partial`（∂）con la fuente de respaldo: se dibuja con su contorno (como los
    /// operadores grandes), no como texto, para que salga de esa fuente y no de otra.
    ///
    /// La fuente no está (o no tiene el símbolo)时 devuelve `None`: entonces lo dibuja la
    /// fuente de fórmulas, como los demás símbolos.
    fn partial_glyph(&mut self, env: Env) -> Option<MathBox> {
        let font = MathFont::open(&FontSpec::Name(PARTIAL_FONT.to_owned()))?;
        let gid = font.glyph_id('∂')?;
        let size = self.size(env.level);
        let (ix, iy, iw, ih) = font.ink(gid)?;
        let advance = font.advance(gid)?;
        Some(MathBox {
            w: advance * size,
            asc: -iy * size,
            desc: (iy + ih) * size,
            items: vec![Item::Glyph {
                rect: Rect::new(ix * size, iy * size, iw * size, ih * size),
                x: 0.0,
                baseline: 0.0,
                path: font.path.clone(),
                gid,
                size,
                color: env.color,
            }],
        })
    }

    /// 横着排一串，按类别留空（TeX 的规则：关系两边宽、运算两边中、大运算符旁边窄，上下标里
    /// 只留窄的）。
    ///
    /// `lead` 为真时开头当作接在一个普通符号后面（`aligned` 里 `&=` 的 `=` 左边也要留空）。
    fn hlist(&mut self, nodes: &[Node], env: Env, lead: bool) -> MathBox {
        let mut laid: Vec<Laid> = nodes.iter().map(|n| self.node(n, env)).collect();
        // 前面没有东西、跟在运算或括号后面的「+」「−」是正负号，不是二元运算。
        for i in 0..laid.len() {
            if laid[i].class != Class::Bin {
                continue;
            }
            let prev = if i == 0 {
                (!lead).then_some(Class::Bin)
            } else {
                Some(laid[i - 1].class)
            };
            let next = laid.get(i + 1).map(|l| l.class);
            let unary = prev.is_some_and(|p| {
                matches!(
                    p,
                    Class::Bin | Class::Op | Class::Rel | Class::Open | Class::Punct
                )
            });
            if unary || next.is_none_or(|n| matches!(n, Class::Rel | Class::Close | Class::Punct)) {
                laid[i].class = Class::Ord;
            }
        }
        let script = matches!(env.level, Level::Script | Level::Tiny);
        let mu = self.size(env.level) / 18.0;
        let mut out = MathBox::default();
        let mut x = 0.0;
        let mut prev = lead.then_some(Class::Ord);
        for item in laid {
            if let Some(p) = prev {
                x += spacing(p, item.class, script) * mu;
            }
            prev = Some(item.class);
            let w = item.b.w;
            out.put(item.b, x, 0.0);
            x += w;
        }
        out.w = out.w.max(x);
        out
    }

    /// 排分式 `num / den`；`bar` 为假时排成 `\binom` 的无横线形式（两边加圆括号）。
    fn frac(&mut self, num: &Node, den: &Node, bar: bool, force: Option<bool>, env: Env) -> Laid {
        let level = match (force, env.level) {
            (Some(true), _) => Level::Display,
            (Some(false), Level::Display) => Level::Text,
            (_, level) => level,
        };
        let inner = Env {
            level: level.frac(),
            ..env
        };
        let n = self.node(num, inner).b;
        let d = self.node(den, inner).b;
        let (s, t, axis) = (
            self.size(level),
            self.fraction_rule(level),
            self.axis(level),
        );
        let display = level == Level::Display;
        let pad = s * 0.12;
        // 上下留白取自 TeX 的分数参数（单位 em）：display 样式上 0.677、下 0.686，其余样式
        // 上 0.394、下 0.345。
        let w = n.w.max(d.w) + pad * 2.0;
        let (mut u, mut v) = if display {
            (s * 0.677, s * 0.686)
        } else {
            (s * 0.394, s * 0.345)
        };
        if bar {
            let gap = if display { t * 3.0 } else { t };
            u = u.max(axis + t / 2.0 + gap + n.desc);
            v = v.max(d.asc - axis + t / 2.0 + gap);
        } else {
            let clear = if display { t * 7.0 } else { t * 3.0 };
            let gap = (u - n.desc) - (d.asc - v);
            if gap < clear {
                u += (clear - gap) / 2.0;
                v += (clear - gap) / 2.0;
            }
        }
        let mut out = MathBox::default();
        let (nw, dw) = (n.w, d.w);
        out.put(n, (w - nw) / 2.0, -u);
        out.put(d, (w - dw) / 2.0, v);
        out.w = w;
        if bar {
            // 分数线：宽盖住分子、分母中较宽的（`w` 已是两者较宽加留白），上边缘对齐到
            // 像素网格，免得栅格化时按位置丢失；粗细就是 MATH 表给的值，不足一个设备
            // 像素时由绘制那边补底、调透明度。
            let (y, h) = self.snap_v(-axis - t / 2.0, t);
            out.items.push(Item::Rule {
                rect: Rect::new(pad / 2.0, y, w - pad, h),
                color: env.color,
                thickness: t,
            });
            out.asc = out.asc.max(-y);
        }
        if !bar {
            // `\binom`：两边加圆括号。
            let target = self.fence_height(&out, level);
            let env = Env { level, ..env };
            let left = self.delimiter("(", target, env);
            let right = self.delimiter(")", target, env);
            let mut wrapped = MathBox::default();
            let lw = left.w;
            wrapped.put(left, 0.0, 0.0);
            wrapped.put(out, lw, 0.0);
            let x = wrapped.w;
            wrapped.put(right, x, 0.0);
            return Laid::new(wrapped, Class::Ord);
        }
        Laid::new(out, Class::Ord)
    }

    /// 排根号 `body`；`index` 是开方次数（`\sqrt[3]` 里的 `3`）。
    fn sqrt(&mut self, index: Option<&Node>, body: &Node, env: Env) -> Laid {
        let b = self.node(body, env).b;
        let (s, t) = (self.size(env.level), self.radical_rule(env.level));
        let phi = if env.level == Level::Display {
            s * 0.25
        } else {
            t
        };
        let clearance = t + phi / 4.0;
        let body_top = b.asc.max(s * 0.45);
        let top = -(body_top + clearance) - t / 2.0;
        let bottom = b.desc.max(s * 0.05) + s * 0.05;
        let h = bottom - top;
        let rw = (s * 0.42 + h * 0.12).min(s * 0.9);
        // 开方次数：小两级，放在根号左上，宽了就把根号往右挪。
        let index = index.map(|i| {
            self.node(
                i,
                Env {
                    level: Level::Tiny,
                    ..env
                },
            )
            .b
        });
        let shift = index.as_ref().map_or(0.0, |i| (i.w - rw * 0.55).max(0.0));
        let x = |v: f32| v + shift;
        let p0 = (x(0.0), top + h * 0.62);
        let p1 = (x(rw * 0.22), top + h * 0.54);
        let p2 = (x(rw * 0.5), bottom);
        let p3 = (x(rw), top);
        let end = x(rw) + s * 0.08 + b.w + s * 0.06;
        let mut out = MathBox::default();
        let body_x = x(rw) + s * 0.08;
        out.put(b, body_x, 0.0);
        out.items.push(Item::path(
            vec![
                Stroke::Line(p0.0, p0.1, p1.0, p1.1),
                Stroke::Line(p2.0, p2.1, p3.0, p3.1),
                Stroke::Line(p3.0, p3.1, end, p3.1),
            ],
            t,
            env.color,
        ));
        out.items.push(Item::path(
            vec![Stroke::Line(p1.0, p1.1, p2.0, p2.1)],
            t * 1.9,
            env.color,
        ));
        if let Some(i) = index {
            let y = top + h * 0.5 - i.desc;
            let ix = x(rw * 0.55) - i.w;
            out.put(i, ix, y);
        }
        out.w = out.w.max(end);
        out.asc = out.asc.max(-top + t);
        out.desc = out.desc.max(bottom);
        Laid::new(out, Class::Ord)
    }

    /// 排上下标：`base` 后面接上标 `sup`、下标 `sub`。
    fn scripts(&mut self, base: &Node, sup: Option<&Node>, sub: Option<&Node>, env: Env) -> Laid {
        // 大运算符、`\overbrace` 这类的上下标放在正上下方。
        let stacked = match base {
            Node::Op(_, _, limits) => limits.unwrap_or(env.level == Level::Display),
            Node::Accent(Accent::OverBrace | Accent::UnderBrace, _) => true,
            _ => false,
        };
        let laid = self.node(base, env);
        let s = self.size(env.level);
        if stacked {
            let gap = s * 0.15;
            return Laid::new(self.limits(laid.b, sup, sub, gap, env), laid.class);
        }
        let b = laid.b;
        let script = Env {
            level: env.level.script(),
            ..env
        };
        let ss = self.size(script.level);
        let gap_min = self.limit_gap(env.level);
        let up = sup.map(|n| self.node(n, script).b);
        let down = sub.map(|n| self.node(n, script).b);
        let mut u = 0.0;
        let mut v = 0.0;
        // 上标至少抬起、下标至少下沉的比例（相对字号）取自 TeX 的上下标参数。
        if let Some(up) = &up {
            let min = if env.level == Level::Display {
                0.413
            } else {
                0.363
            };
            u = (b.asc - ss * 0.38).max(s * min).max(up.desc + s * 0.11);
        }
        if let Some(down) = &down {
            v = (b.desc + ss * 0.05).max(s * 0.15).max(down.asc - s * 0.36);
        }
        if let (Some(up), Some(down)) = (&up, &down) {
            v = v.max(s * 0.247);
            let gap = (u - up.desc) - (down.asc - v);
            if gap < gap_min {
                v += gap_min - gap;
                let psi = s * 0.36 - (u - up.desc);
                if psi > 0.0 {
                    u += psi;
                    v -= psi;
                }
            }
        }
        // 斜体字母右上角往外伸：上标往右挪一点（TeX 的斜体校正）。
        let kern = if italic_letter(base) { s * 0.05 } else { 0.0 };
        let bw = b.w;
        // 大运算符的上下标：横向的位置按字体的 MATH 表来（见 [`Math::script_x`]）。
        let op = self.operator_glyph(&b);
        let mut sup_x = bw + kern;
        let mut sub_x = bw;
        if let Some((path, gid, size, dy)) = op
            && let Some(font) = MathFont::open(&FontSpec::Path(path))
        {
            if let Some(up) = &up {
                // La franja del superíndice: su caja, arriba del operador.
                let band = (-(u + up.asc), -u);
                sup_x = self
                    .script_x(
                        &font,
                        gid,
                        size,
                        dy,
                        LimitSpot {
                            baseline: -u,
                            band,
                            upper: true,
                        },
                    )
                    .unwrap_or(sup_x);
            }
            if let Some(down) = &down {
                // La franja del subíndice: su caja, abajo del operador.
                let band = (v - down.asc, v + down.desc);
                sub_x = self
                    .script_x(
                        &font,
                        gid,
                        size,
                        dy,
                        LimitSpot {
                            baseline: v,
                            band,
                            upper: false,
                        },
                    )
                    .unwrap_or(sub_x);
            }
        }
        let mut out = MathBox::default();
        out.put(b, 0.0, 0.0);
        let mut right: f32 = bw;
        if let Some(up) = up {
            right = right.max(sup_x + up.w);
            out.put(up, sup_x, -u);
        }
        if let Some(down) = down {
            right = right.max(sub_x + down.w);
            out.put(down, sub_x, v);
        }
        // El ancho del operador con límites: hasta el borde del último límite, más el
        // `SpaceAfterScript` de la fuente. Después, el hlist deja el espacio fino de la
        // categoría (operador → 普通项).
        let after = self.space_after_script().unwrap_or(SPACE_AFTER_SCRIPT);
        out.w = right + after * s;
        Laid::new(out, laid.class)
    }

    /// El glifo del operador grande en `b`（si se dibujó uno por su número de glifo):
    /// el archivo de la fuente, el número, el tamaño y cuánto se bajó su línea base.
    fn operator_glyph(&self, b: &MathBox) -> Option<(std::path::PathBuf, u16, f32, f32)> {
        b.items.iter().find_map(|item| match item {
            Item::Glyph {
                path,
                gid,
                size,
                baseline,
                ..
            } => Some((path.clone(), *gid, *size, *baseline)),
            _ => None,
        })
    }

    /// La posición horizontal (desde el origen del operador) del límite en la franja
    /// `band`（逻辑像素，相对 a la línea base de la caja del operador).
    ///
    /// Con la tabla MATH: el avance del glifo más la corrección de cursiva y el kern del
    /// lado (arriba) o el kern de abajo. Sin kerns: el borde derecho de la tinta del
    /// operador en esa franja, más un margen pequeño.
    ///
    /// `baseline` es la línea base del límite (respecto a la del operador) y `upper` dice
    /// si es el superior: el kern se busca a la altura a la que queda el límite.
    fn script_x(
        &self,
        font: &MathFont,
        gid: u16,
        size: f32,
        dy: f32,
        spot: LimitSpot,
    ) -> Option<f32> {
        let LimitSpot {
            baseline,
            band,
            upper,
        } = spot;
        let advance = font.advance(gid)? * size;
        // La altura a la que se aplica el kern: la del propio límite.
        let height = if upper {
            (-baseline).max(0.0) / size
        } else {
            baseline.max(0.0) / size
        };
        let kern = if upper {
            font.kern_top_right(gid, height)
        } else {
            font.kern_bottom_right(gid, height)
        };
        if let Some(kern) = kern {
            // El kern del lado derecho va con la corrección de cursiva (el glifo se
            // inclina a la derecha arriba).
            let italic = if upper {
                font.italic_correction(gid).unwrap_or(0.0)
            } else {
                0.0
            };
            return Some(advance + (italic + kern) * size);
        }
        // La fuente no trae kerns: el límite se pega al borde de la tinta del operador en
        // su franja (arriba para el superíndice, abajo para el subíndice).
        let band = ((band.0 - dy) / size, (band.1 - dy) / size);
        let right = font.ink_right_in_band(gid, band.0, band.1)?;
        Some(right * size + SCRIPT_MARGIN * size)
    }

    /// 上下限放在 `base` 的正上方、正下方（`\sum_{i=1}^n`、`\overset`）。
    fn limits(
        &mut self,
        base: MathBox,
        over: Option<&Node>,
        under: Option<&Node>,
        gap: f32,
        env: Env,
    ) -> MathBox {
        let script = Env {
            level: env.level.script(),
            ..env
        };
        let s = self.size(env.level);
        let over = over.map(|n| self.node(n, script).b);
        let under = under.map(|n| self.node(n, script).b);
        Self::stack_boxes(base, over, under, gap, s)
    }

    /// 伸缩箭头 `arrow`：长度随上下的公式 `above`、`below`（按上下标的字号排）中较宽的一个，
    /// 两端各多出一点；箭身在数学轴上，与 `→` 这类关系符同高。
    fn x_arrow(&mut self, arrow: Arrow, above: &Node, below: Option<&Node>, env: Env) -> MathBox {
        let script = Env {
            level: env.level.script(),
            ..env
        };
        let above = self.node(above, script).b;
        let below = below.map(|n| self.node(n, script).b);
        let s = self.size(env.level);
        let label = above.w.max(below.as_ref().map_or(0.0, |b| b.w));
        let w = (label + s * 0.6).max(s * 1.4);
        let y = -self.axis(env.level);
        let head = s * 0.2;
        let t = self.generic_rule(env.level);
        let half = head * 0.7 + t / 2.0;
        let base = MathBox {
            w,
            asc: -y + half,
            desc: (y + half).max(0.0),
            items: vec![Item::path(
                arrow_strokes(arrow, 0.0, w, y, head),
                t,
                env.color,
            )],
        };
        Self::stack_boxes(base, Some(above), below, s * 0.1, s)
    }

    /// 把排好的 `over`、`under` 放在 `base` 的正上方、正下方，三者水平居中。
    fn stack_boxes(
        base: MathBox,
        over: Option<MathBox>,
        under: Option<MathBox>,
        gap: f32,
        s: f32,
    ) -> MathBox {
        let w = base
            .w
            .max(over.as_ref().map_or(0.0, |b| b.w))
            .max(under.as_ref().map_or(0.0, |b| b.w));
        let (base_asc, base_desc, bw) = (base.asc, base.desc, base.w);
        let mut out = MathBox::default();
        out.put(base, (w - bw) / 2.0, 0.0);
        if let Some(o) = over {
            let y = -(base_asc + gap.max(s * 0.2 - o.desc) + o.desc);
            let ow = o.w;
            out.put(o, (w - ow) / 2.0, y);
            out.asc += s * 0.05;
        }
        if let Some(u) = under {
            let y = base_desc + gap.max(s * 0.6 - u.asc).min(s * 0.4) + u.asc;
            let uw = u.w;
            out.put(u, (w - uw) / 2.0, y);
            out.desc += s * 0.05;
        }
        out.w = w;
        out
    }

    /// 排运算符 `text`；`big` 为真时按层级放大（`\sum`、`\int` 这类大运算符）。
    fn op(&mut self, text: &str, big: bool, env: Env) -> Laid {
        if !big {
            return Laid::new(self.glyphs(text, Font::Roman, env), Class::Op);
        }
        let integral = matches!(text, "∫" | "∬" | "∭" | "∮" | "∯");
        let s = self.size(env.level);
        // 字体带 MATH 表时：大运算符用表里的纵向变体（按字形编号画，屏幕和 PDF 一样）；
        // 行内用基础字形，不放大——放大是字体没有变体时的将就。
        if env.level == Level::Display {
            if let Some(b) = self.op_variant(text, env) {
                return Laid::new(b, Class::Op);
            }
        } else if self.math_font().is_some() {
            return Laid::new(self.glyphs(text, Font::Roman, env), Class::Op);
        }
        // 没有可用的变体：积分号按字体的竖线粗细画一条笔画，其余放大字号。
        if integral && let Some(b) = self.integral_stroke(env) {
            return Laid::new(b, Class::Op);
        }
        // 独立成行时用「display 变体」：字体没有 MATH 表的变体时只能放大字号，
        // display 下积分约 2.5 倍、其余大运算符约 1.6 倍（接近 TeX 用 cmex 字体的效果）。
        let factor = match (env.level == Level::Display, integral) {
            (true, true) => 2.5,
            (true, false) => 1.6,
            (false, true) => 1.25,
            (false, false) => 1.1,
        };
        let mut b = self.glyphs(text, Font::Roman, env);
        // 换成大字号，墨迹的中间对着数学轴。
        if let Some(Item::Text { font, .. }) = b.items.first_mut() {
            font.size = s * factor;
        }
        let w = self
            .cx
            .frame
            .measure(cpui_render::Font::new(self.cx.math_font, s * factor), text);
        let (mut asc, mut desc) = (0f32, 0f32);
        for c in text.chars() {
            if let Some((top, bottom)) = self
                .cx
                .frame
                .ink(cpui_render::Font::new(self.cx.math_font, s * factor), c)
            {
                asc = asc.max(top);
                desc = desc.max(bottom);
            }
        }
        let dy = (asc - desc) / 2.0 - self.axis(env.level);
        let mut out = MathBox::default();
        out.put(
            MathBox {
                w,
                asc,
                desc,
                items: std::mem::take(&mut b.items),
            },
            0.0,
            dy,
        );
        out.w = w;
        Laid::new(out, Class::Op)
    }

    /// 大运算符用字体 MATH 表里的纵向变体画（返回 `None` 表示没有可用的变体）。
    ///
    /// display 样式取「高度不小于 `DisplayOperatorMinHeight` 的最小变体」，按原大小画
    /// （不放大）：变体的高度是字体设计的。行内用基础字形。
    fn op_variant(&mut self, text: &str, env: Env) -> Option<MathBox> {
        let font = self.math_font()?;
        let s = self.size(env.level);
        let min_height = font
            .params
            .display_operator_min_height
            .unwrap_or(DISPLAY_OPERATOR_MIN_HEIGHT);
        let mut items = Vec::new();
        let mut x = 0.0;
        let (mut asc, mut desc) = (0.0f32, 0.0f32);
        for c in text.chars() {
            // El glifo que se dibuja: en display la variante vertical más alta que
            // cumple la altura mínima.
            let gid = {
                let variants = font.variants(c);
                let variant = variants
                    .iter()
                    .find(|v| v.height >= min_height)
                    .or_else(|| variants.last())?;
                variant.gid
            };
            // El avance real del glifo (el `advance_measurement` de MATH es la altura en
            // las variantes verticales, no el ancho: usarlo dejaría un hueco enorme).
            let advance = font.advance(gid)?;
            // 墨迹的范围（em，y 向下，原点在基线左侧）。
            let (ix, iy, iw, ih) = font.ink(gid)?;
            let (top, bottom) = (iy * s, (iy + ih) * s);
            // 墨迹的中间对着数学轴。
            let dy = -self.axis(env.level) - (top + bottom) / 2.0;
            items.push(Item::Glyph {
                rect: Rect::new(x + ix * s, top + dy, iw * s, ih * s),
                x,
                baseline: dy,
                path: font.path.clone(),
                gid,
                size: s,
                color: env.color,
            });
            asc = asc.max(-(top + dy));
            desc = desc.max(bottom + dy);
            x += advance * s;
        }
        if items.is_empty() {
            return None;
        }
        Some(MathBox {
            w: x,
            asc,
            desc,
            items,
        })
    }

    /// 没有变体时的积分号：按字体的竖线粗细画一条笔画，和高括号一样粗。
    fn integral_stroke(&mut self, env: Env) -> Option<MathBox> {
        let s = self.size(env.level);
        let t = self.delimiter_rule(env.level);
        let h = s * if env.level == Level::Display {
            INTEGRAL_HEIGHT_DISPLAY
        } else {
            INTEGRAL_HEIGHT_TEXT
        };
        let axis = self.axis(env.level);
        let (top, bottom) = (-axis - h / 2.0, -axis + h / 2.0);
        let (w, strokes, t) = drawn_integral(top, bottom, s, t);
        let mut out = MathBox::default();
        out.items.push(Item::path(strokes, t, env.color));
        out.w = w;
        out.asc = (-top + t / 2.0).max(0.0);
        out.desc = (bottom + t / 2.0).max(0.0);
        Some(out)
    }

    /// 在 `body` 上方或下方画重音 `accent`（横线、帽、波浪号、箭头、点、花括号等）。
    fn accent(&mut self, accent: Accent, body: &Node, env: Env) -> Laid {
        let b = self.node(body, env).b;
        // `\bar`、`\underline` 有自己的 MATH 常数；其余重音没有，用通用的线粗。
        let (s, t) = (
            self.size(env.level),
            match accent {
                Accent::Bar => self.overbar_rule(env.level),
                Accent::Underline => self.underbar_rule(env.level),
                _ => self.generic_rule(env.level),
            },
        );
        let single = single_glyph(body);
        let skew = if italic_letter(body) { s * 0.06 } else { 0.0 };
        let cx = b.w / 2.0 + skew;
        let (asc, desc, bw) = (b.asc.max(s * 0.45), b.desc, b.w);
        let mut out = MathBox::default();
        out.put(b, 0.0, 0.0);
        let color = env.color;
        let top = -(asc + s * 0.1);
        let narrow = |w: f32| if single { s * 0.45 } else { w.max(s * 0.45) };
        match accent {
            Accent::Bar => {
                let w = if single { s * 0.45 } else { bw };
                let x = if single { cx - w / 2.0 } else { 0.0 };
                out.items.push(Item::Rule {
                    rect: Rect::new(x, top - t, w, t),
                    color,
                    thickness: t,
                });
                out.asc = out.asc.max(-top + t);
            }
            Accent::Underline => {
                let y = desc + s * 0.1;
                out.items.push(Item::Rule {
                    rect: Rect::new(0.0, y, bw, t),
                    color,
                    thickness: t,
                });
                out.desc = out.desc.max(y + t);
            }
            Accent::Hat | Accent::Check => {
                let w = narrow(bw.min(s * 3.0));
                let h = s * 0.13 + w * 0.04;
                let (base, peak) = if accent == Accent::Hat {
                    (top, top - h)
                } else {
                    (top - h, top)
                };
                out.items.push(Item::path(
                    vec![
                        Stroke::Line(cx - w / 2.0, base, cx, peak),
                        Stroke::Line(cx, peak, cx + w / 2.0, base),
                    ],
                    t,
                    color,
                ));
                out.asc = out.asc.max(-top + h + t);
            }
            Accent::Tilde => {
                let w = narrow(bw.min(s * 3.0));
                let h = s * 0.07;
                let points: Vec<(f32, f32)> = (0..=12)
                    .map(|k| {
                        let f = k as f32 / 12.0;
                        let y = top - h - (f * std::f32::consts::TAU).sin() * h;
                        (cx - w / 2.0 + f * w, y)
                    })
                    .collect();
                out.items
                    .push(Item::path(polyline(&points), t * 1.1, color));
                out.asc = out.asc.max(-top + h * 2.0 + t);
            }
            Accent::Vec | Accent::LeftArrow => {
                let w = if single { s * 0.5 } else { bw };
                let (x0, x1) = if single {
                    (cx - w / 2.0, cx + w / 2.0)
                } else {
                    (0.0, bw)
                };
                let y = top - s * 0.08;
                let head = s * 0.13;
                let arrow = Arrow {
                    left: accent == Accent::LeftArrow,
                    right: accent == Accent::Vec,
                    double: false,
                    bar: false,
                };
                out.items
                    .push(Item::path(arrow_strokes(arrow, x0, x1, y, head), t, color));
                out.asc = out.asc.max(-y + head);
            }
            Accent::Dot | Accent::DDot => {
                let r = s * 0.055;
                let y = top - r * 2.0;
                let xs: &[f32] = if accent == Accent::Dot {
                    &[0.0]
                } else {
                    &[-s * 0.12, s * 0.12]
                };
                for dx in xs {
                    out.items.push(Item::Fill {
                        rect: Rect::new(cx + dx - r, y - r, r * 2.0, r * 2.0),
                        color,
                        radius: r,
                    });
                }
                out.asc = out.asc.max(-y + r);
            }
            Accent::OverBrace | Accent::UnderBrace => {
                let h = s * 0.25;
                let (y0, dir) = if accent == Accent::OverBrace {
                    (top, -1.0)
                } else {
                    (desc + s * 0.1, 1.0)
                };
                let mid = bw / 2.0;
                let points = [
                    (0.0, y0),
                    (h * 0.5, y0 + dir * h * 0.5),
                    (mid - h * 0.5, y0 + dir * h * 0.5),
                    (mid, y0 + dir * h),
                    (mid + h * 0.5, y0 + dir * h * 0.5),
                    (bw - h * 0.5, y0 + dir * h * 0.5),
                    (bw, y0),
                ];
                out.items.push(Item::path(polyline(&points), t, color));
                if dir < 0.0 {
                    out.asc = out.asc.max(-(y0 - h) + t);
                } else {
                    out.desc = out.desc.max(y0 + h + t);
                }
            }
        }
        Laid::new(out, Class::Ord)
    }

    /// 返回包住 `body` 的括号应有多高（逻辑像素）。
    ///
    /// 以数学轴为中心，允许比内容略矮（0.901 取自 TeX 的 delimiter factor）；矮的部分不超过
    /// 半个字号。
    fn fence_height(&self, body: &MathBox, level: Level) -> f32 {
        let axis = self.axis(level);
        let delta = (body.asc - axis).max(body.desc + axis);
        (delta * 2.0 * 0.901).max(delta * 2.0 - self.size(level) * 0.5)
    }

    /// 高 `target` 的括号 `delim`：不比字高时用字；比字高时画成矢量描边，线宽取字体里
    /// 竖线的笔画粗细（字号整体放大会让笔画跟着变粗、字变宽，括号会又宽又粗）。
    ///
    /// 只有没有画法的符号才退回放大的字，且最多放大到 [`GLYPH_STRETCH`] 倍：按内容高度
    /// 放大时字号没有上限，数千行的矩阵会要求光栅化数万像素高的字形，占用数 GB 内存。
    ///
    /// 高度以数学轴为中心（见 [`Math::fence_height`]）。有 MATH 表变体的字体应优先用
    /// 字体自己的变体，这里画描边只是没有变体时的后备。
    fn delimiter(&mut self, delim: &str, target: f32, env: Env) -> MathBox {
        let s = self.size(env.level);
        if delim.is_empty() {
            return MathBox {
                w: s * 0.12,
                ..MathBox::default()
            };
        }
        let glyph = self.glyphs(delim, Font::Roman, env);
        let natural = glyph.asc + glyph.desc;
        if target <= natural * 1.1 || natural <= 0.0 {
            return glyph;
        }
        let axis = self.axis(env.level);
        let (top, bottom) = (-axis - target / 2.0, -axis + target / 2.0);
        let t = self.delimiter_rule(env.level);
        // 优先画描边：宽度和线宽都只与字号有关，不随高度放大。
        if let Some((w, strokes, width)) = drawn_delimiter(delim, top, bottom, s, t) {
            return MathBox {
                w,
                asc: -top,
                desc: bottom,
                items: vec![Item::path(strokes, width, env.color)],
            };
        }
        // 没有画法的符号：放大字号，墨迹的中间对着数学轴。
        let f = (target / natural).min(GLYPH_STRETCH);
        let mut big = self.glyphs(
            delim,
            Font::Roman,
            Env {
                level: env.level,
                ..env
            },
        );
        let size = s * f;
        if let Some(Item::Text { font, .. }) = big.items.first_mut() {
            font.size = size;
        }
        let w = self
            .cx
            .frame
            .measure(cpui_render::Font::new(self.cx.math_font, size), delim);
        let (asc, desc) = (glyph.asc * f, glyph.desc * f);
        let dy = (asc - desc) / 2.0 - axis;
        let mut out = MathBox::default();
        out.put(
            MathBox {
                w,
                asc,
                desc,
                items: big.items,
            },
            0.0,
            dy,
        );
        out
    }

    /// 排 `\begin{matrix}` 这类网格，按 `grid.align` 对齐各列。
    fn grid(&mut self, grid: &Grid, env: Env) -> MathBox {
        let level = if grid.display {
            env.level
        } else {
            match env.level {
                Level::Display => Level::Text,
                level => level,
            }
        };
        let cell_env = Env { level, ..env };
        let s = self.size(level);
        let aligned = !grid.gap;
        let cells: Vec<Vec<MathBox>> = grid
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .enumerate()
                    .map(|(j, cell)| {
                        let nodes = match cell {
                            Node::Row(nodes) => nodes.as_slice(),
                            other => std::slice::from_ref(other),
                        };
                        // `aligned` 的第二、四……列接在 `&` 后面，开头的 `=` 左边也留空。
                        self.hlist(nodes, cell_env, aligned && j % 2 == 1)
                    })
                    .collect()
            })
            .collect();
        let cols = cells.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths = vec![0f32; cols];
        for row in &cells {
            for (j, cell) in row.iter().enumerate() {
                widths[j] = widths[j].max(cell.w);
            }
        }
        let gap = |j: usize| {
            if j == 0 {
                0.0
            } else if !aligned {
                s
            } else if j.is_multiple_of(2) {
                s * 2.0
            } else {
                0.0
            }
        };
        let align = |j: usize| {
            if aligned {
                grid.align[j % grid.align.len().max(1)]
            } else {
                grid.align
                    .get(j)
                    .or(grid.align.last())
                    .copied()
                    .unwrap_or('c')
            }
        };
        let row_gap = if grid.display { s * 0.25 } else { s * 0.15 };
        // `\\[<dimensión>]` 要求的额外行距，换算到这一层的字号，加在正常的行距上。
        let extras: Vec<f32> = (0..cells.len())
            .map(|i| {
                grid.row_extra
                    .get(i)
                    .and_then(|e| e.as_ref())
                    .map_or(0.0, |d| self.dim_px(d, s))
            })
            .collect();
        let heights: Vec<(f32, f32)> = cells
            .iter()
            .map(|row| {
                row.iter().fold((s * 0.72, s * 0.3), |(a, d), c| {
                    (a.max(c.asc), d.max(c.desc))
                })
            })
            .collect();
        let total: f32 = heights.iter().map(|(a, d)| a + d).sum::<f32>()
            + row_gap * heights.len().saturating_sub(1) as f32
            + extras
                .iter()
                .take(heights.len().saturating_sub(1))
                .sum::<f32>();
        let axis = self.axis(level);
        let mut body = MathBox::default();
        let mut y = -axis - total / 2.0;
        for (i, (row, &(a, d))) in cells.into_iter().zip(&heights).enumerate() {
            let baseline = y + a;
            let mut x = 0.0;
            for (j, cell) in row.into_iter().enumerate() {
                x += gap(j);
                let room = widths[j] - cell.w;
                let dx = match align(j) {
                    'l' => 0.0,
                    'r' => room,
                    _ => room / 2.0,
                };
                body.put(cell, x + dx, baseline);
                x += widths[j];
            }
            y = baseline + d + row_gap + extras.get(i).copied().unwrap_or(0.0);
        }
        body.w = (0..cols).map(|j| gap(j) + widths[j]).sum();
        body.asc = body.asc.max(axis + total / 2.0);
        body.desc = body.desc.max(total / 2.0 - axis);
        if grid.left.is_empty() && grid.right.is_empty() {
            return body;
        }
        let target = total + s * 0.2;
        let pad = s * 0.15;
        let left = if grid.left.is_empty() {
            MathBox::default()
        } else {
            self.delimiter(&grid.left, target, env)
        };
        let right = if grid.right.is_empty() {
            MathBox::default()
        } else {
            self.delimiter(&grid.right, target, env)
        };
        let mut out = MathBox::default();
        let lw = left.w;
        out.put(left, 0.0, 0.0);
        let bw = body.w;
        out.put(body, lw + pad, 0.0);
        out.put(right, lw + pad * 2.0 + bw, 0.0);
        out
    }
}
