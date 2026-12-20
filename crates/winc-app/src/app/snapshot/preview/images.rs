use super::*;

/// 屏幕上的图片用 5 个逻辑像素的圆角；主题和显示比例不改变原图或中间的像素。
#[cfg(unix)]
#[test]
fn embedded_image_corners_are_rounded_in_both_themes_and_display_scales() {
    let dir = sample_folder("md-rounded-images");
    let image = dir.join("red.png");
    let png = winc_editor::paste::encode_png(80, 60, &[255, 0, 0, 255].repeat(80 * 60)).unwrap();
    std::fs::write(&image, &png).unwrap();
    let path = dir.join("IMAGES.md");
    std::fs::write(&path, "![red](red.png)\n").unwrap();
    for dark in [false, true] {
        for scale in [1.0, 2.0] {
            let mut app = app_with(&path, dark);
            app.frame.renderer = Some(offscreen(&app, SIZE, scale));
            app.measure_fonts();
            paint(&mut app);
            app.set_preview_mode(PreviewMode::Preview);
            settle(&mut app);
            let rect = app.hits.markdown_pictures[0].0;
            let rendered = app.frame.renderer.as_ref().unwrap().snapshot().unwrap();
            let image_pixel = |(x, y): (f32, f32)| {
                rendered.pixels
                    [(y * scale) as usize * rendered.width as usize + (x * scale) as usize]
            };
            for (x, y) in [
                (rect.x + 0.25, rect.y + 0.25),
                (rect.right() - 0.25, rect.y + 0.25),
                (rect.x + 0.25, rect.bottom() - 0.25),
                (rect.right() - 0.25, rect.bottom() - 0.25),
            ] {
                assert!(
                    near(image_pixel((x, y)), app.palette.editor_bg),
                    "dark={dark}, scale={scale}"
                );
            }
            for point in [
                (rect.x + rect.w / 2.0, rect.y + 0.5),
                (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0),
            ] {
                assert!(near(image_pixel(point), Color::hex(0xff0000)));
            }
        }
    }
    assert_eq!(std::fs::read(&image).unwrap(), png);
    let _ = std::fs::remove_dir_all(&dir);
}
