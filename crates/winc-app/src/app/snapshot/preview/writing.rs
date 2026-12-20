use super::*;

#[test]
fn a_standalone_image_can_get_a_caption_from_its_menu() {
    let dir = sample_folder("md-image-caption");
    let png = winc_editor::paste::encode_png(400, 200, &[90; 400 * 200 * 4]).unwrap();
    std::fs::write(dir.join("wide.png"), png).unwrap();
    let path = dir.join("LIVE.md");
    std::fs::write(&path, "![chart](wide.png)\n\n正文\n").unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);

    let image = app.hits.markdown_images[0].rect;
    right_click(&mut app, (image.x + image.w / 2.0, image.y + image.h / 2.0));
    use crate::app::input::context_menu::MenuCommand;
    assert!(menu_commands(&app).contains(&(MenuCommand::CaptionImage, true)));
    app.run_menu_command(MenuCommand::CaptionImage);
    assert!(doc_text(&app).contains(
        "<figure>\n  <img src=\"wide.png\" alt=\"chart\">\n  <figcaption></figcaption>\n</figure>"
    ));
    assert!(doc_text(&app).ends_with("\n正文\n"));
    // 光标停在图注的两个标签之间。
    let doc = app.editor.active().unwrap();
    let text = doc_text(&app);
    let at = text.find("<figcaption>").unwrap() + "<figcaption>".len();
    assert_eq!(doc.selection.head, at, "{}", text);
    assert_eq!(doc.selection.anchor, at);
    // 已有图注时不再提供该操作。
    settle(&mut app);
    let image = app.hits.markdown_images[0].rect;
    right_click(&mut app, (image.x + image.w / 2.0, image.y + image.h / 2.0));
    assert!(!menu_commands(&app).contains(&(MenuCommand::CaptionImage, true)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_standalone_image_can_be_centered_and_resized_from_its_menu() {
    let dir = sample_folder("md-image-center");
    let png = winc_editor::paste::encode_png(400, 200, &[90; 400 * 200 * 4]).unwrap();
    std::fs::write(dir.join("wide.png"), png).unwrap();
    let path = dir.join("LIVE.md");
    std::fs::write(&path, "![chart](wide.png)\n\n正文\n").unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.set_preview_mode(PreviewMode::Preview);
    settle(&mut app);

    let image = app.hits.markdown_images[0].rect;
    right_click(&mut app, (image.x + image.w / 2.0, image.y + image.h / 2.0));
    use crate::app::input::context_menu::MenuCommand;
    assert!(menu_commands(&app).contains(&(MenuCommand::CenterImage, true)));
    app.run_menu_command(MenuCommand::CenterImage);
    assert!(
        doc_text(&app).contains(
            "<figure align=\"center\">\n  <img src=\"wide.png\" alt=\"chart\">\n</figure>"
        )
    );
    assert!(doc_text(&app).ends_with("\n正文\n"));
    settle(&mut app);

    let image = app.hits.markdown_images[0].rect;
    right_click(&mut app, (image.x + image.w / 2.0, image.y + image.h / 2.0));
    app.run_menu_command(MenuCommand::ImageWidth(50));
    assert!(doc_text(&app).contains(
        "<figure align=\"center\">\n  <img src=\"wide.png\" alt=\"chart\" width=\"50%\">\n</figure>"
    ));
    let _ = std::fs::remove_dir_all(&dir);
}
