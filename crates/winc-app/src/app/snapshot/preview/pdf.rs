//! PDF 预览的测试：翻页、缩放、查找和位置的记录。

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
use super::*;

/// 预览中的 PDF 可以被其他程序改写，例如 LaTeX、Typst 重新编译：预览不占用文件，改写后按新的
/// 内容重新打开。回归：Windows 上按路径打开时系统映射着整个文件，改写失败（#609）。
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[test]
fn a_previewed_pdf_can_be_rewritten_by_other_programs() {
    let dir = sample_folder("pdf-rewrite");
    let path = dir.join("论文.pdf");
    std::fs::write(&path, sample_pdf(3)).unwrap();
    let mut app = open_pdf(&path, false);
    let count = |app: &App| {
        let pages = app.preview.pdf.pages.as_ref().unwrap();
        pages.as_ref().unwrap().len()
    };
    assert_eq!(count(&app), 3);

    // 渲染线程仍持有文档时改写文件。
    std::fs::write(&path, sample_pdf(5)).unwrap();
    app.check_disk();
    for _ in 0..3 {
        paint(&mut app);
        app.wait_for_pdf();
    }
    assert_eq!(count(&app), 5);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[test]
fn command_scroll_zooms_the_pdf_without_resizing_the_editor() {
    let dir = sample_folder("pdf-wheel");
    let path = dir.join("test.pdf");
    std::fs::write(&path, sample_pdf(2)).unwrap();
    let mut app = open_pdf(&path, false);
    let (font, ui_zoom) = (app.config.editor_size, app.config.ui_zoom);
    let area = app.preview.pdf.area;
    app.on_mouse_move(area.x + area.w / 2.0, area.y + area.h / 2.0);
    app.pointer.modifiers = command_modifiers();
    app.on_wheel_event(
        MouseScrollDelta::LineDelta(0.0, 1.0),
        winit::event::TouchPhase::Moved,
    );
    assert_eq!(app.preview.pdf.zoom, 1.25);
    app.on_wheel_event(
        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 192.0)),
        winit::event::TouchPhase::Started,
    );
    assert_eq!(app.preview.pdf.zoom, 1.5);
    app.pointer.modifiers = Default::default();
    assert_eq!(
        (app.config.editor_size, app.config.ui_zoom),
        (font, ui_zoom)
    );
    assert!(app.zoom_pdf(None, None));
    assert_eq!(app.preview.pdf.zoom, 1.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[test]
fn dark_mode_preserves_pdf_page_and_thumbnail_colors() {
    let dir = sample_folder("pdf-original-colors");
    let path = dir.join("colors.pdf");
    std::fs::write(&path, sample_pdf(2)).unwrap();
    for dark in [true, false] {
        let app = open_pdf(&path, dark);
        let pdf = &app.preview.pdf;
        let doc = winc_preview::pdf::Document::open(&path).unwrap();
        for image in [&pdf.rendered[&0], &pdf.thumbs[&0]] {
            let original = doc.render(0, image.width, image.height).unwrap();
            assert!(
                image.rgba == original.rgba,
                "dark={dark}, width={}",
                image.width
            );
        }
        drop(doc);
    }
    let _ = std::fs::remove_dir_all(dir);
}
