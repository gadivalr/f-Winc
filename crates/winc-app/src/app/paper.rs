//! A live Markdown grid is the editable draft of a LaTeX table.
use super::App;
use std::collections::HashMap;
use winc_core::Selection;
use winc_editor::{Command, DocumentId, PreviewMode};
use winc_preview::markdown::cells;

#[derive(Clone)]
pub(super) struct Target {
    source: DocumentId,
    revision: u64,
    selection: Selection,
    label: String,
}
pub(super) type Drafts = HashMap<DocumentId, Target>;

const GRID: &str = "| Método | Media | Desviación |\n| :--- | ---: | ---: |\n| Control | 2,40 | 0,12 |\n| Propuesta | 2,65 | 0,08 |";

fn escape(value: &str) -> String {
    let mut out = String::new();
    for c in value.replace(r"\|", "|").chars() {
        match c {
            '\\' => out.push_str(r"\textbackslash{}"),
            '^' => out.push_str(r"\textasciicircum{}"),
            '~' => out.push_str(r"\textasciitilde{}"),
            '&' | '%' | '$' | '#' | '_' | '{' | '}' => {
                out.push('\\');
                out.push(c)
            }
            _ => out.push(c),
        }
    }
    out
}

fn render(draft: &str, label: &str, booktabs: bool) -> Option<String> {
    let mut lines = draft.lines().map(str::trim).filter(|s| !s.is_empty());
    let title = lines.next()?.trim_start_matches('#').trim();
    let header = lines.next()?;
    let sep = lines.next()?;
    if !cells::is_delimiter(sep) {
        return None;
    }
    let align: String = cells::cells(sep)
        .into_iter()
        .map(|c| {
            let col = &sep[c.content];
            match (col.starts_with(':'), col.ends_with(':')) {
                (true, true) => 'c',
                (_, true) => 'r',
                _ => 'l',
            }
        })
        .collect();
    let (top, mid, bottom) = if booktabs {
        ("toprule", "midrule", "bottomrule")
    } else {
        ("hline", "hline", "hline")
    };
    let mut tex = format!(
        "\\begin{{table}}[htbp]\n  \\centering\n  \\caption{{{}}}\n  \\label{{tab:{label}}}\n  \\begin{{tabular}}{{@{{}}{align}@{{}}}}\n    \\{top}\n",
        escape(title)
    );
    for (i, line) in std::iter::once(header).chain(lines).enumerate() {
        let row = cells::cells(line);
        if row.len() != align.len() || !line.contains('|') {
            return None;
        }
        let fields = row
            .into_iter()
            .map(|c| escape(&line[c.content]))
            .collect::<Vec<_>>();
        tex.push_str(&format!("    {} \\\\\n", fields.join(" & ")));
        if i == 0 {
            tex.push_str(&format!("    \\{mid}\n"))
        }
    }
    tex.push_str(&format!(
        "    \\{bottom}\n  \\end{{tabular}}\n\\end{{table}}\n"
    ));
    Some(tex)
}

impl App {
    pub(super) fn paper_table(&mut self) {
        self.paper_drafts
            .retain(|id, _| self.editor.document(*id).is_some());
        let Some(doc) = self.editor.active() else {
            return;
        };
        if let Some(target) = self.paper_drafts.get(&doc.id).cloned() {
            let id = doc.id;
            let Some(draft) = doc.text().rope().map(|r| r.to_string()) else {
                return;
            };
            let Some(dest) = self.editor.document(target.source).filter(|d| {
                d.revision == target.revision
                    && d.highlighter.language().id == "latex"
                    && d.edits_text()
                    && d.readonly_reason().is_none()
            }) else {
                self.flash("El documento original cambió o se cerró. Se conserva el borrador sin insertar.");
                return;
            };
            let Some(source) = dest.text().rope() else {
                return;
            };
            let booktabs = source.lines().any(|l| {
                let line = l.to_string();
                let code = line.split('%').next().unwrap_or_default();
                code.contains(r"\usepackage") && code.contains("booktabs")
            });
            let Some(tex) = render(&draft, &target.label, booktabs) else {
                self.flash(
                    "Mantén un título y una tabla con el mismo número de columnas en cada fila.",
                );
                return;
            };
            let Some(index) = self.editor.index_of(target.source) else {
                return;
            };
            self.activate_tab(index);
            let Some(doc) = self
                .editor
                .active_mut()
                .filter(|d| d.id == target.source && d.revision == target.revision)
            else {
                return;
            };
            let start = target.selection.from();
            doc.set_selections(vec![target.selection], 0);
            let len = tex.chars().count();
            self.run(Command::Paste(tex));
            if let Some(doc) = self
                .editor
                .active()
                .filter(|d| d.id == target.source && d.revision != target.revision)
            {
                self.paper_drafts.insert(
                    id,
                    Target {
                        revision: doc.revision,
                        selection: Selection::new(start, start + len),
                        ..target
                    },
                );
                self.flash(if booktabs{"Tabla insertada con booktabs"}else{"Tabla insertada con líneas simples. Usa \\usepackage{booktabs} para el estilo paper."});
            }
            return;
        }
        if doc.highlighter.language().id != "latex"
            || !doc.edits_text()
            || doc.readonly_reason().is_some()
            || doc.has_cursors()
        {
            self.flash("Coloca un cursor en el código LaTeX para crear una tabla.");
            return;
        }
        let Some(rope) = doc.text().rope() else {
            return;
        };
        let source = rope.to_string();
        let mut number = 1;
        while source.contains(&format!("\\label{{tab:resultados-{number}}}")) {
            number += 1
        }
        let target = Target {
            source: doc.id,
            revision: doc.revision,
            selection: doc.selection,
            label: format!("resultados-{number}"),
        };
        let grid = if doc.selection.is_empty() {
            GRID.to_string()
        } else {
            let text = rope.slice(doc.selection.range()).to_string();
            let Some(table) = cells::from_tsv(&text) else {
                self.flash(
                    "Usa un cursor sin selección o selecciona filas separadas por tabulaciones.",
                );
                return;
            };
            table
        };
        self.new_file_with_text(
            format!("# Resultados del estudio\n\n{grid}\n"),
            winc_syntax::find("markdown"),
        );
        if let Some(doc) = self.editor.active().filter(|d| d.id != target.source) {
            self.paper_drafts.insert(doc.id, target);
            self.set_preview_mode(PreviewMode::Preview);
            self.flash(
                "Edita el título y las celdas. Para insertar, busca «Tabla paper» en la paleta.",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paper_table_escapes_content_and_preserves_alignment() {
        let output = render(
            "# Valor 50%\n| Nombre | Grupo | Media |\n| :--- | :---: | ---: |\n| A&B | X_1 | 2,4 |",
            "datos",
            true,
        )
        .unwrap();
        assert!(output.contains(r"\caption{Valor 50\%}"));
        assert!(output.contains(r"{@{}lcr@{}}"));
        assert!(output.contains(r"A\&B & X\_1 & 2,4 \\"));
        assert!(output.contains(r"\bottomrule"));
        assert!(render("# Tabla\n| A | B |\n| --- | --- |\n| Uno |", "datos", false).is_none());
    }
}
