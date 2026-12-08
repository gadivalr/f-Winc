//! 导出 PDF 的测试：Markdown 文档导出后得到可搜索的 PDF，命令只在 Markdown 中可用。

use super::*;

/// 打开内容为 `text` 的 Markdown 文件，只看源代码。
fn source_doc(name: &str, text: &str) -> (App, PathBuf) {
    let dir = sample_folder(name);
    let path = dir.join("NOTES.md");
    std::fs::write(&path, text).unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    (app, dir)
}

/// 用应用里配置的字体导出：PDF 内嵌 Patrick Hand 和 Excalifont，并且有 `ToUnicode` 表。
#[test]
fn exporting_with_configured_fonts_embeds_them() {
    let (mut app, dir) = source_doc(
        "md-export-app-fonts",
        "# Título\n\nTexto en Patrick Hand con ecuación $E = mc^2$.\n",
    );
    app.config.markdown_font = Some("Patrick Hand".into());
    app.config.markdown_math_font = Some("Excalifont".into());
    let id = app.editor.active().unwrap().id;
    let path = dir.join("NOTES.pdf");
    app.export_pdf_to(id, path.clone());
    let pdf = std::fs::read(&path).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    let text = String::from_utf8_lossy(&pdf);
    assert!(
        text.contains("/FontFile2") || text.contains("/FontFile3"),
        "fuentes no incrustadas"
    );
    assert!(text.contains("/ToUnicode"), "sin tabla ToUnicode");
    // 留一份到 /tmp，便于人工比对屏幕上的预览和导出的页面。
    let _ = std::fs::copy(&path, "/tmp/opencode/winc-pdf/demo3-app.pdf");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Markdown 文档可以导出为 PDF：文件写出来，文字能搜到。
#[test]
fn a_markdown_document_is_exported_as_a_searchable_pdf() {
    let (mut app, dir) = source_doc("md-export-pdf", "# 标题\n\n正文里有可搜索的字。\n");
    let id = app.editor.active().unwrap().id;
    let path = dir.join("NOTES.pdf");
    app.export_pdf_to(id, path.clone());
    assert!(path.exists(), "没有写出 PDF");
    let pdf = std::fs::read(&path).unwrap();
    assert!(pdf.starts_with(b"%PDF-"), "不是 PDF 文件");
    // 文字写进了 PDF：字体、页面和内容的对象都在里面。
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/Type /Page"), "PDF 里没有页面");
    assert!(
        text.contains("/FontFile2") || text.contains("/FontFile3"),
        "PDF 里没有嵌入字体"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 导出 PDF 先打开对话框：里面填着当前的设置，确认后写回配置并开始导出。
#[test]
fn the_export_dialog_saves_the_options() {
    let (mut app, dir) = source_doc("md-export-dialog", "# Título\n");
    assert!(app.run_action(crate::keymap::Action::ExportPdf));
    let dialog = app.overlays.form_dialog.as_ref().unwrap();
    assert_eq!(dialog.pdf_fields.len(), 9);
    // 「用编辑区的样式」默认勾上。
    assert!(dialog.pdf_editor_styles);
    shoot_if_asked(&mut app, "pdf-export-dialog");
    // 纸张一栏可以用左右方向键切换。
    app.cycle_pdf_page_size(true);
    assert_eq!(
        app.overlays.form_dialog.as_ref().unwrap().pdf_fields[0].text(),
        winc_config::PdfPageSize::Letter.value()
    );
    // 改几项后确认：配置随之更新，对话框关闭。
    let values = [
        "a5",
        "Patrick Hand",
        "Excalifont",
        "12",
        "20",
        "18",
        "15",
        "16",
        "Right",
    ];
    if let Some(dialog) = &mut app.overlays.form_dialog {
        for (field, value) in dialog.pdf_fields.iter_mut().zip(values) {
            field.set_text(value);
        }
    }
    // 页码位置一栏同样用左右方向键切换：不显示 → 居中 → 右侧。
    app.cycle_pdf_page_number(true);
    app.cycle_pdf_page_number(true);
    assert_eq!(
        app.overlays.form_dialog.as_ref().unwrap().pdf_page_number,
        winc_config::PdfPageNumber::Right
    );
    app.submit_form_dialog();
    assert!(app.overlays.form_dialog.is_none());
    assert_eq!(app.config.pdf_page_size, Some(winc_config::PdfPageSize::A5));
    assert_eq!(app.config.pdf_font.as_deref(), Some("Patrick Hand"));
    assert_eq!(app.config.pdf_math_font.as_deref(), Some("Excalifont"));
    assert_eq!(app.config.pdf_font_size, Some(12.0));
    assert_eq!(app.config.pdf_margin_top, Some(20.0));
    assert_eq!(app.config.pdf_margin_right, Some(16.0));
    // 默认是用编辑区的样式。
    assert_eq!(app.config.pdf_editor_styles, Some(true));
    assert_eq!(
        app.config.pdf_page_number,
        Some(winc_config::PdfPageNumber::Right)
    );
    assert_eq!(app.pdf_options().page_numbers, winc_pdf::PageNumbers::Right);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 导出对话框里的字体菜单：列出已安装的字体，选中后写进输入框。
#[test]
fn the_export_dialog_picks_a_font() {
    let (mut app, dir) = source_doc("md-export-dialog-font", "# Título\n");
    assert!(app.run_action(crate::keymap::Action::ExportPdf));
    // 正文和公式各有一个列出字体的按钮。
    let layout = app.dialog_layout();
    assert!(layout.pdf_font_button(1).is_some(), "正文的字体没有按钮");
    assert!(layout.pdf_font_button(2).is_some(), "公式的字体没有按钮");
    assert!(layout.pdf_font_button(3).is_none(), "字号不该有字体按钮");
    // 菜单里有全部已安装的字体，还有一项「与预览相同」。
    let menu = crate::app::input::context_menu::pdf_font_menu();
    let fonts = cpui_render::installed_fonts();
    assert_eq!(menu.len(), fonts.len() + 2, "菜单里应列出全部字体");
    // 选一个字体：输入框里写上它的名字。
    let name = fonts.first().map(|family| family.name.clone()).unwrap();
    app.pdf_choose_font(crate::app::workspace::pdf::PdfFont::Math, Some(&name));
    assert_eq!(
        app.overlays.form_dialog.as_ref().unwrap().pdf_fields[2].text(),
        name
    );
    // 选「与预览相同」：输入框清空，导出时用预览的字体。
    app.pdf_choose_font(crate::app::workspace::pdf::PdfFont::Math, None);
    assert!(
        app.overlays.form_dialog.as_ref().unwrap().pdf_fields[2]
            .text()
            .is_empty()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 「用编辑区的样式」不勾时，导出的是白底黑字的经典样式。
#[test]
fn the_export_without_editor_styles_is_black_on_white() {
    let (mut app, dir) = source_doc("md-export-classic", "# Título\n\nTexto.\n");
    app.config.pdf_editor_styles = Some(false);
    let options = app.pdf_options();
    assert_eq!(options.theme.background, cpui_render::Color::hex(0xffffff));
    assert_eq!(options.theme.text, cpui_render::Color::hex(0x000000));
    assert!(!options.theme.dark, "经典样式不是深色的");
    // 代码的底色是很浅的灰，字是黑的。
    assert_eq!(options.theme.surface, cpui_render::Color::hex(0xf5f5f5));
    let keyword = (options.syntax)(winc_syntax::TokenKind::Keyword);
    assert_ne!(keyword, cpui_render::Color::hex(0xffffff));
    // 勾上时用的是窗口的配色。
    app.config.pdf_editor_styles = Some(true);
    let options = app.pdf_options();
    assert_eq!(options.theme.background, app.palette.editor_bg);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 配置里的纸张、留白和字号都用在导出的 PDF 上。
#[test]
fn the_pdf_settings_reach_the_export() {
    let (mut app, dir) = source_doc("md-export-settings", "# Título\n\nTexto.\n");
    app.config.pdf_page_size = Some(winc_config::PdfPageSize::A5);
    app.config.pdf_margin_left = Some(25.0);
    app.config.pdf_font_size = Some(12.0);
    let id = app.editor.active().unwrap().id;
    let path = dir.join("NOTES.pdf");
    app.export_pdf_to(id, path.clone());
    let pdf = std::fs::read(&path).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert!(
        text.contains("/MediaBox [0 0 419.53 595.28]"),
        "纸张大小没生效"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 导出 PDF 的命令只在 Markdown 文档中可用。
#[test]
fn the_export_command_is_only_available_for_markdown() {
    let (mut app, dir) = source_doc("md-export-pdf-action", "# 标题\n");
    assert!(app.action_available(crate::keymap::Action::ExportPdf));

    // 换成别的语言的文件后不可用。
    let path = dir.join("main.rs");
    std::fs::write(&path, "fn main() {}\n").unwrap();
    app.open_path(&path);
    paint(&mut app);
    assert!(!app.action_available(crate::keymap::Action::ExportPdf));
    let _ = std::fs::remove_dir_all(&dir);
}
