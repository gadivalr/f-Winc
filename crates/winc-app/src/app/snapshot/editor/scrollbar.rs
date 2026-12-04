//! 缩略图的测试：按下时滑块移到指针下，之后的事件不再改变位置。

use super::*;

#[test]
fn pressing_the_minimap_puts_the_slider_under_the_pointer_once() {
    let dir = sample_folder("minimap-press");
    let row = crate::theme::MINIMAP_ROW;
    let scroll = |app: &App| app.editor.active().unwrap().scroll_line;
    let center = |app: &App| {
        let (_, slider, _) = app.minimap_view();
        slider.y + slider.h / 2.0
    };
    // 远长于缩略图和短于缩略图的文档：滑块都位于指针下方。
    for (name, lines) in [("long.rs", 20_000), ("short.rs", 150)] {
        let text: String = (0..lines)
            .map(|i| format!("let row_{i} = {i};\n"))
            .collect();
        let file = dir.join(name);
        std::fs::write(&file, text).unwrap();
        let mut app = app_with(&file, true);
        app.settings_toggle(Setting::Minimap);
        paint(&mut app);
        let map = app.layout.minimap;
        let x = map.x + 8.0;

        let (_, slider, _) = app.minimap_view();
        let y = (slider.bottom() + 120.0)
            .min(map.y + map.h * 0.75)
            .max(slider.bottom() + 1.0);
        app.on_mouse_move(x, y);
        app.on_mouse_down(MouseButton::Left);
        let pressed = scroll(&app);
        assert!(pressed > 0.0, "{name}");
        assert!(
            (center(&app) - y).abs() <= row,
            "{name}: {} {y}",
            center(&app)
        );

        // 指针不动：继续移动事件和松开都不改变位置。
        app.on_mouse_move(x, y);
        assert_eq!(scroll(&app), pressed, "{name}");
        app.on_mouse_up(MouseButton::Left);
        assert_eq!(scroll(&app), pressed, "{name}");
        paint(&mut app);
        assert_eq!(scroll(&app), pressed, "{name}");
    }
}
