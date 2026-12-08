//! 公式解析的测试：上下标、分式与根号、环境与多行公式排成的表格。

use super::*;

fn sym(text: &str, class: Class, font: Font) -> Node {
    Node::Sym(text.into(), class, font)
}

#[test]
fn letters_operators_and_scripts() {
    let Node::Row(nodes) = parse("x_1^2 + \\alpha' \\le \\mathbb{R}") else {
        panic!();
    };
    assert_eq!(
        nodes[0],
        Node::Scripts(
            Box::new(sym("x", Class::Ord, Font::Italic)),
            Some(Box::new(sym("2", Class::Ord, Font::Roman))),
            Some(Box::new(sym("1", Class::Ord, Font::Roman))),
        )
    );
    assert_eq!(nodes[1], sym("+", Class::Bin, Font::Roman));
    assert!(matches!(&nodes[2], Node::Row(r) if r[1] == sym("′", Class::Ord, Font::Roman)));
    assert_eq!(nodes[3], sym("≤", Class::Rel, Font::Roman));
    assert_eq!(nodes[4], Node::Row(vec![sym("ℝ", Class::Ord, Font::Roman)]));
}

/// amsmath、amssymb、latexsym 中的符号：方框、斜体的大写希腊字母。
#[test]
fn symbols_from_the_common_packages() {
    let Node::Row(nodes) = parse("\\Box \\square \\blacksquare \\varGamma \\varOmega \\boxplus")
    else {
        panic!();
    };
    assert_eq!(nodes[0], sym("□", Class::Ord, Font::Roman));
    assert_eq!(nodes[1], sym("□", Class::Ord, Font::Roman));
    assert_eq!(nodes[2], sym("■", Class::Ord, Font::Roman));
    assert_eq!(nodes[3], sym("Γ", Class::Ord, Font::Italic));
    assert_eq!(nodes[4], sym("Ω", Class::Ord, Font::Italic));
    assert_eq!(nodes[5], sym("⊞", Class::Bin, Font::Roman));
}

/// 伸缩箭头：方向、双线、`\xmapsto` 的竖线，方括号里的是下方的标注。
#[test]
fn extensible_arrows_take_an_optional_label_below() {
    let arrow = |left, right, double, bar| Arrow {
        left,
        right,
        double,
        bar,
    };
    for (name, expected) in [
        ("xrightarrow", arrow(false, true, false, false)),
        ("xleftarrow", arrow(true, false, false, false)),
        ("xleftrightarrow", arrow(true, true, false, false)),
        ("xRightarrow", arrow(false, true, true, false)),
        ("xLeftarrow", arrow(true, false, true, false)),
        ("xLeftrightarrow", arrow(true, true, true, false)),
        ("xmapsto", arrow(false, true, false, true)),
    ] {
        let Node::XArrow(found, above, below) = parse(&format!("\\{name}[b]{{a}}")) else {
            panic!("{name}");
        };
        assert_eq!(found, expected, "{name}");
        assert_eq!(*above, Node::Row(vec![sym("a", Class::Ord, Font::Italic)]));
        assert!(below.is_some());
    }
}

#[test]
fn fractions_roots_fences_and_ops() {
    let Node::Row(nodes) =
        parse("\\frac{a}{b} \\sqrt[3]{x} \\left( y \\right] \\sum_{i=1}^n \\int \\lim \\foo")
    else {
        panic!();
    };
    assert!(matches!(&nodes[0], Node::Frac(_, _, true, None)));
    assert!(matches!(&nodes[1], Node::Sqrt(Some(_), _)));
    assert!(matches!(&nodes[2], Node::Fenced(l, _, r) if l == "(" && r == "]"));
    assert!(
        matches!(&nodes[3], Node::Scripts(op, Some(_), Some(_)) if **op == Node::Op("∑".into(), true, None))
    );
    assert_eq!(nodes[4], Node::Op("∫".into(), true, Some(false)));
    assert_eq!(nodes[5], Node::Op("lim".into(), false, None));
    assert_eq!(nodes[6], Node::Error("\\foo".into()));
}

#[test]
fn environments_and_lines_become_grids() {
    let Node::Grid(grid) = parse("\\begin{pmatrix} 1 & 2 \\\\ 3 & 4 \\\\ \\end{pmatrix}") else {
        panic!();
    };
    assert_eq!((grid.left.as_str(), grid.right.as_str()), ("(", ")"));
    assert_eq!(grid.rows.len(), 2);
    assert_eq!(grid.rows[1].len(), 2);
    assert_eq!(grid.row_extra, vec![None, None]);
    let Node::Grid(lines) = parse("a &= b \\\\ &= c") else {
        panic!();
    };
    assert_eq!(lines.align, ['r', 'l']);
    assert_eq!(lines.rows.len(), 2);
    let Node::Grid(cases) =
        parse("f(x) = \\begin{cases} 1 & x > 0 \\\\ 0 & \\text{否则} \\end{cases}").rows_last()
    else {
        panic!();
    };
    assert_eq!(cases.left, "{");
    assert_eq!(
        cases.rows[1][1],
        Node::Row(vec![sym("否则", Class::Ord, Font::Text)])
    );
}

/// 树里有没有错误节点。
fn has_error(node: &Node) -> bool {
    match node {
        Node::Error(_) => true,
        Node::Row(nodes) => nodes.iter().any(has_error),
        Node::Frac(a, b, ..) => has_error(a) || has_error(b),
        Node::Sqrt(i, b) => i.as_ref().is_some_and(|i| has_error(i)) || has_error(b),
        Node::Scripts(b, u, d) => {
            has_error(b)
                || u.as_ref().is_some_and(|n| has_error(n))
                || d.as_ref().is_some_and(|n| has_error(n))
        }
        Node::Fenced(_, b, _) => has_error(b),
        Node::Accent(_, b)
        | Node::Stack(b, _, _)
        | Node::Style(_, b)
        | Node::Color(_, b)
        | Node::Class(_, b)
        | Node::Boxed(b)
        | Node::Phantom(b) => has_error(b),
        Node::Grid(g) => g.rows.iter().flatten().any(has_error),
        _ => false,
    }
}

/// `\\[<dimensión>]`：合法的维度记在所在行的 `row_extra` 里。
#[test]
fn line_break_dimensions_are_kept_per_row() {
    let dim = |value, unit| Some(Dim { value, unit });
    for (tex, expected) in [
        ("a \\\\[1em] b", dim(1.0, Unit::Em)),
        ("a \\\\[-0.5em] b", dim(-0.5, Unit::Em)),
        ("a \\\\[1.5ex] b", dim(1.5, Unit::Ex)),
        ("a \\\\[12pt] b", dim(12.0, Unit::Pt)),
        ("a \\\\[10px] b", dim(10.0, Unit::Px)),
        ("a \\\\[2mm] b", dim(2.0, Unit::Mm)),
        ("a \\\\[1cm] b", dim(1.0, Unit::Cm)),
        ("a \\\\[0.5in] b", dim(0.5, Unit::In)),
        // `\\` 和 `[` 之间容忍空格，数字和单位之间、括号两头也可以有空格，单位不分大小写。
        ("a \\\\ [1em] b", dim(1.0, Unit::Em)),
        ("a \\\\[ 2 em ] b", dim(2.0, Unit::Em)),
        ("a \\\\[1EM] b", dim(1.0, Unit::Em)),
        ("a \\\\ b", None),
        ("a \\\\[x] b", None),
    ] {
        let Node::Grid(g) = parse(tex) else {
            panic!("{tex:?} 应排成表格");
        };
        assert_eq!(g.rows.len(), 2, "{tex:?}");
        assert_eq!(g.row_extra[0], expected, "{tex:?}");
        assert_eq!(g.row_extra[1], None, "{tex:?}");
    }
    // 环境里也一样（aligned、matrix、cases……）。
    let Node::Grid(g) = parse("\\begin{aligned} a &= b \\\\[1em] &= c \\end{aligned}") else {
        panic!();
    };
    assert_eq!(g.rows.len(), 2);
    assert_eq!(g.row_extra[0], dim(1.0, Unit::Em));
    let Node::Grid(g) = parse("\\begin{matrix} a \\\\ [2pt] b \\end{matrix}") else {
        panic!();
    };
    assert_eq!(g.row_extra[0], dim(2.0, Unit::Pt));
    // 末尾的 `\\[1em]` 跟着空行一起去掉。
    let Node::Grid(g) = parse("\\begin{matrix} a \\\\[1em] \\end{matrix}") else {
        panic!();
    };
    assert_eq!(g.rows.len(), 1);
    assert_eq!(g.row_extra, vec![None]);
}

/// 方括号只在 `\\` 后面（同一行）才是参数：换行后的 `[1em]` 是普通文字。
#[test]
fn the_bracket_is_only_an_argument_right_after_the_line_break() {
    let Node::Grid(g) = parse("a \\\\\n[1em] b") else {
        panic!();
    };
    assert_eq!(g.rows.len(), 2);
    assert_eq!(g.row_extra[0], None, "换行后的方括号不该是参数");
    // 同一行的方括号是参数。
    let Node::Grid(g) = parse("a \\\\ [1em] b") else {
        panic!();
    };
    assert_eq!(
        g.row_extra[0],
        Some(Dim {
            value: 1.0,
            unit: Unit::Em
        })
    );
}

/// 无效的维度：显示为带位置的错误节点，行距按没有处理。
#[test]
fn invalid_line_break_dimension_is_an_error_with_position() {
    for (tex, raw) in [
        ("a \\\\[abc] b", "abc"),
        ("a \\\\[] b", ""),
        ("a \\\\[1] b", "1"),
        ("a \\\\[1.2.3em] b", "1.2.3em"),
        ("a \\\\[10furlongs] b", "10furlongs"),
    ] {
        let Node::Grid(g) = parse(tex) else {
            panic!("{tex:?}");
        };
        assert_eq!(g.row_extra[0], None, "{tex:?}");
        let cell = &g.rows[0][0];
        let Node::Row(nodes) = cell else {
            panic!("{tex:?}");
        };
        let error = nodes.iter().find_map(|n| match n {
            Node::Error(text) => Some(text.clone()),
            _ => None,
        });
        let Some(error) = error else {
            panic!("{tex:?} 应有一个错误节点");
        };
        assert!(error.contains(raw), "{error:?} 里应保留原文 {raw:?}");
        // 位置是 `[` 的字符下标。
        let at = tex.chars().position(|c| c == '[').unwrap();
        assert!(error.contains(&at.to_string()), "{error:?} 里应有位置 {at}");
    }
}

/// 任务里的例子：`aligned` 里 `\\[1em]` 整个公式解析不出错。
#[test]
fn the_aligned_example_with_line_break_dimension_parses() {
    let tex = "\\begin{aligned}
T(s) &= \\frac{Y(s)}{R(s)} = \\frac{G_c(s) G_p(s)}{1 + G_c(s) G_p(s) H(s)} \\\\[1em]
&= \\frac{K_p K (\\tau_i \\tau_d s^2 + \\tau_i s + 1) e^{-\\theta s}}{\\tau_i s (\\tau s + 1) + K_p K (\\tau_i \\tau_d s^2 + \\tau_i s + 1) e^{-\\theta s}}
\\end{aligned}";
    let node = parse(tex);
    assert!(!has_error(&node), "解析不应出错：{node:?}");
    let Node::Grid(g) = node else {
        panic!("应是一个环境表格");
    };
    assert_eq!(g.rows.len(), 2);
    assert_eq!(
        g.row_extra[0],
        Some(Dim {
            value: 1.0,
            unit: Unit::Em
        })
    );
}

/// `Dim::parse`：数值、符号、小数、各单位与错误。
#[test]
fn dim_parse_accepts_signed_decimals_and_all_units() {
    use Unit::*;
    for (raw, value, unit) in [
        ("1em", 1.0, Em),
        ("-0.5em", -0.5, Em),
        ("+2ex", 2.0, Ex),
        ("1.5pt", 1.5, Pt),
        (".5px", 0.5, Px),
        ("3.mm", 3.0, Mm),
        ("0.25cm", 0.25, Cm),
        ("2in", 2.0, In),
        (" 1 em ", 1.0, Em),
        ("1EM", 1.0, Em),
    ] {
        assert_eq!(Dim::parse(raw), Ok(Dim { value, unit }), "{raw:?}");
    }
    for raw in ["", "abc", "1", "em", "1.2.3em", "1e2em", "-", "1 emx"] {
        assert!(Dim::parse(raw).is_err(), "{raw:?} 应解析失败");
    }
}

impl Node {
    /// 返回一串节点里的最后一个节点；不是一串时返回自身。
    fn rows_last(self) -> Node {
        match self {
            Node::Row(mut nodes) => nodes.pop().unwrap(),
            other => other,
        }
    }
}

/// 在与后台线程相同大小（2 MB）的栈上解析并释放公式，返回最内层无法解析的原文。
///
/// 栈大小取后台解析线程的配置，用于复现深嵌套引起的栈溢出。
fn parse_on_small_stack(tex: String) -> Option<String> {
    fn error(node: &Node) -> Option<String> {
        match node {
            Node::Error(text) => Some(text.clone()),
            Node::Row(nodes) => nodes.iter().find_map(error),
            Node::Frac(a, b, ..) => error(a).or_else(|| error(b)),
            Node::Accent(_, n) | Node::Fenced(_, n, _) | Node::Style(_, n) => error(n),
            _ => None,
        }
    }
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || error(&parse(&tex)))
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn deep_nesting_stops_and_shows_the_rest_as_is() {
    // 回归：数万层 `{`、`\hat`、`\left(`、`\frac` 在解析和释放时栈溢出、进程中止。
    // 超过上限后必须返回错误节点，而不是继续下行递归。
    for tex in [
        format!("{}x", "{".repeat(50_000)),
        format!("{} x", "\\hat".repeat(50_000)),
        "\\left(".repeat(50_000),
        "\\frac{".repeat(50_000),
    ] {
        assert!(parse_on_small_stack(tex).is_some());
    }
    // 超过上限的部分原样显示为红色文字，未超过上限的部分正常解析。
    // 断言里的 50 来自 `MAX_DEPTH`：第 51 层起未解析，原文保留第 51 至 150 层的反括号。
    let rest = parse_on_small_stack(format!("{}x{}", "{".repeat(150), "}".repeat(150))).unwrap();
    assert_eq!(rest, format!("{}x{}", "{".repeat(50), "}".repeat(150)));
    assert_eq!(
        parse_on_small_stack(format!("{}x{}", "{".repeat(90), "}".repeat(90))),
        None
    );
}
