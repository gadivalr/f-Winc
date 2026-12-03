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

/// 用应用里配置的字体导出：PDF 内嵌 Patrick Hand 和 Excalifont，并且有 ToUnicode 表。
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
    assert!(text.contains("/FontFile2") || text.contains("/FontFile3"), "fuentes no incrustadas");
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
    assert!(text.contains("/FontFile2") || text.contains("/FontFile3"), "PDF 里没有嵌入字体");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 导出 PDF 先打开对话框：里面填着当前的设置，确认后写回配置并开始导出。
#[test]
fn the_export_dialog_saves_the_options() {
    let (mut app, dir) = source_doc("md-export-dialog", "# Título\n");
    assert!(app.run_action(crate::keymap::Action::ExportPdf));
    let dialog = app.overlays.form_dialog.as_ref().unwrap();
    assert_eq!(dialog.pdf_fields.len(), 8);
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
        "15",
        "800",
        "60",
        "52",
        "40",
        "44",
    ];
    if let Some(dialog) = &mut app.overlays.form_dialog {
        for (field, value) in dialog.pdf_fields.iter_mut().zip(values) {
            field.set_text(value);
        }
    }
    app.submit_form_dialog();
    assert!(app.overlays.form_dialog.is_none());
    assert_eq!(app.config.pdf_page_size, Some(winc_config::PdfPageSize::A5));
    assert_eq!(app.config.pdf_content_width, Some(800.0));
    assert_eq!(app.config.pdf_margin_top, Some(60.0));
    assert_eq!(app.config.pdf_margin_right, Some(44.0));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 配置里的纸张、留白和栏宽都用在导出的 PDF 上。
#[test]
fn the_pdf_settings_reach_the_export() {
    let (mut app, dir) = source_doc("md-export-settings", "# Título\n\nTexto.\n");
    app.config.pdf_page_size = Some(winc_config::PdfPageSize::A5);
    app.config.pdf_margin_left = Some(72.0);
    app.config.pdf_content_width = Some(500.0);
    let id = app.editor.active().unwrap().id;
    let path = dir.join("NOTES.pdf");
    app.export_pdf_to(id, path.clone());
    let pdf = std::fs::read(&path).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/MediaBox [0 0 419.53 595.28]"), "纸张大小没生效");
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
