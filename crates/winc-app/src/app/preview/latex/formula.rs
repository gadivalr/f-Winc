//! Fórmulas del código fuente. Solo se inspecciona una ventana acotada del documento.

use super::*;
use crate::app::{Focus, Hover};
use ropey::Rope;

#[derive(Default)]
pub(in crate::app) struct Preview {
    seen: Option<(DocumentId, u64, usize)>,
    editing: Option<String>,
}

impl App {
    pub(in crate::app) fn track_formula(&mut self) {
        let doc = self
            .editor
            .active()
            .filter(|d| d.shows_text() && d.preview_kind() == Some(PreviewKind::Latex));
        let now = doc.map(|d| (d.id, d.revision, d.selection.head));
        let preview = &mut self.preview.latex.formula;
        if preview.seen == now {
            return;
        }
        let old = std::mem::replace(&mut preview.seen, now);
        preview.editing = doc.and_then(|d| {
            let (id, rev, _) = old?;
            if id != d.id
                || rev == d.revision
                || !d.selection.is_empty()
                || !d.extra_selections().is_empty()
            {
                return None;
            }
            formula_at(d.text().rope()?, d.selection.head, true)
        });
    }

    pub(in crate::app) fn dismiss_formula(&mut self) {
        if self.preview.latex.formula.editing.take().is_some()
            || matches!(self.pointer.hover, Hover::LatexFormula(_))
        {
            self.overlays.tooltip.since = None;
            self.request_redraw();
        }
    }

    pub(crate) fn formula_tip(&self, rested: bool) -> Option<(usize, String)> {
        if self.focus != Focus::Editor
            || self.dragging()
            || self.touch_intercepted()
            || self.settings.open
            || self.hits.suggest_card.is_some()
            || !self.preedit_at(Focus::Editor).is_empty()
        {
            return None;
        }
        let doc = self.editor.active()?;
        if !doc.shows_text()
            || doc.preview_kind() != Some(PreviewKind::Latex)
            || !doc.selection.is_empty()
        {
            return None;
        }
        if rested
            && let Hover::LatexFormula(at) = self.pointer.hover
            && let Some(tex) = formula_at(doc.text().rope()?, at, false)
        {
            return Some((at, tex));
        }
        let tip = &self.preview.latex.formula;
        (tip.seen == Some((doc.id, doc.revision, doc.selection.head))).then_some(())?;
        Some((doc.selection.head, tip.editing.clone()?))
    }
}

fn formula_at(rope: &Rope, at: usize, typing: bool) -> Option<String> {
    if at > rope.len_chars() {
        return None;
    }
    let line = rope.char_to_line(at);
    let start = rope
        .line_to_char(line.saturating_sub(24))
        .max(at.saturating_sub(2048));
    let end = rope
        .line_to_char((line + 25).min(rope.len_lines()))
        .min(at + 2048);
    let text = rope.slice(start..end).to_string();
    let pos = rope.char_to_byte(at) - rope.char_to_byte(start);
    let mut open: Option<(usize, usize, &str)> = None;
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with('%') {
            let next = i + rest.find('\n').unwrap_or(rest.len());
            if (i..next).contains(&pos) {
                return None;
            }
            i = next;
            continue;
        }
        if let Some((left, body, close)) = open {
            if rest.starts_with(close) {
                if (left..i + close.len()).contains(&pos) && (!typing || pos >= body) {
                    return cleaned(&text[body..i], close);
                }
                open = None;
                i += close.len();
                continue;
            }
            if rest.starts_with('\n') && close == "$" {
                if typing && (body..=i).contains(&pos) {
                    return cleaned(&text[body..pos], close);
                }
                open = None;
            }
        } else if let Some(&(begin, close)) = [
            ("$$", "$$"),
            ("$", "$"),
            (r"\(", r"\)"),
            (r"\[", r"\]"),
            (r"\begin{equation}", r"\end{equation}"),
            (r"\begin{equation*}", r"\end{equation*}"),
            (r"\begin{align}", r"\end{align}"),
            (r"\begin{align*}", r"\end{align*}"),
            (r"\begin{displaymath}", r"\end{displaymath}"),
        ]
        .iter()
        .find(|(a, _)| rest.starts_with(a))
        {
            if i > pos {
                return None;
            }
            open = Some((i, i + begin.len(), close));
            i += begin.len();
            continue;
        }
        let mut chars = rest.chars();
        if chars.next() == Some('\\') {
            chars.next();
        }
        i = text.len() - chars.as_str().len();
    }
    let (_, body, close) = open?;
    if typing && pos >= body {
        cleaned(&text[body..pos], close)
    } else {
        None
    }
}

fn cleaned(text: &str, close: &str) -> Option<String> {
    let mut formula = String::new();
    for line in text.lines() {
        let mut escaped = false;
        for ch in line.chars() {
            if ch == '%' && !escaped {
                break;
            }
            escaped = ch == '\\' && !escaped;
            formula.push(ch);
        }
        formula.push(' ');
    }
    while let Some(start) = formula.find(r"\label{") {
        let end = start + formula[start..].find('}')?;
        formula.replace_range(start..=end, "");
    }
    let tex = formula.trim();
    if tex.is_empty() || tex.len() > 2048 {
        return None;
    }
    Some(if close.starts_with(r"\end{align") {
        format!(r"\begin{{aligned}}{tex}\end{{aligned}}")
    } else {
        tex.to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formula_delimiters_comments_and_unicode() {
        for (text, expected) in [
            (r"á \$5 $x^2$ y $z$", "x^2"),
            (r"\(\frac{x}{y}\)", r"\frac{x}{y}"),
            ("\\[\nx + y % ignored\n\\]", "x + y"),
            (r"\begin{equation}x\label{eq:t}\end{equation}", "x"),
            (
                r"\begin{align*}x&=1\\y&=2\end{align*}",
                r"\begin{aligned}x&=1\\y&=2\end{aligned}",
            ),
        ] {
            let at = text.chars().position(|c| c == 'x').unwrap();
            assert_eq!(
                formula_at(&Rope::from_str(text), at, false).as_deref(),
                Some(expected)
            );
        }
        assert!(formula_at(&Rope::from_str("% $x$"), 3, false).is_none());
        assert_eq!(
            formula_at(&Rope::from_str("$x+1"), 4, true).as_deref(),
            Some("x+1")
        );
        assert!(formula_at(&Rope::from_str("$x$"), 3, true).is_none());
    }
}
