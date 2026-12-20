//! 排版的测试：折行、标题、表格、任务列表、代码块和链接排出的项。

use super::*;
use crate::math::font::MathFont;
use cpui_render::{FontSet, FontSpec, Renderer};
use std::path::Path;

/// 正文颜色。
const TEXT: Color = Color::hex(0x202020);
/// 语法标记的颜色：与正文不同，用于确认代码已着色。
const TOKEN: Color = Color::hex(0x0000ff);

/// 以宽 `width`（逻辑像素）、正文字号 16 排版 `markdown`，返回各顶层块排出的内容和高度。
fn lay(markdown: &str, width: f32) -> Vec<(Out, f32)> {
    lay_with(markdown, width, &HashMap::new())
}

/// 同 [`lay`]，图片按网址在 `images` 中查找。
fn lay_with(markdown: &str, width: f32, images: &HashMap<PathBuf, ImageSlot>) -> Vec<(Out, f32)> {
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    lay_in(&mut renderer, markdown, width, images, (0.0, 0.0))
}

/// 同 [`lay_with`]，用 `renderer` 的字体排版。
fn lay_in(
    renderer: &mut Renderer,
    markdown: &str,
    width: f32,
    images: &HashMap<PathBuf, ImageSlot>,
    bleed: (f32, f32),
) -> Vec<(Out, f32)> {
    lay_in_with_math_font(renderer, markdown, width, images, bleed, FontKind::Math)
}

/// 同 [`lay_in`]，另指定公式字体。
fn lay_in_with_math_font(
    renderer: &mut Renderer,
    markdown: &str,
    width: f32,
    images: &HashMap<PathBuf, ImageSlot>,
    bleed: (f32, f32),
    math_font: FontKind,
) -> Vec<(Out, f32)> {
    lay_in_with(
        renderer,
        markdown,
        width,
        images,
        bleed,
        math_font,
        &[],
        16.0,
    )
}

/// 同 [`lay_in`]，另指定公式字体的文件组（读 MATH 表用）和正文字号。
#[allow(clippy::too_many_arguments)]
fn lay_in_with(
    renderer: &mut Renderer,
    markdown: &str,
    width: f32,
    images: &HashMap<PathBuf, ImageSlot>,
    bleed: (f32, f32),
    math_font: FontKind,
    math_specs: &[FontSpec],
    base: f32,
) -> Vec<(Out, f32)> {
    let parsed = winc_preview::markdown::parse(markdown);
    let toggled = HashSet::new();
    let mut memo = Memo::default();
    let mut laid = Vec::new();
    renderer.draw(|frame| {
        let accent = Color::hex(0x3574f0);
        let mut cx = Cx {
            code_wrap: true,
            heading_number: None,
            frame,
            base,
            prose: FontKind::Ui,
            math_font,
            math_specs,
            token: &|_| TOKEN,
            surface: Color::hex(0xffffff),
            accent,
            colors: Colors::new(TEXT, Color::hex(0x808080), accent, false),
            dark: false,
            images,
            image_path: &|url| (!images.is_empty()).then(|| PathBuf::from(url)),
            wanted: Vec::new(),
            memo: &mut memo,
            toggled: &toggled,
            text: String::new(),
            chars: 0,
            raw: None,
            cell: None,
            preedit: false,
            line_numbers: false,
            tall: f32::INFINITY,
            repeat: 0,
            toggles: HashMap::new(),
            bleed,
        };
        let env = Env {
            color: TEXT,
            depth: 0,
        };
        for block in &parsed.blocks {
            let mut out = Out::default();
            let flow = cx.block(block, 0.0, 0.0, width, env, &mut out);
            laid.push((out, flow.height));
        }
    });
    laid
}

/// 返回 `out` 中文字项的（基线，字号，颜色，文字）。
fn texts(out: &Out) -> Vec<(f32, f32, Color, String)> {
    out.items
        .iter()
        .filter_map(|item| match item {
            Item::Text {
                baseline,
                font,
                color,
                text,
                ..
            } => Some((*baseline, font.size, *color, text.to_string())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_custom_math_font_uses_its_own_italic_latin_glyphs() {
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    let laid = lay_in_with_math_font(
        &mut renderer,
        "$x$",
        200.0,
        &HashMap::new(),
        (0.0, 0.0),
        FontKind::Custom(2),
    );
    let math = laid
        .iter()
        .flat_map(|(out, _)| out.items.iter())
        .find_map(|item| match item {
            Item::Text { text, font, .. } if font.kind == FontKind::Custom(2) => {
                Some((text.to_string(), font.italic))
            }
            _ => None,
        });

    assert_eq!(math, Some(("x".to_owned(), true)));
}

/// 返回不同基线的个数，即文字的行数。
fn lines(out: &Out) -> usize {
    let mut baselines: Vec<i32> = texts(out).iter().map(|t| t.0.round() as i32).collect();
    baselines.sort_unstable();
    baselines.dedup();
    baselines.len()
}

/// 伸缩箭头的箭身随上下标注中较宽的一个伸长。
#[test]
fn extensible_arrows_stretch_to_the_wider_label() {
    let shaft = |src| {
        let laid = lay(src, 800.0);
        (laid[0].0.items.iter())
            .find_map(|item| match item {
                Item::Path { strokes, .. } => match strokes.first() {
                    Some(Stroke::Line(x1, _, x2, _)) => Some(x2 - x1),
                    _ => None,
                },
                _ => None,
            })
            .unwrap()
    };
    let short = shaft(r"$$\xrightarrow{a}$$");
    assert!(short > 0.0);
    assert!(shaft(r"$$\xrightarrow{abcdefghij}$$") > short);
    assert!(shaft(r"$$\xLeftarrow[abcdefghij]{a}$$") > short);
}

#[test]
fn an_image_caption_is_drawn_under_the_image() {
    let mut images = HashMap::new();
    images.insert(
        PathBuf::from("chart.png"),
        ImageSlot::Ready {
            width: 100,
            height: 50,
            density: 1,
            picture: None,
            pixels: Vec::new(),
            drawing: Vec::new(),
        },
    );
    let markdown = "<figure>\n  <img src=\"chart.png\" alt=\"图\">\n  <figcaption>说明</figcaption>\n</figure>\n";
    let laid = lay_with(markdown, 400.0, &images);
    let (out, height) = &laid[0];
    let image = out.items.iter().find_map(|item| match item {
        Item::Image { rect, .. } => Some(*rect),
        _ => None,
    });
    let caption = out.items.iter().find_map(|item| match item {
        Item::Text { baseline, text, .. } if text.as_ref() == "说明" => Some(*baseline),
        _ => None,
    });
    let (image, caption) = (image.expect("应当画出图片"), caption.expect("应当画出图注"));
    // 图注在图的下方，且块的高度留出了图注的位置。
    assert!(
        caption > image.y + image.h,
        "{caption} <= {}",
        image.y + image.h
    );
    assert!(*height > image.y + image.h);
}

#[test]
fn paragraphs_wrap_to_the_width() {
    let text = "word ".repeat(60);
    let wide = lay(&text, 4000.0);
    let narrow = lay(&text, 200.0);
    assert_eq!(lines(&wide[0].0), 1);
    assert!(lines(&narrow[0].0) > 3, "{}", lines(&narrow[0].0));
    // 行数增加时高度随之增加。
    assert!(narrow[0].1 > wide[0].1 * 3.0);
}

#[test]
fn text_items_end_where_they_are_drawn() {
    // 测试字体中 AV 之间有字距调整，结果不随系统字体变化；其中没有的字回退到系统字体。
    let mut fonts = FontSet::default();
    fonts.ui.insert(
        0,
        FontSpec::Bytes(include_bytes!("../tests/fonts/kerning.ttf")),
    );
    let white = Color::hex(0xffffff);
    let mut renderer = Renderer::offscreen_with(800.0, 600.0, 1.0, white, &fonts).unwrap();
    // 字距、行内代码两侧、样式交界处的标点、折行和硬换行。
    for (markdown, width) in [
        ("AV **bold** `AV` AV", 600.0),
        (
            "AA 带来双重好处——不仅**单块解压时间砍半**，还能并行解压。",
            600.0,
        ),
        ("他说<b>“OK</b>”，**中文**——*English*", 80.0),
        ("中文  \n——English", 600.0),
    ] {
        let laid = lay_in(&mut renderer, markdown, width, &HashMap::new(), (0.0, 0.0));
        renderer.draw(|frame| {
            for item in &laid[0].0.items {
                if let Item::Text {
                    x,
                    baseline,
                    text,
                    font,
                    color,
                    span: Some(span),
                } = item
                {
                    // 下一段从量出的终点开始画：两者不同时文字重叠或留出空隙。
                    let end = text.draw(frame, *font, (*x, *baseline), *color, frame.bounds());
                    let measured = x + span.advances.iter().sum::<f32>();
                    assert!(
                        (end - measured).abs() < 0.01,
                        "{markdown}：{text:?} 画到 {end}，量出 {measured}"
                    );
                }
            }
        });
    }
}

#[test]
fn punctuation_follows_the_whole_sentence_across_styles() {
    // （Markdown，标点所在的整句）：硬换行之后的文字自成一句。
    for (markdown, sentence) in [
        ("**中文**——English", "中文——English"),
        ("中文<b>——</b>English", "中文——English"),
        ("他说<b>“OK</b>”", "他说“OK”"),
        ("中文  \n——English", "——English"),
    ] {
        let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
        let laid = lay_in(&mut renderer, markdown, 600.0, &HashMap::new(), (0.0, 0.0));
        renderer.draw(|frame| {
            for item in &laid[0].0.items {
                let Item::Text {
                    text,
                    font,
                    span: Some(span),
                    ..
                } = item
                else {
                    continue;
                };
                if !text.contains(['—', '“', '”']) {
                    continue;
                }
                let at = sentence.find(&**text).unwrap();
                let expected = frame.advances_in(*font, sentence, at..at + text.len());
                let same = span.advances.len() == expected.len()
                    && span
                        .advances
                        .iter()
                        .zip(&expected)
                        .all(|(a, b)| (a - b).abs() < 0.01);
                assert!(
                    same,
                    "{markdown}：{text:?} {:?} != {expected:?}",
                    span.advances
                );
            }
        });
    }
}

#[test]
fn headings_are_larger_than_body_text_and_record_anchors() {
    let laid = lay("# Getting Started\n\nbody\n", 600.0);
    let (heading, body) = (&laid[0].0, &laid[1].0);
    assert!(texts(heading)[0].1 > texts(body)[0].1);
    assert_eq!(heading.anchors.len(), 1);
    assert_eq!(heading.anchors[0].0, "getting-started");
    assert!(body.anchors.is_empty());
}

#[test]
fn tables_wider_than_the_text_scroll_sideways() {
    let cell = "a-long-unbreakable-cell-value";
    let row = format!("| {} |\n", [cell; 8].join(" | "));
    let rule = format!("|{}\n", "---|".repeat(8));
    let laid = lay(&format!("{row}{rule}{row}"), 300.0);
    assert_eq!(laid[0].0.scrolls.len(), 1);
    assert!(laid[0].0.scrolls[0].max() > 0.0);
}

#[test]
fn task_list_items_have_checkboxes() {
    let laid = lay("- [x] done\n- [ ] todo\n", 600.0);
    let checks: Vec<bool> = laid[0]
        .0
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Check { checked, .. } => Some(*checked),
            _ => None,
        })
        .collect();
    assert_eq!(checks, [true, false]);
}

#[test]
fn code_blocks_keep_their_text_and_are_highlighted() {
    let laid = lay("```rust\nfn main() {}\n```\n", 600.0);
    let out = &laid[0].0;
    let code = out.items.iter().find_map(|item| match item {
        Item::Code { text, diagram, .. } => Some((text.to_string(), *diagram)),
        _ => None,
    });
    let (text, diagram) = code.expect("代码块排出一个 `Item::Code`");
    assert!(text.contains("fn main() {}"), "{text:?}");
    assert!(!diagram);
    // 关键字按语法标记的颜色绘制。
    assert!(texts(out).iter().any(|t| t.2 == TOKEN));
}

#[test]
fn the_code_of_a_fenced_block_is_the_text_between_its_fences() {
    assert_eq!(
        fenced_code_in("```rust\nfn a() {}\n\nfn b() {}\n```", 0),
        "fn a() {}\n\nfn b() {}"
    );
    // 还没有结尾围栏：到末尾为止。
    assert_eq!(fenced_code_in("```\nlet x = 1;", 0), "let x = 1;");
    for empty in ["```", "```\n```", "```\n"] {
        assert_eq!(fenced_code_in(empty, 0), "", "{empty:?}");
    }
}

#[test]
fn links_cover_their_text() {
    let laid = lay("see [the site](https://example.com) for more\n", 600.0);
    let link = laid[0].0.items.iter().find_map(|item| match item {
        Item::Link { rect, url, .. } => Some((*rect, url.to_string())),
        _ => None,
    });
    let (rect, url) = link.expect("链接排出一个 `Item::Link`");
    assert_eq!(url, "https://example.com");
    assert!(rect.w > 0.0 && rect.h > 0.0);
}

#[test]
fn emoji_sequences_are_laid_out_as_one_piece() {
    let spans = |out: &Out| -> Vec<(String, Vec<f32>)> {
        out.items
            .iter()
            .filter_map(|item| match item {
                Item::Text { text, span, .. } => {
                    Some((text.to_string(), span.as_ref()?.advances.to_vec()))
                }
                _ => None,
            })
            .collect()
    };
    let family = "👨\u{200d}👩\u{200d}👧";
    for (markdown, unit) in [
        (format!("a {family} b"), family),
        ("a 👍\u{1f3fd} b".to_owned(), "👍\u{1f3fd}"),
        ("a ⚠\u{fe0f} b".to_owned(), "⚠\u{fe0f}"),
        (format!("```\na {family} b\n```"), family),
    ] {
        let laid = lay(&markdown, 600.0);
        let found = spans(&laid[0].0);
        let (text, advances) = found.iter().find(|(text, _)| text.contains(unit)).unwrap();
        assert_eq!(advances.len(), text.chars().count(), "{markdown:?}");
        // 序列的宽度记在第一个字符上，其余字符为 0；没有 emoji 字体时各字符仍有自己的宽度，
        // 不做比较。
        let at = text[..text.find(unit).unwrap()].chars().count();
        let members = &advances[at + 1..at + unit.chars().count()];
        if members.iter().all(|&w| w == 0.0) {
            assert!(advances[at] > 0.0, "{markdown:?}");
        }
    }
    // 很窄时在序列前后折行，序列中间不折：每一行的文字要么含整个序列，要么不含其中的字符。
    let laid = lay(&format!("word {family} word {family} word"), 40.0);
    for (_, _, _, text) in texts(&laid[0].0) {
        let inside = text.chars().filter(|c| family.contains(*c)).count();
        assert!(inside % family.chars().count() == 0, "{text:?}");
    }
}

/// 预览很窄时图的字号停在下限，不再随宽度缩小：虚线的线段长度随字号缩小，线段数随之暴增。
#[test]
fn narrow_previews_keep_diagram_strokes_bounded() {
    let source = "```mermaid\nsequenceDiagram\n\
        autonumber\n\
        participant 前端\n\
        participant Frontend\n\
        participant API\n\
        前端->>Frontend: json入参\n\
        Frontend->>API: 原始入参\n\
        API-->>Frontend: 返回，结果（新版）\n\
        Frontend-->>前端: json数据\n\
        ```\n";
    let laid = lay(source, 1.0);
    let strokes: usize = (laid[0].0.items.iter())
        .map(|item| match item {
            Item::Path { strokes, .. } => strokes.len(),
            _ => 0,
        })
        .sum();
    assert!((1..1_000).contains(&strokes), "{strokes} strokes");
}

/// 状态图中往返和并排的连线上的文字不重叠。
#[test]
fn edge_labels_do_not_overlap() {
    let source = "```mermaid\nstateDiagram-v2\n\
        [*] --> queued: 提交通过校验\n\
        [*] --> succeeded: 输入与通过验收的旧任务完全相同（复用结果）\n\
        queued --> running: worker 领取（没有租约）\n\
        running --> queued: 租约过期（worker 失联），重试次数未用完\n\
        queued --> canceled: 取消\n\
        running --> canceled: 心跳发现取消，终止 pi 容器\n\
        queued --> failed: 排队超过截止时间（expired）\n\
        running --> succeeded: 有结果（passed 或 degraded）\n\
        running --> failed: 拿不出结果（input_error / refused / system_error）\n\
        canceled --> [*]\nsucceeded --> [*]\nfailed --> [*]\n```\n";
    let laid = lay(source, 900.0);
    // 按字号估算文字宽度：汉字为一个字号，其余字符为半个字号。
    let boxes: Vec<(String, Rect)> = laid[0]
        .0
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Text {
                x,
                baseline,
                text,
                font,
                ..
            } => {
                let size = font.size;
                let w: f32 = text
                    .chars()
                    .map(|c| if c.is_ascii() { size * 0.5 } else { size })
                    .sum();
                Some((
                    text.to_string(),
                    Rect::new(*x, baseline - size * 0.8, w, size),
                ))
            }
            _ => None,
        })
        .collect();
    assert!(boxes.iter().any(|(t, _)| t.contains("领取")), "{boxes:?}");
    for (i, (a, ra)) in boxes.iter().enumerate() {
        for (b, rb) in &boxes[i + 1..] {
            let r = ra.inset(1.0, 1.0).intersect(rb.inset(1.0, 1.0));
            assert!(r.w <= 0.0 || r.h <= 0.0, "「{a}」和「{b}」重叠");
        }
    }
}

/// 回归：行内代码排在行尾、整段换到下一行时，开头的留白留在上一行，画成一块空的底色。
#[test]
fn inline_code_moves_to_the_next_line_with_its_padding() {
    let markdown =
        "修复分支：`fix/review-findings`（自 `perf/large-file-loading` 拉出，十个提交，未推送）";
    for width in (160..520).step_by(4) {
        let laid = lay(markdown, width as f32);
        let fills = laid[0].0.items.iter().filter_map(|item| match item {
            Item::Fill { rect, .. } => Some(*rect),
            _ => None,
        });
        for rect in fills {
            assert!(rect.w > 8.0, "宽 {width} 时有一块空的代码底色：{rect:?}");
        }
    }
}

#[test]
fn drift_moves_positions_after_the_first_edit() {
    // 在第 10 个字节处插入 3 个字节。
    let drift = Drift { from: 10, delta: 3 };
    assert_eq!(drift.moved(9), 9);
    assert_eq!(drift.moved(10), 13);
    assert_eq!(drift.moved_start(10), 10);
    assert_eq!(drift.moved_start(11), 14);
    // 删去第 10 至 15 个字节：其中的位置落在改动处。
    let drift = Drift {
        from: 10,
        delta: -5,
    };
    assert_eq!(drift.moved(12), 10);
    assert_eq!(drift.moved(20), 15);
    // 顶层块的起点在改动之后时整块移动，块内的相对位置不变。
    assert_eq!(drift.within(4), Drift { from: 6, delta: -5 });
    assert_eq!(drift.within(11), Drift::NONE);
    assert_eq!(Drift::NONE.moved(usize::MAX - 1), usize::MAX - 1);
}

#[test]
fn a_live_cell_hides_its_padding_and_shows_typed_spaces() {
    fn shown(segment: &str, caret: usize) -> Option<&str> {
        table::cell_content(segment, caret).map(|range| &segment[range])
    }
    // 光标在边距中或文字中：只显示文字。
    assert_eq!(shown(" 甲 ", 0), Some("甲"));
    assert_eq!(shown(" 甲 ", 1), Some("甲"));
    assert_eq!(shown(" 甲 ", 5), Some("甲"));
    // 在末尾输入的空格显示到光标为止。
    assert_eq!(shown(" 甲   ", 5), Some("甲 "));
    assert_eq!(shown(" 甲   ", 4), Some("甲"));
    // 在开头输入的空格在光标位于开头的空白中时显示。
    assert_eq!(shown("   甲 ", 3), Some("  甲"));
    assert_eq!(shown("   甲 ", 6), Some("甲"));
    // 没有边距、全为空白。
    assert_eq!(shown("甲", 0), Some("甲"));
    assert_eq!(shown("   ", 1), None);
}

/// 返回 `out` 中文字项的（左端，文字）。
fn placed(out: &Out) -> Vec<(f32, String)> {
    out.items
        .iter()
        .filter_map(|item| match item {
            Item::Text { x, text, .. } => Some((*x, text.to_string())),
            _ => None,
        })
        .collect()
}

#[test]
fn text_after_shaped_scripts_starts_where_the_shaped_text_ends() {
    let mut renderer = Renderer::offscreen(10.0, 10.0, 1.0, Color::hex(0xffffff)).unwrap();
    for lead in ["किताब पढ़ो ", "สวัสดีครับ ", "e\u{301}te\u{301} "]
    {
        let laid = lay(&format!("{lead}**x**"), 800.0);
        let items = placed(&laid[0].0);
        let bold = items
            .iter()
            .find(|(_, text)| text == "x")
            .expect("粗体的 x");
        let mut width = 0.0;
        renderer.draw(|frame| width = frame.measure(Font::ui(16.0), lead));
        assert!(
            (bold.0 - width).abs() < 0.01,
            "{lead}：{} ≠ {width}",
            bold.0
        );
    }
}

#[test]
fn wrapped_thai_lines_start_on_a_consonant() {
    // 泰文的词之间不写空格，只能强制断行；元音符号和声调符号不放在行首。
    let laid = lay(&"กี่ที่นี่".repeat(30), 120.0);
    let lines: Vec<String> = placed(&laid[0].0)
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    assert!(lines.len() > 3, "{lines:?}");
    for line in &lines {
        let first = line.chars().next().unwrap();
        assert!(matches!(first, 'ก' | 'ท' | 'น'), "{line}");
    }
    assert_eq!(lines.concat(), "กี่ที่นี่".repeat(30));
}

#[test]
fn thai_paragraphs_wrap_between_words() {
    let laid = lay(&"สวัสดีครับ".repeat(20), 150.0);
    let lines: Vec<String> = placed(&laid[0].0)
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    assert!(lines.len() > 3, "{lines:?}");
    for line in &lines {
        assert!(
            line.starts_with("สวัสดี") || line.starts_with("ครับ"),
            "{line}"
        );
    }
}

/// 整段中截取，画出的终点与量出的宽度一致，光标能到达行尾。
#[test]
fn split_text_ends_where_it_was_measured() {
    let text = "追踪（（tracing））：记录每次调用 🔍 追踪（（tracing））：记录";
    for markdown in [text.to_owned(), format!("```\n{text}\n```")] {
        let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
        let laid = lay_in(&mut renderer, &markdown, 150.0, &HashMap::new(), (0.0, 0.0));
        let mut pieces = 0;
        renderer.draw(|frame| {
            for item in &laid[0].0.items {
                if let Item::Text {
                    x,
                    baseline,
                    text,
                    font,
                    span: Some(span),
                    ..
                } = item
                {
                    let end = text.draw(frame, *font, (*x, *baseline), TEXT, frame.bounds());
                    let measured = x + span.advances.iter().sum::<f32>();
                    assert!((end - measured).abs() < 0.01, "{markdown}: {:?}", &**text);
                    pieces += 1;
                }
            }
        });
        assert!(pieces > 2, "{markdown}");
    }
}

/// 公式字号：正文 16 乘上 math 模块的 SCALE（1.1）。
const MATH_SIZE: f32 = 16.0 * 1.1;

/// 分数线：画成一条 `Item::Rule`（粗细来自公式字体，见下面的 MATH 表测试），宽盖住
/// 分子、分母的文字。
#[test]
fn fraction_bar_is_drawn_as_a_rule_and_covers_the_content() {
    for scale in [1.0, 2.0] {
        let fonts = FontSet::default();
        let mut renderer =
            Renderer::offscreen_with(800.0, 600.0, scale, Color::hex(0xffffff), &fonts).unwrap();
        // 只有 display 公式：块里的文字项就都是分子、分母，便于断言盖住。
        for md in ["$$\\frac{a}{b}$$", "$$\\frac{aaaa}{bbbb}$$"] {
            let laid = lay_in(&mut renderer, md, 600.0, &HashMap::new(), (0.0, 0.0));
            let items = &laid[0].0.items;
            let bars: Vec<(Rect, f32)> = items
                .iter()
                .filter_map(|i| match i {
                    Item::Rule {
                        rect, thickness, ..
                    } => Some((*rect, *thickness)),
                    _ => None,
                })
                .collect();
            assert_eq!(bars.len(), 1, "{md}（scale {scale}）：应只有一条分数线");
            let (bar, thickness) = bars[0];
            assert_eq!(bar.h, thickness, "{md}：Rule 的粗细就是范围的高度");
            let texts: Vec<(f32, Font, String)> = items
                .iter()
                .filter_map(|i| match i {
                    Item::Text { x, text, font, .. } => Some((*x, *font, text.to_string())),
                    _ => None,
                })
                .collect();
            assert!(texts.len() >= 2, "{md}：应有分子、分母的文字项");
            renderer.draw(|frame| {
                for (x, font, text) in &texts {
                    let w = frame.measure(*font, text);
                    assert!(
                        bar.x <= *x + 0.01 && bar.right() >= x + w - 0.01,
                        "{md}：分数线 [{:.1}, {:.1}] 盖不住 {text:?}（[{x:.1}, {:.1}]）",
                        bar.x,
                        bar.right(),
                        x + w
                    );
                }
            });
        }
        // 行内公式里分数线同样是一条 Rule。
        let laid = lay_in(
            &mut renderer,
            "$x + \\frac{a}{b}$",
            600.0,
            &HashMap::new(),
            (0.0, 0.0),
        );
        let bars: Vec<f32> = laid[0]
            .0
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Rule { thickness, .. } => Some(*thickness),
                _ => None,
            })
            .collect();
        assert_eq!(bars.len(), 1);
        assert!(bars[0] > 0.0, "行内分数线粗细 {:.2}", bars[0]);
    }
}

/// 比内容高的括号画成矢量描边：线宽固定（不随高度变粗变宽）；不比内容高时仍用原来的字。
#[test]
fn stretched_delimiters_are_vector_strokes_not_scaled_glyphs() {
    // 双层分式：括号比字高很多。
    let laid = lay("$$\\left(\\frac{\\frac{a}{b}}{c}\\right)$$", 600.0);
    let items = &laid[0].0.items;
    let paths: Vec<(Rect, f32)> = items
        .iter()
        .filter_map(|i| match i {
            Item::Path { rect, width, .. } => Some((*rect, *width)),
            _ => None,
        })
        .collect();
    assert_eq!(
        paths.len(),
        2,
        "左右括号都应画成描边，画成了 {} 条",
        paths.len()
    );
    for (rect, width) in &paths {
        // scale = 1：线宽固定，不随高度放大。
        assert!(
            *width <= MATH_SIZE * 0.15,
            "描边线宽 {width} 不应随高度放大"
        );
        assert!(
            rect.w / rect.h < 0.4,
            "括号太宽：宽 {:.1} / 高 {:.1}",
            rect.w,
            rect.h
        );
    }
    // 没有被放大的字形（原来会把括号字形放大到 2.2 倍，又宽又粗）。
    assert!(
        items
            .iter()
            .all(|i| !matches!(i, Item::Text { font, .. } if font.size > MATH_SIZE * 1.01)),
        "不应有放大的括号字形"
    );
    // 内容矮时括号仍是原来的字。
    let laid = lay("$$\\left(x\\right)$$", 600.0);
    let parens: Vec<f32> = laid[0]
        .0
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Text { text, font, .. } if text.as_ref() == "(" || text.as_ref() == ")" => {
                Some(font.size)
            }
            _ => None,
        })
        .collect();
    assert_eq!(parens.len(), 2, "{parens:?}");
    assert!(parens.iter().all(|&s| s <= MATH_SIZE * 1.01), "{parens:?}");
}

/// `\\[<dimensión>]`：额外行距加在正常行距上，`\\[1em]` 正好多 1 em（公式字号），
/// 负值和绝对单位也按换算生效。
#[test]
fn line_break_dimension_adds_the_requested_space_between_rows() {
    let height = |md: &str| lay(md, 600.0)[0].1;
    let plain = height("$$\\begin{aligned} a &= b \\\\ &= c \\end{aligned}$$");
    let em = height("$$\\begin{aligned} a &= b \\\\[1em] &= c \\end{aligned}$$");
    let neg = height("$$\\begin{aligned} a &= b \\\\[-0.5em] &= c \\end{aligned}$$");
    let pt = height("$$\\begin{aligned} a &= b \\\\[12pt] &= c \\end{aligned}$$");
    let bare = height("$$a \\\\ b$$");
    let bare_em = height("$$a \\\\[1em] b$$");
    // aligned 是 display 层级，这一层的 1 em = 公式字号。
    assert!(
        (em - plain - MATH_SIZE).abs() < 1.0,
        "\\\\[1em] 应比普通 \\\\ 多 {MATH_SIZE}px：{:.1}",
        em - plain
    );
    assert!(
        (neg - plain + 0.5 * MATH_SIZE).abs() < 1.0,
        "\\\\[-0.5em] 应少 {:.1}px：{:.1}",
        0.5 * MATH_SIZE,
        neg - plain
    );
    assert!(
        (pt - plain - 16.0).abs() < 1.0,
        "\\\\[12pt] 应多 16px（1pt = 4/3px）：{:.1}",
        pt - plain
    );
    // 公式外的多行（排成表格）也一样。
    assert!(
        (bare_em - bare - MATH_SIZE).abs() < 1.0,
        "公式外的 \\\\[1em] 应多 {MATH_SIZE}px：{:.1}",
        bare_em - bare
    );
}

/// 这台机器上带 MATH 表的数学字体；没有时按字体缺省的做法跳过。
const NOTO_MATH: &str = "/usr/share/fonts/noto/NotoSansMath-Regular.ttf";

/// 排一条 display 的积分公式（用 Noto Sans Math），返回排出来的项。
fn lay_integral(markdown: &str) -> Vec<Item> {
    let specs = [FontSpec::Path(NOTO_MATH.into())];
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    let laid = lay_in_with(
        &mut renderer,
        markdown,
        600.0,
        &HashMap::new(),
        (0.0, 0.0),
        FontKind::Math,
        &specs,
        16.0,
    );
    laid[0].0.items.clone()
}

/// 文字在公式字体里的墨迹范围：基线上下各多少像素。
fn ink_around(renderer: &mut Renderer, font: Font, text: &str) -> (f32, f32) {
    let mut out = (0.0f32, 0.0f32);
    renderer.draw(|frame| {
        for c in text.chars() {
            if let Some((above, below)) = frame.ink(font, c) {
                out.0 = out.0.max(above);
                out.1 = out.1.max(below);
            }
        }
    });
    out
}

/// 布局里的一个大运算符字形。
struct GlyphItem {
    /// 字体文件。
    path: PathBuf,
    /// 字形编号。
    gid: u16,
    /// 字号。
    size: f32,
    /// 基线（块内坐标）。
    baseline: f32,
    /// 起点（块内坐标）。
    x: f32,
}

/// 布局里的一个文字项。
struct TextItem {
    /// 横坐标（块内坐标）。
    x: f32,
    /// 基线（块内坐标）。
    baseline: f32,
    /// 字号。
    size: f32,
    /// 文字。
    text: String,
}

/// 排出来的积分公式：大运算符的字形、上下标和被积函数。
struct Integral {
    /// 运算符的字形。
    glyph: GlyphItem,
    /// 上标。
    sup: TextItem,
    /// 下标。
    sub: TextItem,
    /// 被积函数。
    body: TextItem,
}

/// 在排出来的项里找积分公式的各部分：`sup` 和 `sub` 是上下标的文字，`body` 是被积函数。
fn find_integral(items: &[Item], sup: &str, sub: &str, body: &str) -> Integral {
    let glyph = items
        .iter()
        .find_map(|i| match i {
            Item::Glyph {
                path,
                gid,
                size,
                baseline,
                x,
                ..
            } => Some(GlyphItem {
                path: path.clone(),
                gid: *gid,
                size: *size,
                baseline: *baseline,
                x: *x,
            }),
            _ => None,
        })
        .expect("display 的大运算符应画成字形");
    let text = |needle: &str| {
        items
            .iter()
            .find_map(|i| match i {
                Item::Text {
                    x,
                    baseline,
                    text,
                    font,
                    ..
                } if text.as_ref() == needle => Some(TextItem {
                    x: *x,
                    baseline: *baseline,
                    size: font.size,
                    text: text.to_string(),
                }),
                _ => None,
            })
            .unwrap_or_else(|| {
                let all: Vec<String> = items
                    .iter()
                    .filter_map(|i| match i {
                        Item::Text { text, .. } => Some(text.to_string()),
                        _ => None,
                    })
                    .collect();
                panic!("应有文字 {needle}；排出来的是：{all:?}")
            })
    };
    Integral {
        glyph,
        sup: text(sup),
        sub: text(sub),
        body: text(body),
    }
}

/// display 的 `∫` 用字体 MATH 表里的纵向变体：高度不小于 `DisplayOperatorMinHeight`，
/// 按原字号画（不放大）。
#[test]
fn display_integral_uses_the_math_vertical_variant() {
    if !Path::new(NOTO_MATH).exists() {
        return;
    }
    let Some(font) = MathFont::open(&FontSpec::Path(NOTO_MATH.into())) else {
        return;
    };
    let min = font
        .params
        .display_operator_min_height
        .expect("Noto Sans Math 有 DisplayOperatorMinHeight");
    let items = lay_integral("$$\\int_0^2 1$$");
    let integral = find_integral(&items, "2", "0", "1");
    // El glifo dibujado es la variante vertical que cumple la altura mínima.
    let variants = font.variants('∫');
    let expected = variants
        .iter()
        .find(|v| v.height >= min)
        .expect("∫ 应有够高的纵向变体");
    assert_eq!(integral.glyph.gid, expected.gid, "应画高度够大的那个变体");
    // Su tinta llega a la altura mínima.
    let (_, _, _, height) = font.ink(integral.glyph.gid).expect("变体有墨迹");
    assert!(height >= min - 0.001, "变体的高 {height} 应不小于 {min} em");
    // El tamaño es el de la fórmula: la variante se dibuja a su tamaño, sin escalar.
    assert!(
        (integral.glyph.size - MATH_SIZE).abs() < 0.01,
        "变体应按 {MATH_SIZE} 画，不是放大：{}",
        integral.glyph.size
    );
}

/// display 的积分号旁边，上下标都贴着运算符的墨迹：左边离墨迹的边不到 0,15 em。
///
/// La fuente con MATH 表 y kerns pone el límite en el avance del glifo; Noto Sans Math
/// no trae `MathKernInfo`, así que el límite se pega al borde de la tinta en su franja.
#[test]
fn integral_limits_hug_the_ink_of_the_operator() {
    if !Path::new(NOTO_MATH).exists() {
        return;
    }
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    for (op, sup_tex, sup, sub) in [
        ("\\int", "\\infty", "∞", "0"),
        ("\\oint", "C", "𝐶", "0"),
        ("\\iint", "D", "𝐷", "0"),
    ] {
        let items = lay_integral(&format!("$${op}_{{{sub}}}^{{{sup_tex}}}1$$"));
        let integral = find_integral(&items, sup, sub, "1");
        let size = integral.glyph.size;
        let Some(font) = MathFont::open(&FontSpec::Path(integral.glyph.path.clone())) else {
            continue;
        };
        for (limit, above) in [(&integral.sup, true), (&integral.sub, false)] {
            // La franja del límite, en el sistema del glifo del operador.
            let (asc, desc) = ink_around(
                &mut renderer,
                Font::new(FontKind::Math, limit.size),
                &limit.text,
            );
            let top = (limit.baseline - asc - integral.glyph.baseline) / size;
            let bottom = (limit.baseline + desc - integral.glyph.baseline) / size;
            let edge = font
                .ink_right_in_band(integral.glyph.gid, top, bottom)
                .unwrap_or_else(|| panic!("{op} 的{} 那一段没有墨迹", limit.text));
            // El borde izquierdo del límite, desde el origen del glifo.
            let left = (limit.x - integral.glyph.x) / size;
            assert!(
                (left - edge).abs() < 0.15,
                "{op} 的{} 应贴着墨迹（边在 {edge:.3} em，落在 {left:.3} em）",
                if above { "上标" } else { "下标" }
            );
        }
    }
}

/// 带上下标的积分号后面，被积函数紧接着开始：离运算符盒子的右边不到 0,2 em。
///
/// El ancho de la caja lleva el `SpaceAfterScript` de la fuente; después va el espacio
/// fino de la categoría (operador → 普通项).
#[test]
fn the_integrand_starts_right_after_the_limits() {
    if !Path::new(NOTO_MATH).exists() {
        return;
    }
    let Some(font) = MathFont::open(&FontSpec::Path(NOTO_MATH.into())) else {
        return;
    };
    let after = font.params.space_after_script.unwrap_or(0.04);
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    let items = lay_integral("$$\\int_0^\\infty 1$$");
    let integral = find_integral(&items, "∞", "0", "1");
    let size = integral.glyph.size;
    // El borde derecho del último límite (el de la tinta, con su ancho).
    let mut right = 0.0f32;
    for limit in [&integral.sup, &integral.sub] {
        let mut width = 0.0f32;
        renderer.draw(|frame| {
            width = frame.measure(Font::new(FontKind::Math, limit.size), &limit.text);
        });
        right = right.max(limit.x + width);
    }
    // Y el integrando.
    let gap = (integral.body.x - right) / size;
    assert!(
        gap < 0.2 + after,
        "被积函数应紧跟上限（离 {} em 的边 {} em）",
        right / size,
        gap
    );
}

/// Noto Sans Math 的 MATH 表给出分数线粗细 0.071 em：`Item::Rule` 的 thickness 就是
/// 0.071 × 公式字号，不是后备的 0.04 em。
#[test]
fn fraction_bar_uses_the_math_table_thickness() {
    if !Path::new(NOTO_MATH).exists() {
        return;
    }
    let specs = [FontSpec::Path(NOTO_MATH.into())];
    for scale in [1.0, 2.0] {
        for base in [14.0, 20.0] {
            let fonts = FontSet::default();
            let mut renderer =
                Renderer::offscreen_with(800.0, 600.0, scale, Color::hex(0xffffff), &fonts)
                    .unwrap();
            let laid = lay_in_with(
                &mut renderer,
                "$$\\frac{a}{b}$$",
                600.0,
                &HashMap::new(),
                (0.0, 0.0),
                FontKind::Math,
                &specs,
                base,
            );
            let rules: Vec<f32> = laid[0]
                .0
                .items
                .iter()
                .filter_map(|i| match i {
                    Item::Rule { thickness, .. } => Some(*thickness),
                    _ => None,
                })
                .collect();
            assert_eq!(rules.len(), 1, "base {base}：应只有一条分数线");
            let size = base * 1.1;
            let expected = 0.071 * size;
            assert!(
                (rules[0] - expected).abs() < 0.01 * size,
                "scale {scale}、base {base}：分数线粗细 {:.3} 应为 MATH 表的 {expected:.3}",
                rules[0]
            );
        }
    }
}

/// El `\partial` sale de la fuente elegida si la tiene; si no, de la de respaldo.
#[test]
fn the_partial_falls_back_only_when_the_chosen_font_lacks_it() {
    let Some(partial) = MathFont::open(&FontSpec::Name(crate::math::PARTIAL_FONT.to_owned()))
    else {
        return; // 没装后备字体：没有可测的。
    };
    // Una fuente sin ∂ (Patrick Hand): el ∂ sale del contorno de la de respaldo.
    const PATRICK_HAND: &str = "/usr/local/share/fonts/p/PatrickHand_Regular.ttf";
    if Path::new(PATRICK_HAND).exists() {
        let specs = [FontSpec::Path(PATRICK_HAND.into())];
        let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
        let laid = lay_in_with(
            &mut renderer,
            "$$\\partial x$$",
            600.0,
            &HashMap::new(),
            (0.0, 0.0),
            FontKind::Math,
            &specs,
            16.0,
        );
        let paths: Vec<PathBuf> = laid[0]
            .0
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Glyph { path, .. } => Some(path.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            paths,
            vec![partial.path.clone()],
            "没有 ∂ 的字体应用后备字体画 ∂"
        );
    }
    // Noto Sans Math 有 ∂: sale como texto de la fuente elegida, no de la de respaldo.
    if Path::new(NOTO_MATH).exists() {
        let specs = [FontSpec::Path(NOTO_MATH.into())];
        let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
        let laid = lay_in_with(
            &mut renderer,
            "$$\\partial x$$",
            600.0,
            &HashMap::new(),
            (0.0, 0.0),
            FontKind::Math,
            &specs,
            16.0,
        );
        assert!(
            laid[0]
                .0
                .items
                .iter()
                .all(|item| !matches!(item, Item::Glyph { .. })),
            "有 ∂ 的字体不该换字体画"
        );
        assert!(
            laid[0].0.items.iter().any(|item| matches!(
                item,
                Item::Text { text, .. } if text.as_ref() == "∂"
            )),
            "应有基准字体的 ∂ 文字项"
        );
    }
}

/// 没有 MATH 表的字体（手写体的 `post` 下划线粗细只是 0,005 em 的占位值）：
/// 分数线按字体的笔画粗细画，不按那个占位值。
#[test]
fn the_fraction_rule_follows_the_font_strokes_without_a_math_table() {
    const EXCALIFONT: &str = "/home/valrm/.local/share/fonts/excalifont/Excalifont-Regular.ttf";
    if !Path::new(EXCALIFONT).exists() {
        return;
    }
    let Some(font) = MathFont::open(&FontSpec::Path(EXCALIFONT.into())) else {
        return;
    };
    assert!(!font.has_math(), "Excalifont 没有 MATH 表，正要测这个");
    let post = font.underline_thickness.unwrap_or(1.0);
    assert!(
        post < 0.02,
        "Excalifont 的 post 下划线粗细 {post} 应是占位值"
    );
    let stem_em = font
        .glyph_id('l')
        .and_then(|gid| font.stem_thickness(gid))
        .expect("l 有笔画");
    let specs = [FontSpec::Path(EXCALIFONT.into())];
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    let laid = lay_in_with(
        &mut renderer,
        "$$\\frac{a}{b}$$",
        600.0,
        &HashMap::new(),
        (0.0, 0.0),
        FontKind::Math,
        &specs,
        16.0,
    );
    let thickness: Vec<f32> = laid[0]
        .0
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Rule { thickness, .. } => Some(*thickness),
            _ => None,
        })
        .collect();
    assert_eq!(thickness.len(), 1, "应有一条分数线：{thickness:?}");
    let expected = stem_em * MATH_SIZE;
    assert!(
        (thickness[0] - expected).abs() < 0.01 * MATH_SIZE,
        "分数线粗细 {} 应按笔画粗细 {expected:.3}，不是占位值 {}",
        thickness[0],
        post * MATH_SIZE
    );
}

/// 高括号描边的粗细是字体里竖笔画的粗细（量「l」的笔画，不是它的外框宽度），
/// 与分数线粗细（0.071 em）不同。
#[test]
fn delimiter_stroke_uses_the_tall_stem_thickness() {
    if !Path::new(NOTO_MATH).exists() {
        return;
    }
    let Some(font) = MathFont::open(&FontSpec::Path(NOTO_MATH.into())) else {
        return;
    };
    let gid = font.glyph_id('l').expect("Noto Sans Math 有 l");
    let stem_em = font.stem_thickness(gid).expect("l 有笔画");
    let specs = [FontSpec::Path(NOTO_MATH.into())];
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    let laid = lay_in_with(
        &mut renderer,
        "$$\\left(\\frac{\\frac{a}{b}}{c}\\right)$$",
        600.0,
        &HashMap::new(),
        (0.0, 0.0),
        FontKind::Math,
        &specs,
        16.0,
    );
    let paths: Vec<f32> = laid[0]
        .0
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Path { width, .. } => Some(*width),
            _ => None,
        })
        .collect();
    assert_eq!(paths.len(), 2, "左右括号都应画成描边：{paths:?}");
    let size = MATH_SIZE;
    let stem = stem_em * size;
    for width in &paths {
        assert!(
            (*width - stem).abs() < 0.01 * size,
            "描边线宽 {width} 应为 l 的笔画粗细 {stem:.3}"
        );
    }
    // 竖线的粗细与分数线（0.071 em）确实不同，测的不是一个值。
    assert!(
        (stem_em - 0.071).abs() > 0.01,
        "l 的笔画粗细 {stem_em} 应与分数线粗细（0.071 em）可区分"
    );
}

/// 「l」的外框很宽的字体（手写体的弯钩）：括号和竖线的描边仍然按笔画粗细画，
/// 不按外框宽度画（否则会粗三倍）。
#[test]
fn a_wide_l_does_not_make_the_delimiters_thick() {
    const PATRICK_HAND: &str = "/usr/local/share/fonts/p/PatrickHand_Regular.ttf";
    if !Path::new(PATRICK_HAND).exists() {
        return;
    }
    let Some(font) = MathFont::open(&FontSpec::Path(PATRICK_HAND.into())) else {
        return;
    };
    let gid = font.glyph_id('l').expect("Patrick Hand 有 l");
    let (x_min, _, box_width, _) = font.ink(gid).expect("l 有轮廓");
    assert!(x_min >= 0.0, "Patrick Hand 的 l 应有墨迹");
    let stem_em = font.stem_thickness(gid).expect("l 有笔画");
    // 外框宽，笔画窄：两者差得很远，正是这个坑。
    assert!(
        box_width > stem_em * 2.0,
        "Patrick Hand 的 l 外框 {box_width} 应比笔画 {stem_em} 宽得多"
    );
    let specs = [FontSpec::Path(PATRICK_HAND.into())];
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    let laid = lay_in_with(
        &mut renderer,
        "$$\\left|\\frac{a}{b}\\right|$$",
        600.0,
        &HashMap::new(),
        (0.0, 0.0),
        FontKind::Math,
        &specs,
        16.0,
    );
    let paths: Vec<f32> = laid[0]
        .0
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Path { width, .. } => Some(*width),
            _ => None,
        })
        .collect();
    assert_eq!(paths.len(), 2, "两根竖线都应画成描边：{paths:?}");
    let expected = stem_em * MATH_SIZE;
    for width in &paths {
        assert!(
            (*width - expected).abs() < 0.01 * MATH_SIZE,
            "描边线宽 {width} 应为 l 的笔画粗细 {expected:.3}，不是外框 {box_width:.3}"
        );
    }
}

/// 没有哪条线比它的理论粗细多出半个设备像素：scale 1、2，字号 14、20 都查一遍。
///
/// 各条线的理论值按字体的 MATH 表和 `post` 算：分数线、上划线、下划线是各自的常数，
/// 框和帽子是通用线粗（`post` 的下划线粗细），描边括号是「l」的墨迹宽度。
#[test]
fn no_rule_exceeds_its_theoretical_thickness() {
    if !Path::new(NOTO_MATH).exists() {
        return;
    }
    let Some(font) = MathFont::open(&FontSpec::Path(NOTO_MATH.into())) else {
        return;
    };
    let post = font.underline_thickness.unwrap_or(0.04);
    let stem = font
        .glyph_id('l')
        .and_then(|gid| font.stem_thickness(gid))
        .unwrap_or(0.0);
    let rules_theory = [
        font.params.fraction_rule_thickness,
        font.params.overbar_rule_thickness.or(Some(post)),
        font.params.underbar_rule_thickness.or(Some(post)),
    ];
    // 根号的主线、根号的斜线（1.9 倍）、框、帽子（各一段通用线粗）、左右描边括号。
    let generic = font
        .params
        .radical_rule_thickness
        .map(|t| (t, t * 1.9))
        .unwrap_or((0.04, 0.076));
    let paths_theory = [
        (generic.0, generic.1),
        (post, post),
        (post, post),
        (stem, stem),
        (stem, stem),
    ];
    let specs = [FontSpec::Path(NOTO_MATH.into())];
    for scale in [1.0, 2.0] {
        for base in [14.0, 20.0] {
            let fonts = FontSet::default();
            let mut renderer =
                Renderer::offscreen_with(800.0, 600.0, scale, Color::hex(0xffffff), &fonts)
                    .unwrap();
            let laid = lay_in_with(
                &mut renderer,
                "$$\\frac{a}{b}\\sqrt{x+y}\\bar{x}\\underline{x}\\boxed{x}\\hat{x}\\left(\\frac{\\frac{a}{b}}{c}\\right)$$",
                900.0,
                &HashMap::new(),
                (0.0, 0.0),
                FontKind::Math,
                &specs,
                base,
            );
            let size = base * 1.1;
            let room = 0.5 / scale;
            for (thickness, theory) in laid[0]
                .0
                .items
                .iter()
                .filter_map(|i| match i {
                    Item::Rule { thickness, .. } => Some(*thickness),
                    _ => None,
                })
                .zip(rules_theory.iter())
            {
                let theory = theory.unwrap_or(0.04) * size;
                assert!(
                    thickness <= theory + room,
                    "scale {scale}、base {base}：线粗 {thickness:.3} 超过理论值 {theory:.3}"
                );
            }
            for width in laid[0].0.items.iter().filter_map(|i| match i {
                Item::Path { width, .. } => Some(*width),
                _ => None,
            }) {
                assert!(
                    paths_theory.iter().any(
                        |(low, high)| width >= low * size - room && width <= high * size + room
                    ),
                    "scale {scale}、base {base}：线宽 {width:.3} 不在理论粗细里（{paths_theory:?} × {size}）"
                );
            }
        }
    }
}
