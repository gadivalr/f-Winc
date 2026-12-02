//! 改写图片原文中写明的大小，或把独立图片写成居中 HTML 段落。

use std::ops::Range;

use pulldown_cmark::{Event, Tag, TagEnd};

use crate::convert::html_attr;

/// 写入 `<img>` 的宽度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    /// 逻辑像素（等于 CSS 像素）。
    Px(u32),
    /// 占行宽的百分比。
    Percent(u32),
}

/// 把 `text` 开头的图片改为宽度 `width`；`width` 为 `None` 时去掉写明的大小。
///
/// `text` 从 `![` 或 `<img` 起，到所在顶层块的末尾；`standalone` 表示图片位于顶层块开头、
/// 不在 HTML 块中，此时去掉大小后的 `<img>` 改为 `![alt](src)`。返回要替换的字节范围（相对
/// `text`）和新文字；无法识别或无需修改时返回 `None`。
pub fn resize(
    text: &str,
    width: Option<Width>,
    standalone: bool,
) -> Option<(Range<usize>, String)> {
    if text.starts_with("![") {
        return markdown(text, width);
    }
    let at = img_tags(text).next().filter(|at| at.start == 0)?;
    html(text, at, width, standalone)
}

/// 改写 `![alt](src "title")`：写宽度时改为 `<img>`，去掉大小时只去掉替代文字末尾的 `|W`。
fn markdown(text: &str, width: Option<Width>) -> Option<(Range<usize>, String)> {
    let image = markdown_image(text)?;
    let raw_alt = alt_source(&text[image.range.clone()])?;
    let width = match width {
        Some(width) => width,
        None => {
            let (kept, ..) = split_alt_size(&text[raw_alt.clone()])?;
            return Some((raw_alt.start..raw_alt.end, kept.to_owned()));
        }
    };
    let alt = split_alt_size(&image.alt).map_or(image.alt.as_str(), |(alt, ..)| alt);
    let mut out = image_tag(&image, alt, Some(width), None);
    out.push('>');
    Some((image.range, out))
}

/// 单张 Markdown 图片的已解析内容。
struct MarkdownImage {
    range: Range<usize>,
    src: String,
    title: String,
    alt: String,
}

/// 解析 `text` 开头的 Markdown 图片。
fn markdown_image(text: &str) -> Option<MarkdownImage> {
    let (mut alt, mut range, mut found) = (String::new(), 0..0, None);
    let input = super::emphasis::Input::new(text);
    for (event, at) in input.events() {
        match event {
            Event::Start(Tag::Image {
                dest_url, title, ..
            }) if at.start == 0 => {
                range = at;
                found = Some((dest_url.into_string(), title.into_string()));
            }
            Event::Text(t) | Event::Code(t) if found.is_some() => alt.push_str(&t),
            Event::End(TagEnd::Image) if found.is_some() => break,
            _ if found.is_none() && at.start > 0 => return None,
            _ => {}
        }
    }
    let (src, title) = found?;
    Some(MarkdownImage {
        range,
        src,
        title,
        alt,
    })
}

/// 独立图片所在的块：`<figure>` 包装、图片和图注。
struct Figure {
    /// 要改写的范围（相对块）。
    range: Range<usize>,
    /// `<figure>` 开始标签；没有时为空串。
    open: String,
    /// 图片。
    image: FigureImage,
    /// 图注的文字；没有图注时为 `None`。
    caption: Option<String>,
    /// 图片（或图注）之后、块末尾的文字。
    after: String,
}

/// 块中的图片。
enum FigureImage {
    /// Markdown 图片 `![alt](src "title")`。
    Markdown(MarkdownImage),
    /// HTML 标签 `<img …>`。
    Html(String),
}

impl Figure {
    /// 图片的 HTML 标签：Markdown 图片改写成 `<img>`，写明的大小写成属性。
    fn tag(&self) -> String {
        match &self.image {
            FigureImage::Markdown(image) => {
                let (alt, width, height) = split_alt_size(&image.alt)
                    .map(|(alt, width, height)| (alt, Some(width), height))
                    .unwrap_or((image.alt.as_str(), None, None));
                let mut tag = image_tag(image, alt, width.map(Width::Px), height);
                tag.push('>');
                tag
            }
            FigureImage::Html(tag) => tag.clone(),
        }
    }

    /// 按开始标签 `open` 和图注 `caption` 重写块中的文字。
    ///
    /// 图注为 `None` 时不写图注；开始标签为空时用 `<figure>`。
    fn rebuild(&self, open: &str, caption: Option<&str>) -> String {
        let mut out = String::new();
        out.push_str(if open.is_empty() { "<figure>" } else { open });
        out.push_str("\n  ");
        out.push_str(&self.tag());
        if let Some(caption) = caption {
            out.push_str("\n  <figcaption>");
            out.push_str(caption);
            out.push_str("</figcaption>");
        }
        out.push_str("\n</figure>");
        if !self.after.trim().is_empty() {
            out.push_str(if self.after.starts_with('\n') {
                "\n"
            } else {
                "\n\n"
            });
        }
        out.push_str(&self.after);
        out
    }
}

/// 解析块中的独立图片：块以图片或 `<figure>` 开头。
fn parse_figure(text: &str) -> Option<Figure> {
    // `<figure …>` 包装的块。
    if let Some(open_end) = figure_open_end(text) {
        let open = text[..open_end].to_owned();
        let close = close_tag(text, "figure", open_end);
        let inner_end = close.map_or(text.len(), |end| end);
        let inner = &text[open_end..inner_end];
        let image = img_tags(inner).next()?;
        let range = 0..inner_end;
        return Some(Figure {
            range,
            open,
            image: FigureImage::Html(inner[image].to_owned()),
            caption: figcaption_text(inner),
            after: text[inner_end..].to_owned(),
        });
    }
    // 独立图片：Markdown 或 HTML。
    if text.starts_with("![") {
        let image = markdown_image(text)?;
        let range = image.range.clone();
        return Some(Figure {
            range: range.clone(),
            open: String::new(),
            image: FigureImage::Markdown(image),
            caption: None,
            after: text[range.end..].to_owned(),
        });
    }
    let range = img_tags(text).next().filter(|range| range.start == 0)?;
    Some(Figure {
        range: range.clone(),
        open: String::new(),
        image: FigureImage::Html(text[range.clone()].to_owned()),
        caption: None,
        after: text[range.end..].to_owned(),
    })
}

/// 把块中的独立图片写成居中块；其后的文字原样保留。
///
/// 图片包在 `<figure align="center">` 中，已有图注时一并保留。
pub fn center(text: &str) -> Option<(Range<usize>, String)> {
    let figure = parse_figure(text)?;
    let open = if figure.open.is_empty() {
        "<figure align=\"center\">".to_owned()
    } else {
        // 已经居中时不再改写。
        if align_of(&figure.open).is_some_and(|align| align.eq_ignore_ascii_case("center")) {
            return None;
        }
        with_align(&figure.open, "center")
    };
    let new = figure.rebuild(&open, figure.caption.as_deref());
    Some((figure.range, new))
}

/// 给块中的独立图片加上图注：包在 `<figure>` 中，其中 `<figcaption>` 为空。
///
/// 返回要替换的字节范围（相对块）、新文字和光标在新文字中的字符位置。已有图注时返回
/// `None`。
pub fn caption(text: &str) -> Option<(Range<usize>, String, usize)> {
    let figure = parse_figure(text)?;
    // 已有图注时不改写。
    if figure.caption.is_some() {
        return None;
    }
    let open = if figure.open.is_empty() {
        "<figure>".to_owned()
    } else {
        figure.open.clone()
    };
    let new = figure.rebuild(&open, Some(""));
    // 光标停在图注的两个标签之间。
    let at = new.find("<figcaption>")? + "<figcaption>".len();
    let cursor = new[..at].chars().count();
    Some((figure.range, new, cursor))
}

/// 返回 `text` 开头 `<figure …>` 标签的结束位置（含 `>`）；没有时为 `None`。
fn figure_open_end(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    let rest = lower.strip_prefix("<figure")?;
    if !rest.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/') {
        return None;
    }
    tag_end(text, "<figure".len())
}

/// 返回 `text` 中 `</name>` 标签的结束位置（不含该标签时为 `None`）。
fn close_tag(text: &str, name: &str, from: usize) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    let tag = format!("</{name}");
    let at = lower[from..].find(&tag)? + from;
    let end = lower[at..].find('>')? + at + 1;
    Some(end)
}

/// 返回 `text` 中第一个 `<figcaption …>` 标签里的文字；没有时为 `None`。
fn figcaption_text(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let at = lower.find("<figcaption")?;
    let open_end = tag_end(text, at)?;
    let close = close_tag(text, "figcaption", open_end)?;
    let inner = &text[open_end..close - "</figcaption>".len()];
    Some(inner.trim().to_owned())
}

/// 返回 `<figure …>` 开始标签中 `align` 属性的值；没有时为 `None`。
fn align_of(open: &str) -> Option<String> {
    let inner = open
        .strip_prefix("<figure")
        .and_then(|rest| rest.strip_suffix('>'))?;
    attributes(inner)
        .into_iter()
        .find(|attr| attr.name.eq_ignore_ascii_case("align"))
        .and_then(|attr| attr.value)
}

/// 给 `<figure …>` 开始标签加上或改写 `align` 属性，其他属性保留。
fn with_align(open: &str, align: &str) -> String {
    let inner = open
        .strip_prefix("<figure")
        .and_then(|rest| rest.strip_suffix('>'))
        .unwrap_or_default();
    let mut kept = String::new();
    for attr in attributes(inner) {
        if attr.name.eq_ignore_ascii_case("align") {
            continue;
        }
        kept.push(' ');
        kept.push_str(attr.raw.trim());
    }
    format!("<figure{kept} align=\"{align}\">")
}

/// 按 HTML 属性规则转义图片地址和替代文字。
fn image_tag(
    image: &MarkdownImage,
    alt: &str,
    width: Option<Width>,
    height: Option<u32>,
) -> String {
    let mut out = format!(
        "<img src=\"{}\" alt=\"{}\"",
        html_attr(&image.src),
        html_attr(alt)
    );
    if !image.title.is_empty() {
        out.push_str(&format!(" title=\"{}\"", html_attr(&image.title)));
    }
    if let Some(width) = width {
        out.push_str(&format!(" width=\"{}\"", value(width)));
    }
    if let Some(height) = height {
        out.push_str(&format!(" height=\"{height}\""));
    }
    out
}

/// 返回 `![alt](…)` 中替代文字的字节范围。
fn alt_source(image: &str) -> Option<Range<usize>> {
    let mut depth = 0usize;
    let mut chars = image.char_indices().skip(2);
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' => depth += 1,
            ']' if depth == 0 => return Some(2..i),
            ']' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// 依次返回 `text` 中各个 `<img>` 标签的字节范围（含尖括号）。
fn img_tags(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let at = from + lower[from..].find("<img")?;
            from = at + 4;
            if !lower[from..].starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
                continue;
            }
            let end = tag_end(text, from)?;
            from = end;
            return Some(at..end);
        }
    })
}

/// 返回从 `from` 起引号之外第一个 `>` 之后的位置。
fn tag_end(text: &str, from: usize) -> Option<usize> {
    let mut quote = None;
    for (i, c) in text[from..].char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(from + i + 1),
            _ => {}
        }
    }
    None
}

/// 改写 `<img>` 标签 `text[tag]`：去掉 `width`、`height` 属性和 `style` 中的大小，写宽度时
/// 加上 `width` 属性；只剩 `src`、`alt`、`title` 且 `standalone` 时改为 `![alt](src)`。
fn html(
    text: &str,
    tag: Range<usize>,
    width: Option<Width>,
    standalone: bool,
) -> Option<(Range<usize>, String)> {
    let raw = &text[tag.clone()];
    let inner_end = raw.len() - 1 - usize::from(raw[..raw.len() - 1].trim_end().ends_with('/'));
    let inner = &raw[4..inner_end];
    let close = &raw[inner_end..];
    let mut kept = String::new();
    let (mut src, mut alt, mut title, mut plain) = (None, String::new(), None, true);
    for attr in attributes(inner) {
        let name = attr.name.to_ascii_lowercase();
        match name.as_str() {
            "width" | "height" => continue,
            "style" => {
                let style = without_size(attr.value.as_deref().unwrap_or_default());
                if !style.is_empty() {
                    kept.push_str(&format!(" style=\"{}\"", html_attr(&style)));
                    plain = false;
                }
                continue;
            }
            "src" => src = attr.value.clone(),
            "alt" => alt = attr.value.clone().unwrap_or_default(),
            "title" => title = attr.value.clone(),
            _ => plain = false,
        }
        kept.push(' ');
        kept.push_str(attr.raw.trim());
    }
    let new = match width {
        Some(width) => format!(
            "<img{kept} width=\"{}\"{}",
            value(width),
            close.trim_start()
        ),
        None if plain && standalone => {
            let src = super::html::decode_entities(&src?);
            let alt = super::html::decode_entities(&alt);
            let title = title.map(|t| super::html::decode_entities(&t));
            image_markdown(&alt, &src, title.as_deref())
        }
        None => format!("<img{kept}{}", close.trim_start()),
    };
    (new != raw).then_some((tag, new))
}

/// HTML 属性：原文、名字和值（已去掉引号，实体未解码）。
struct Attribute<'a> {
    raw: &'a str,
    name: &'a str,
    value: Option<String>,
}

/// 依次读出 `<img` 与 `>` 之间 `inner` 中的各个属性。
fn attributes(inner: &str) -> Vec<Attribute<'_>> {
    let bytes = inner.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && !b"=/>".contains(&bytes[i]) {
            i += 1;
        }
        let name = &inner[name_start..i];
        let mut j = i;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        let mut value = None;
        if bytes.get(j) == Some(&b'=') {
            j += 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let (v, end) = match bytes.get(j) {
                Some(&q @ (b'"' | b'\'')) => {
                    let end = inner[j + 1..]
                        .find(q as char)
                        .map_or(inner.len(), |k| j + 1 + k);
                    (&inner[j + 1..end], (end + 1).min(inner.len()))
                }
                _ => {
                    let end = inner[j..]
                        .find(|c: char| c.is_whitespace())
                        .map_or(inner.len(), |k| j + k);
                    (&inner[j..end], end)
                }
            };
            value = Some(v.to_owned());
            i = end;
        }
        if name.is_empty() {
            // 跳过不构成属性名的字符（如单独的 `/`）。
            i = i.max(start + 1);
            continue;
        }
        out.push(Attribute {
            raw: &inner[start..i],
            name,
            value,
        });
    }
    out
}

/// 去掉 CSS 声明 `style` 中的 `width`、`height`、`zoom`。
fn without_size(style: &str) -> String {
    let kept: Vec<&str> = style
        .split(';')
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .filter(|d| {
            let name = d
                .split(':')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            !matches!(name.as_str(), "width" | "height" | "zoom")
        })
        .collect();
    kept.join("; ")
}

fn value(width: Width) -> String {
    match width {
        Width::Px(px) => px.to_string(),
        Width::Percent(p) => format!("{p}%"),
    }
}

/// 写成 `![alt](src "title")`，`alt` 中的方括号和反斜杠、`title` 中的引号和反斜杠转义。
fn image_markdown(alt: &str, src: &str, title: Option<&str>) -> String {
    let mut out = String::from("![");
    for c in alt.chars() {
        if matches!(c, '[' | ']' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push_str("](");
    out.push_str(&crate::convert::destination(src));
    if let Some(title) = title {
        let title = title.replace('\\', "\\\\").replace('"', "\\\"");
        out.push_str(&format!(" \"{title}\""));
    }
    out.push(')');
    out
}

/// 取出替代文字末尾的尺寸（`|300`、`|300x200`），并从替代文字中去掉。
pub(super) fn alt_size(image: &mut super::Image) {
    if let Some((alt, w, h)) = split_alt_size(&image.alt) {
        // 与 HTML 中写明的长度使用同一上限。
        let max = super::html::MAX_PIXELS as u32;
        image.width = Some(super::Length::Px(w.min(max)));
        image.height = h.map(|h| h.min(max));
        image.alt = alt.to_owned();
    }
}

/// 拆分替代文字末尾的 `|W` 或 `|WxH`，返回其前的文字、宽和高；
/// 没有尺寸或宽、高为 0 时返回 `None`。
pub(super) fn split_alt_size(alt: &str) -> Option<(&str, u32, Option<u32>)> {
    let (alt, size) = alt.rsplit_once('|')?;
    let (w, h) = match size.split_once('x') {
        Some((w, h)) => (w, Some(h)),
        None => (size, None),
    };
    let w = w.trim().parse::<u32>().ok().filter(|&w| w > 0)?;
    let h = match h.map(|h| h.trim().parse::<u32>()) {
        Some(Ok(h)) if h > 0 => Some(h),
        Some(_) => return None,
        None => None,
    };
    Some((alt.trim_end(), w, h))
}

#[cfg(test)]
mod tests;
