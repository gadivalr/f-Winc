use super::*;
/// 打开一个 480 行的文件并绘制一帧，返回界面与目录。
///
/// 文件内容是同构的：60 个 8 行的小函数，第 `i` 个从第 `i * 8` 行开始，每行都短于一屏的宽度。
/// 期望的行号可由序号直接算出；480 行远超一屏高度，跳转需要滚过若干屏才能到达。
fn long_file(name: &str) -> (App, PathBuf) {
    let dir = search_folder(name);
    let mut src = String::new();
    for i in 0..60 {
        src.push_str(&format!(
            "fn item_{i}(config: &Config) -> usize {{\n    if config.enabled {{\n        config.value + {i}\n    }} else {{\n        0\n    }}\n}}\n\n"
        ));
    }
    std::fs::write(dir.join("src/long.rs"), src).unwrap();
    let mut app = app_with(&dir, false);
    app.open_path(&dir.join("src/long.rs"));
    paint(&mut app);
    (app, dir)
}

fn scroll(app: &App) -> f64 {
    app.editor.active().unwrap().scroll_line
}

/// 回归：触控板手势的像素滚动按放大的倍数生效，直接滚动（触摸）保持位移 1:1。
/// Windows 与 macOS 的触控板系统已按速度缩放，不放大（倍数在那边是 1）。
#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn a_touchpad_gesture_scrolls_two_and_a_half_times_its_pixels() {
    let (mut app, dir) = long_file("touchpad-scroll-factor");
    let text = app.layout.text;
    app.on_mouse_move(text.x + text.w / 2.0, text.y + text.h / 2.0);
    let delta =
        || MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -120.0 * f64::from(SCALE)));

    app.on_wheel_event(delta(), winit::event::TouchPhase::Started);
    paint(&mut app);
    let gesture = scroll(&app);

    app.set_active_scroll(0.0);
    app.on_wheel(delta());
    paint(&mut app);
    let direct = scroll(&app);

    assert!(direct > 0.0, "direct: {direct}");
    assert!(
        (gesture - 2.5 * direct).abs() < 0.01,
        "gesture: {gesture}, direct: {direct}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
