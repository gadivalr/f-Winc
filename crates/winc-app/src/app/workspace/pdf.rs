//! 把 Markdown 文档导出为 PDF。
//!
//! 导出用的是预览的同一套排版：相同的正文宽度、字号、字体和配色，导出的文件与屏幕上看到的一样，
//! 只是分成了若干页。排版和写文件在后台进行，界面不卡。

use std::path::{Path, PathBuf};

use winc_i18n::t;
use winc_pdf::{export, Options, Page, Theme};

use super::*;
use crate::app::lifecycle::appearance::{font_set, math_font_kind};
use crate::app::preview::markdown::laid::{MAX_WIDTH, WIDE_WIDTH};
use crate::theme::PROSE_FONT;

impl App {
    /// 把当前标签导出为 PDF：只有 Markdown 文档可以。
    pub(in crate::app) fn export_active_pdf(&mut self) {
        let Some(id) = self
            .editor
            .active()
            .filter(|doc| doc.preview_kind() == Some(winc_editor::PreviewKind::Markdown))
            .map(|doc| doc.id)
        else {
            return;
        };
        self.export_pdf_dialog(id);
    }

    /// 打开导出 PDF 的对话框，让用户先选纸张、留白和字体。
    pub(in crate::app) fn export_pdf_dialog(&mut self, id: DocumentId) {
        self.open_pdf_export_dialog(id);
    }

    /// 把文档 `id` 导出为 PDF：问保存到哪儿，再在后台导出。
    pub(in crate::app) fn export_pdf(&mut self, id: DocumentId) {
        self.pick(Pick::ExportPdf(id));
    }

    /// 把导出对话框里的值写进配置（并保存），供这次和以后的导出使用。
    ///
    /// `values` 按对话框从上到下的顺序：纸张、字体、字号、栏宽、上、下、左、右留白。写错的
    /// 数字沿用原值，纸张认不出来时沿用原来的设置。
    pub(in crate::app) fn apply_pdf_options(&mut self, values: &[String]) {
        let at = |i: usize| values.get(i).map_or("", String::as_str).trim();
        let number = |i: usize, fallback: f32| -> f32 {
            at(i).parse().unwrap_or(fallback)
        };
        let body = crate::app::preview::markdown::laid::body_size(self);
        let width = crate::app::preview::markdown::laid::MAX_WIDTH;
        let current = &self.config;
        let (font_size, content_width) = (
            clamp(
                number(2, current.pdf_font_size.unwrap_or(body)),
                winc_config::Config::EDITOR_SIZE_RANGE,
            ),
            clamp(
                number(3, current.pdf_content_width.unwrap_or(width)),
                winc_config::Config::PDF_WIDTH_RANGE,
            ),
        );
        let margins = [
            number(4, current.pdf_margin_top.unwrap_or(48.0)),
            number(5, current.pdf_margin_bottom.unwrap_or(48.0)),
            number(6, current.pdf_margin_left.unwrap_or(48.0)),
            number(7, current.pdf_margin_right.unwrap_or(48.0)),
        ]
        .map(|v| clamp(v, winc_config::Config::PDF_MARGIN_RANGE));
        let config = &mut self.config;
        if let Some(size) = winc_config::PdfPageSize::from_value(at(0)) {
            config.pdf_page_size = Some(size);
        }
        if !at(1).is_empty() {
            config.pdf_font = Some(at(1).to_owned());
        } else {
            config.pdf_font = None;
        }
        config.pdf_font_size = Some(font_size);
        config.pdf_content_width = Some(content_width);
        config.pdf_margin_top = Some(margins[0]);
        config.pdf_margin_bottom = Some(margins[1]);
        config.pdf_margin_left = Some(margins[2]);
        config.pdf_margin_right = Some(margins[3]);
        self.save_config();
    }

    /// 选好了 PDF 的保存位置 `path`：开始导出文档 `id`。
    pub(in crate::app) fn export_pdf_to(&mut self, id: DocumentId, path: PathBuf) {
        let Some(doc) = self.editor.document(id) else {
            return;
        };
        // 大文件的原文留在磁盘上，不在这里读；预览也一样不排版。
        let Some(rope) = doc.text().rope() else {
            self.notify(NoticeKind::Error, t!("pdf-export-too-large"));
            return;
        };
        let text = rope.to_string();
        let base = doc
            .path
            .as_ref()
            .and_then(|path| path.parent())
            .map(Path::to_path_buf);
        let options = self.pdf_options();
        let Some(proxy) = self.link.proxy.clone() else {
            // 没有事件循环（测试中）：就地导出。
            let error = write_pdf(&text, base.as_deref(), &options, &path).err();
            self.pdf_finished(&path, error);
            return;
        };
        let task = move || {
            let error = write_pdf(&text, base.as_deref(), &options, &path).err();
            let _ = proxy.send_event(UserEvent::PdfExported(path, error));
        };
        winc_editor::background::spawn(task);
    }

    /// 导出结束：成功时说明文件的位置，失败时说明原因。
    pub(in crate::app) fn pdf_finished(&mut self, path: &Path, error: Option<String>) {
        match error {
            None => self.flash(t!("pdf-export-done", path = path.display().to_string())),
            Some(error) => self.notify(
                NoticeKind::Error,
                t!("pdf-export-failed", error = error),
            ),
        }
        self.request_redraw();
    }

    /// 导出用的参数：与预览用同一套字体、配色和正文宽度，再套上 PDF 的纸张和留白设置。
    fn pdf_options(&self) -> Options {
        let palette = std::sync::Arc::clone(&self.palette);
        let config = &self.config;
        // 栏宽：PDF 的设置优先；没写时沿用预览正文的宽度设置。
        let preview_width = match config.markdown_text_width.unwrap_or_default() {
            winc_config::TextWidth::Standard => MAX_WIDTH,
            winc_config::TextWidth::Wide => WIDE_WIDTH,
            // 「铺满」在屏幕上取决于窗口的宽度，纸面宽度是固定的：用正文的标准宽度。
            winc_config::TextWidth::Full => MAX_WIDTH,
        };
        let width = config.pdf_content_width.unwrap_or(preview_width);
        let body_size = config
            .pdf_font_size
            .unwrap_or_else(|| crate::app::preview::markdown::laid::body_size(self));
        // PDF 可以单独指定字体；没指定时用预览的正文和公式字体。
        let fonts = match &config.pdf_font {
            Some(font) => {
                let mut copy = config.clone();
                copy.markdown_font = Some(font.clone());
                font_set(&copy)
            }
            None => font_set(config),
        };
        let page = Page {
            size: match config.pdf_page_size.unwrap_or_default() {
                winc_config::PdfPageSize::A4 => winc_pdf::PageSize::A4,
                winc_config::PdfPageSize::Letter => winc_pdf::PageSize::Letter,
                winc_config::PdfPageSize::Legal => winc_pdf::PageSize::Legal,
                winc_config::PdfPageSize::A5 => winc_pdf::PageSize::A5,
            },
            orientation: winc_pdf::Orientation::Portrait,
            margin_top: config.pdf_margin_top.unwrap_or(48.0),
            margin_bottom: config.pdf_margin_bottom.unwrap_or(48.0),
            margin_left: config.pdf_margin_left.unwrap_or(48.0),
            margin_right: config.pdf_margin_right.unwrap_or(48.0),
        };
        Options {
            width,
            body_size,
            fonts,
            prose: PROSE_FONT,
            // 没配置公式字体时用渲染层的系统数学字体，与预览一致。
            math: math_font_kind(config),
            theme: Theme {
                text: palette.text,
                muted: palette.text_muted,
                accent: palette.accent,
                on_accent: palette.text_on_accent,
                background: palette.editor_bg,
                surface: palette.editor_bg,
                dark: palette.dark,
            },
            page,
            syntax: Box::new(move |kind| palette.token(kind)),
        }
    }
}

/// 把 `value` 限在设置允许的范围内。
fn clamp(value: f32, range: std::ops::RangeInclusive<f32>) -> f32 {
    value.clamp(*range.start(), *range.end())
}

/// 把 `text` 排版成 PDF 并写进 `path`；出错时返回原因。
fn write_pdf(text: &str, base: Option<&Path>, options: &Options, path: &Path) -> Result<(), String> {
    let pdf = export(text, base, options)?;
    std::fs::write(path, pdf).map_err(|error| error.to_string())
}
