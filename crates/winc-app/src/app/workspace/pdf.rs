//! 把 Markdown 文档导出为 PDF。
//!
//! 导出用的是预览的同一套排版：相同的正文宽度、字号、字体和配色，导出的文件与屏幕上看到的一样，
//! 只是分成了若干页。排版和写文件在后台进行，界面不卡。

use std::path::{Path, PathBuf};

use winc_i18n::t;
#[cfg(not(target_os = "linux"))]
use winc_pdf::export;
use winc_pdf::{Options, Page, Theme};

use super::*;
use crate::app::lifecycle::appearance::{font_set, math_font_kind};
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

    /// 在导出对话框中选了字体：`name` 为 `None` 时用预览的字体（输入框清空）。
    pub(in crate::app) fn pdf_choose_font(&mut self, kind: PdfFont, name: Option<&str>) {
        let Some(dialog) = &mut self.overlays.form_dialog else {
            return;
        };
        let Some(field) = dialog.pdf_fields.get_mut(kind.field()) else {
            return;
        };
        field.set_text(name.unwrap_or_default());
        self.request_redraw();
    }

    /// 把文档 `id` 导出为 PDF：问保存到哪儿，再在后台导出。
    pub(in crate::app) fn export_pdf(&mut self, id: DocumentId) {
        self.pick(Pick::ExportPdf(id));
    }

    /// 把导出对话框里的值写进配置（并保存），供这次和以后的导出使用。
    ///
    /// `values` 按对话框从上到下的顺序：纸张、正文字体、公式字体、字号、上、下、左、右留白、
    /// 页码位置（最后一个输入框只显示名字，值以 `page_number` 为准）。
    /// 字号是点，留白是毫米。写错的数字沿用原值，纸张认不出来时沿用原来的设置。
    /// `editor_styles` 是「用编辑区的样式」勾选项：勾上时配色与屏幕一致，不勾时是白底黑字。
    pub(in crate::app) fn apply_pdf_options(
        &mut self,
        values: &[String],
        editor_styles: bool,
        page_number: winc_config::PdfPageNumber,
    ) {
        let at = |i: usize| values.get(i).map_or("", String::as_str).trim();
        let number = |i: usize, fallback: f32| -> f32 {
            at(i).parse().unwrap_or(fallback)
        };
        let body = crate::app::preview::markdown::laid::body_size(self) * winc_pdf::SCALE;
        let current = &self.config;
        let font_size = clamp(
            number(3, current.pdf_font_size.unwrap_or(body)),
            winc_config::Config::PDF_FONT_SIZE_RANGE,
        );
        let margins = [
            number(4, current.pdf_margin_top.unwrap_or(DEFAULT_MARGIN_MM)),
            number(5, current.pdf_margin_bottom.unwrap_or(DEFAULT_MARGIN_MM)),
            number(6, current.pdf_margin_left.unwrap_or(DEFAULT_MARGIN_MM)),
            number(7, current.pdf_margin_right.unwrap_or(DEFAULT_MARGIN_MM)),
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
        if !at(2).is_empty() {
            config.pdf_math_font = Some(at(2).to_owned());
        } else {
            config.pdf_math_font = None;
        }
        config.pdf_editor_styles = Some(editor_styles);
        config.pdf_font_size = Some(font_size);
        config.pdf_margin_top = Some(margins[0]);
        config.pdf_margin_bottom = Some(margins[1]);
        config.pdf_margin_left = Some(margins[2]);
        config.pdf_margin_right = Some(margins[3]);
        config.pdf_page_number = match page_number {
            winc_config::PdfPageNumber::Off => None,
            position => Some(position),
        };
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
            let result = write_pdf(&text, base.as_deref(), &options, &path);
            let (error, previews) = match result {
                Ok((_pdf, previews)) => (None, Some(previews)),
                Err(error) => (Some(error), None),
            };
            self.pdf_page_previews = previews;
            self.pdf_finished(&path, error);
            return;
        };
        let task = move || {
            let result = write_pdf(&text, base.as_deref(), &options, &path);
            let (error, previews) = match result {
                Ok((_pdf, previews)) => (None, Some(previews)),
                Err(error) => (Some(error), None),
            };
            let _ = proxy.send_event(UserEvent::PdfExported(path, error, previews));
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

    /// 导出用的参数：与预览用同一套字体和配色，再套上 PDF 的纸张和留白设置。
    pub(in crate::app) fn pdf_options(&self) -> Options {
        let palette = std::sync::Arc::clone(&self.palette);
        let config = &self.config;
        // 字号：设置里是点，预览里是像素（1 像素 = 0,75 点）。
        let body_size = config
            .pdf_font_size
            .unwrap_or_else(|| crate::app::preview::markdown::laid::body_size(self) * winc_pdf::SCALE);
        // PDF 可以单独指定正文和公式的字体；没指定时用预览的字体。
        let mut copy = config.clone();
        if let Some(font) = &config.pdf_font {
            copy.markdown_font = Some(font.clone());
        }
        if let Some(font) = &config.pdf_math_font {
            copy.markdown_math_font = Some(font.clone());
        }
        let fonts = font_set(&copy);
        let margin = |value: Option<f32>| {
            winc_pdf::mm_to_pt(value.unwrap_or(DEFAULT_MARGIN_MM))
        };
        let page = Page {
            size: match config.pdf_page_size.unwrap_or_default() {
                winc_config::PdfPageSize::A4 => winc_pdf::PageSize::A4,
                winc_config::PdfPageSize::Letter => winc_pdf::PageSize::Letter,
                winc_config::PdfPageSize::Legal => winc_pdf::PageSize::Legal,
                winc_config::PdfPageSize::A5 => winc_pdf::PageSize::A5,
            },
            orientation: winc_pdf::Orientation::Portrait,
            margin_top: margin(config.pdf_margin_top),
            margin_bottom: margin(config.pdf_margin_bottom),
            margin_left: margin(config.pdf_margin_left),
            margin_right: margin(config.pdf_margin_right),
        };
        // 「用编辑区的样式」时配色与屏幕上一致；否则是白底黑字的经典样式。
        let editor_styles = config.pdf_editor_styles.unwrap_or(true);
        let theme = if editor_styles {
            Theme {
                text: palette.text,
                muted: palette.text_muted,
                accent: palette.accent,
                on_accent: palette.text_on_accent,
                background: palette.editor_bg,
                surface: palette.editor_bg,
                dark: palette.dark,
            }
        } else {
            Theme::classic()
        };
        let syntax: Box<dyn Fn(winc_syntax::TokenKind) -> cpui_render::Color + Send> =
            if editor_styles {
                Box::new(move |kind| palette.token(kind))
            } else {
                Box::new(winc_pdf::classic_syntax)
            };
        Options {
            body_size,
            fonts,
            prose: PROSE_FONT,
            // 没配置公式字体时用渲染层的系统数学字体，与预览一致。
            math: math_font_kind(&copy),
            // 公式字体的文件：用来读它的 MATH 表（分数线粗细、运算符变体）。
            math_specs: crate::app::math_specs(&copy),
            theme,
            page,
            page_numbers: match config.pdf_page_number.unwrap_or_default() {
                winc_config::PdfPageNumber::Off => winc_pdf::PageNumbers::Off,
                winc_config::PdfPageNumber::Center => winc_pdf::PageNumbers::Center,
                winc_config::PdfPageNumber::Right => winc_pdf::PageNumbers::Right,
                winc_config::PdfPageNumber::Left => winc_pdf::PageNumbers::Left,
            },
            syntax,
        }
    }
}

/// 导出 PDF 时默认的留白（毫米）。
const DEFAULT_MARGIN_MM: f32 = winc_config::Config::PDF_DEFAULT_MARGIN_MM;

/// 导出 PDF 时要选的字体：正文还是公式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PdfFont {
    /// 正文的字体。
    Text,
    /// 公式的字体。
    Math,
}

impl PdfFont {
    /// 导出对话框中这个字体所在的输入框（从上到下数）。
    pub(crate) fn field(self) -> usize {
        match self {
            PdfFont::Text => 1,
            PdfFont::Math => 2,
        }
    }
}

/// 把 `value` 限在设置允许的范围内。
fn clamp(value: f32, range: std::ops::RangeInclusive<f32>) -> f32 {
    value.clamp(*range.start(), *range.end())
}

/// Tamaño en píxeles de cada miniatura de página generada al exportar (solo Linux).
const PDF_PREVIEW_WIDTH: u32 = 768;
const PDF_PREVIEW_HEIGHT: u32 = 1024;

/// 把 `text` 排版成 PDF y escribe `path`； en Linux también renderiza una vista previa de cada página.
#[allow(clippy::disallowed_methods, reason = "只访问本机：导出的 PDF 写在用户选的本机位置")]
fn write_pdf(
    text: &str,
    base: Option<&Path>,
    options: &Options,
    path: &Path,
) -> Result<(Vec<u8>, Vec<winc_preview::image::Pixels>), String> {
    #[cfg(target_os = "linux")]
    {
        let (pdf, previews) = winc_pdf::export_with_previews(
            text,
            base,
            options,
            PDF_PREVIEW_WIDTH,
            PDF_PREVIEW_HEIGHT,
        )?;
        std::fs::write(path, &pdf).map_err(|error| error.to_string())?;
        Ok((pdf, previews))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let pdf = export(text, base, options)?;
        std::fs::write(path, pdf).map_err(|error| error.to_string())?;
        Ok((pdf, Vec::new()))
    }
}
