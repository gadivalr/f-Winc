use super::*;
use crate::app::preview::markdown::laid::{Key, with_cx};

pub(super) fn draw(app: &mut App, frame: &mut Frame<'_>, rested: bool) -> bool {
    let Some((at, tex)) = app.formula_tip(rested) else {
        return false;
    };
    let Some(anchor) = language_anchor(app, at) else {
        return false;
    };
    let area = app.layout.text;
    let room = (anchor.y - area.y).max(area.bottom() - anchor.bottom()) - 8.0;
    if area.w < 72.0 || room < 42.0 {
        return false;
    }
    let p = app.palette.clone();
    let base = (app.fonts.code * 1.4).clamp(16., 32.);
    let key = Key {
        width: area.w,
        base,
        text: p.text,
        background: p.popup_bg,
        images: 0,
        numbers: false,
        code_wrap: false,
        tall: room,
        bleed: (0., 0.),
        headings: false,
    };
    let formula = with_cx(app, frame, key, |cx, _| {
        let full = cx.math(&tex, base, true, p.text);
        let scale = ((area.w - 36.) / full.w).min((room - 22.) / (full.asc + full.desc));
        if scale < 1. {
            cx.math(&tex, (base * scale).max(10.), true, p.text)
        } else {
            full
        }
    });
    if formula.items.is_empty() {
        return false;
    }
    let w = (formula.w + 28.).min(area.w - 8.);
    let h = (formula.asc + formula.desc + 20.).min(room);
    let x = (anchor.x - w / 2.).clamp(area.x + 4., (area.right() - w - 4.).max(area.x + 4.));
    let y = if anchor.y - area.y >= h + 8. {
        anchor.y - h - 6.
    } else {
        anchor.bottom() + 6.
    };
    let card = Rect::new(x.round(), y.round(), w, h);
    draw_card(frame, &p, card, RADIUS_POPUP, p.popup_bg);
    preview::markdown::draw_plain(
        frame,
        &formula.items,
        (card.x + 14., card.y + 10. + formula.asc),
        card.inset(6., 5.),
    );
    true
}
