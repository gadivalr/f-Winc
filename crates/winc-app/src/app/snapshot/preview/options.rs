//! Markdown 预览的显示选项：正文宽度、钉住标题列表、可编辑预览的原文行号和代码块的行号。

use winc_editor::PreviewMode;

use super::*;

/// 只看 Markdown 预览时，状态栏的只读开关锁定预览里的编辑；换到源代码就解除。
#[test]
fn the_status_lock_freezes_the_markdown_preview() {
    let dir = sample_folder("preview-lock");
    let mut app = app_with(&dir.join("a.txt"), false);
    app.use_language(winc_syntax::find("markdown").unwrap());
    app.run(Command::Insert("# 标题\n\n正文\n".into()));
    let lock_button = |app: &mut App| {
        paint(app);
        let found = app
            .hits
            .status
            .iter()
            .find(|(_, i)| *i == StatusItem::ReadOnly);
        found.map(|(rect, _)| (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0))
    };
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);
    assert!(app.markdown_live());

    let at = lock_button(&mut app).expect("只看预览时也有开关");
    click(&mut app, at);
    assert!(!app.markdown_live());
    let text = app.editor.active().unwrap().text_range(0, usize::MAX);
    app.run(Command::Insert("x".into()));
    assert_eq!(app.editor.active().unwrap().text_range(0, usize::MAX), text);

    click(&mut app, at);
    assert!(app.markdown_live());

    click(&mut app, at);
    app.set_preview_mode(PreviewMode::Source);
    assert!(app.editor.active().unwrap().readonly_reason().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn small_markdown_is_ready_for_the_first_preview_frame() {
    let dir = sample_folder("md-first-frame");
    let path = dir.join("NOTE.md");
    std::fs::write(&path, "# Startup\n\nA short note.\n\n$$x^2 + y^2$$\n").unwrap();
    for locked in [false, true] {
        let mut app = app_with(&path, false);
        let doc = app.editor.active_mut().unwrap();
        assert!(doc.set_preview_mode(PreviewMode::Preview));
        doc.set_locked(locked);
        app.relayout();
        assert!(app.preview.markdown.parsed.is_none());
        app.advance_markdown();
        assert!(
            app.preview.markdown.parsed.is_some(),
            "短文档首帧不应等待后台解析，locked={locked}"
        );
        paint(&mut app);
        assert!(app.preview.markdown.layout.is_some());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn initial_markdown_keeps_large_documents_in_background() {
    let dir = sample_folder("md-first-frame-large");
    let path = dir.join("LARGE.md");
    std::fs::write(
        &path,
        "# Heading\n\nParagraph with several words.\n\n".repeat(2048),
    )
    .unwrap();
    let mut app = app_with(&path, false);
    assert!(
        app.editor
            .active_mut()
            .unwrap()
            .set_preview_mode(PreviewMode::Preview)
    );
    app.relayout();
    app.advance_markdown();
    assert!(app.preview.markdown.parsed.is_none());
    app.wait_for_markdown();
    assert!(app.preview.markdown.parsed.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn standard_preview_uses_a_narrower_centered_reading_column() {
    let (mut app, dir) = live_doc("md-centered-width", "# Heading\n\nParagraph");
    let id = app.editor.active().unwrap().id;
    app.set_read_only(id, true);
    app.set_text_width(winc_config::TextWidth::Standard);
    settle(&mut app);
    let laid = app.preview.markdown.layout.as_ref().unwrap();
    let area = app.preview.markdown.area;
    assert_eq!(laid.width(), 680.0);
    assert!((laid.left + laid.width() / 2.0 - (area.x + area.w / 2.0)).abs() <= 0.5);
    shoot_if_asked(&mut app, "md-centered-width");
    app.set_text_width(winc_config::TextWidth::Wide);
    settle(&mut app);
    assert!(app.preview.markdown.layout.as_ref().unwrap().width() > 680.0);
    let _ = std::fs::remove_dir_all(&dir);
}
