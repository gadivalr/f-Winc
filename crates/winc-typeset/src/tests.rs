//! 排版的测试：折行、标题、表格、任务列表、代码块和链接排出的项。

use super::*;
use cpui_render::{FontSet, FontSpec, Renderer};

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
    let parsed = winc_preview::markdown::parse(markdown);
    let toggled = HashSet::new();
    let mut memo = Memo::default();
    let mut laid = Vec::new();
    renderer.draw(|frame| {
        let accent = Color::hex(0x3574f0);
        let mut cx = Cx {
            frame,
            base: 16.0,
            prose: FontKind::Ui,
            math_font,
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
        fenced_code("```rust\nfn a() {}\n\nfn b() {}\n```"),
        "fn a() {}\n\nfn b() {}"
    );
    // 还没有结尾围栏：到末尾为止。
    assert_eq!(fenced_code("```\nlet x = 1;"), "let x = 1;");
    for empty in ["```", "```\n```", "```\n"] {
        assert_eq!(fenced_code(empty), "", "{empty:?}");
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

/// 公式字号：正文 16 乘上 math 模块的 SCALE（1.1）。
const MATH_SIZE: f32 = 16.0 * 1.1;

/// 分数线：粗细不低于 1 个设备像素（scale 1 和 2 都测），宽盖住分子、分母的文字。
#[test]
fn fraction_bar_is_at_least_one_device_pixel_and_covers_the_content() {
    for scale in [1.0, 2.0] {
        let fonts = FontSet::default();
        let mut renderer =
            Renderer::offscreen_with(800.0, 600.0, scale, Color::hex(0xffffff), &fonts).unwrap();
        // 只有 display 公式：块里的文字项就都是分子、分母，便于断言盖住。
        for md in ["$$\\frac{a}{b}$$", "$$\\frac{aaaa}{bbbb}$$"] {
            let laid = lay_in(&mut renderer, md, 600.0, &HashMap::new(), (0.0, 0.0));
            let items = &laid[0].0.items;
            let bars: Vec<Rect> = items
                .iter()
                .filter_map(|i| match i {
                    Item::Fill { rect, .. } => Some(*rect),
                    _ => None,
                })
                .collect();
            assert_eq!(bars.len(), 1, "{md}（scale {scale}）：应只有一条分数线");
            let bar = bars[0];
            assert!(
                bar.h * scale >= 1.0,
                "{md}（scale {scale}）：分数线高 {:.2}，应不低于 1 px de dispositivo",
                bar.h
            );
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
        // 行内公式里分数线同样不低于 1 个设备像素。
        let laid = lay_in(
            &mut renderer,
            "$x + \\frac{a}{b}$",
            600.0,
            &HashMap::new(),
            (0.0, 0.0),
        );
        let bars: Vec<Rect> = laid[0]
            .0
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Fill { rect, .. } => Some(*rect),
                _ => None,
            })
            .collect();
        assert_eq!(bars.len(), 1);
        assert!(bars[0].h * scale >= 1.0, "行内分数线高 {:.2}", bars[0].h);
    }
}

/// 比内容高的括号画成矢量描边：线宽固定在 1 px 左右（不低于 1 个设备像素、不随高度
/// 变粗变宽）；不比内容高时仍用原来的字。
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
    assert_eq!(paths.len(), 2, "左右括号都应画成描边，画成了 {} 条", paths.len());
    for (rect, width) in &paths {
        // scale = 1：线宽 1.2 左右，且不低于 1 px。
        assert!(
            *width >= 1.0 && *width <= MATH_SIZE * 0.15,
            "描边线宽 {width} 应固定在 1 px 左右，不随高度放大"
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

/// display 的 `∫` 放大到约 2.5 倍公式字号（字体没有 MATH 变体时用字号代替），
/// 上下标从它的右端再往右挪（斜体校正）。
#[test]
fn display_integral_is_large_and_its_limits_get_italic_correction() {
    let mut renderer = Renderer::offscreen(800.0, 600.0, 1.0, Color::hex(0xffffff)).unwrap();
    let laid = lay_in(
        &mut renderer,
        "$$\\int_0^2 f(x)\\,dx$$",
        600.0,
        &HashMap::new(),
        (0.0, 0.0),
    );
    let items = &laid[0].0.items;
    let integral = items
        .iter()
        .find_map(|i| match i {
            Item::Text { x, text, font, .. } if text.as_ref() == "∫" => Some((*x, font.size)),
            _ => None,
        })
        .expect("应有 ∫");
    assert!(
        integral.1 > MATH_SIZE * 2.2,
        "display 的 ∫ 字号应约 2.5×{MATH_SIZE}：{}",
        integral.1
    );
    let sup = items
        .iter()
        .find_map(|i| match i {
            Item::Text { x, text, .. } if text.as_ref() == "2" => Some(*x),
            _ => None,
        })
        .expect("应有上标 2");
    renderer.draw(|frame| {
        let w = frame.measure(Font::new(FontKind::Math, integral.1), "∫");
        assert!(
            sup >= integral.0 + w + 0.5,
            "上标 {sup} 应在 ∫ 右端（{:.1}+{w:.1}）之右，带斜体校正",
            integral.0
        );
    });
}
