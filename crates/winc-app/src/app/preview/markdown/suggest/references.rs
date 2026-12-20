//! Completado de claves LaTeX. Cada argumento nuevo recibe su propio índice.
//! El hilo de dibujo filtra los resultados sin acceder al disco.

use super::*;
use ropey::Rope;
use std::collections::{BTreeMap, HashSet};
use std::sync::mpsc;
use winc_core::Selection;

type Entries = BTreeMap<String, String>;
#[derive(Default)]
pub(super) struct Index {
    rows: Entries,
    pending: Option<mpsc::Receiver<Entries>>,
}

fn uncomment(line: &str) -> &str {
    let mut escape = false;
    for (at, ch) in line.char_indices() {
        if ch == '%' && !escape {
            return &line[..at];
        }
        escape = ch == '\\' && !escape;
    }
    line
}

fn key_char(c: char) -> bool {
    !c.is_whitespace() && !matches!(c, '{' | '}' | ',' | '\\' | '%' | '$' | '[' | ']')
}

pub(super) fn context(before: &str) -> Option<(Kind, &str)> {
    if uncomment(before) != before {
        return None;
    }
    let (prefix, list) = before.rsplit_once('{')?;
    let mut prefix = prefix.trim_end();
    while let Some(rest) = prefix.strip_suffix(']') {
        prefix = rest.rsplit_once('[')?.0.trim_end();
    }
    let (left, command) = prefix.rsplit_once('\\')?;
    if left.chars().rev().take_while(|&c| c == '\\').count() % 2 != 0 {
        return None;
    }
    let kind = match command.trim_end_matches('*') {
        "ref" | "eqref" | "pageref" | "autoref" | "cref" | "Cref" | "nameref" => Kind::Reference,
        "cite" | "citep" | "citet" | "parencite" | "textcite" | "autocite" | "nocite"
        | "footcite" => Kind::Citation,
        _ => return None,
    };
    if list.contains(['}', '{', '\\']) {
        return None;
    }
    let query = list.rsplit(',').next()?.trim_start();
    query.chars().all(key_char).then_some((kind, query))
}

impl App {
    pub(super) fn reference_hits(&mut self, kind: Kind, query: &str, new: bool) -> Vec<Hit> {
        if new
            && let Some(doc) = self.editor.active()
            && let Some(text) = doc.text().rope()
        {
            let source = text.clone();
            let path = doc.path.clone();
            let root = self.editor.root().map(Path::to_path_buf);
            let (tx, rx) = mpsc::channel();
            self.preview.markdown.suggest.references = Index {
                rows: Entries::new(),
                pending: Some(rx),
            };
            self.spawn_then(UserEvent::LatexReferencesReady, move || {
                let _ = tx.send(collect(&source, path.as_deref(), root.as_deref(), kind));
            });
        }
        let query = query.to_lowercase();
        let mut matches: Vec<_> = self
            .preview
            .markdown
            .suggest
            .references
            .rows
            .iter()
            .filter_map(|(key, detail)| {
                let lower = key.to_lowercase();
                let rank = if lower.starts_with(&query) {
                    0
                } else if lower.contains(&query) {
                    1
                } else if detail.to_lowercase().contains(&query) {
                    2
                } else {
                    return None;
                };
                Some((rank, key, detail))
            })
            .collect();
        matches.sort_unstable();
        matches
            .into_iter()
            .take(128)
            .map(|(_, k, d)| Hit::Reference(k.clone(), d.clone()))
            .collect()
    }

    pub(in crate::app) fn poll_references(&mut self) {
        let suggest = &mut self.preview.markdown.suggest;
        if let Some(rows) = suggest
            .references
            .pending
            .as_ref()
            .and_then(|rx| rx.try_recv().ok())
        {
            suggest.references = Index {
                rows,
                pending: None,
            };
            if matches!(suggest.at, Some((_, _, Kind::Reference | Kind::Citation))) {
                suggest.basis = None;
                self.request_redraw();
            }
        }
    }

    pub(super) fn insert_reference(&mut self, start: usize, mut key: String) {
        let Some(doc) = self.editor.active_mut() else {
            return;
        };
        let Some(text) = doc.text().rope() else {
            return;
        };
        let mut end = doc.selection.head;
        for c in text.chars_at(end).take(512) {
            if !key_char(c) {
                break;
            }
            end += 1;
        }
        // Reemplazar el sufijo solo dentro de una clave delimitada. Al escribir
        // delante de una palabra normal, conservar todo lo que sigue al cursor.
        let next = text.get_char(end);
        if !matches!(next, Some('}' | ',')) {
            end = doc.selection.head;
            key.push('}');
        }
        let after = start + key.chars().count() + usize::from(next == Some('}'));
        doc.selection = Selection::new(start, end);
        let id = doc.id;
        self.run(winc_editor::Command::Paste(key));
        if let Some(doc) = self.editor.active_mut().filter(|d| d.id == id) {
            doc.selection = Selection::point(after.min(doc.text().end_pos()));
            self.preview.markdown.suggest.dismissed = Some((id, start));
        }
        self.request_redraw();
    }
}

fn add(rows: &mut Entries, key: &str, detail: &str) {
    let key = key.trim();
    if !key.is_empty() && key.len() <= 256 && key.chars().all(key_char) && rows.len() < 10000 {
        rows.entry(key.to_owned())
            .or_insert_with(|| detail.chars().take(100).collect());
    }
}

fn tex_entries(text: &str, name: &str, kind: Kind, rows: &mut Entries, files: &mut Vec<PathBuf>) {
    let mut title = "";
    for line in text.lines() {
        let line = uncomment(line);
        for part in line.split('\\').skip(1) {
            let Some((cmd, rest)) = part.split_once('{') else {
                continue;
            };
            let Some((arg, _)) = rest.split_once('}') else {
                continue;
            };
            let cmd = cmd.trim_end().trim_end_matches('*');
            match cmd {
                "caption" | "section" | "subsection" | "chapter" => title = arg,
                "label" if kind == Kind::Reference => {
                    add(rows, arg, if title.is_empty() { name } else { title })
                }
                "bibitem" if kind == Kind::Citation => add(rows, arg, name),
                "input" | "include" | "bibliography" | "addbibresource" if files.len() < 128 => {
                    for item in arg.split(',').take(32) {
                        let mut path = PathBuf::from(item.trim());
                        if path.extension().is_none() {
                            path.set_extension(if matches!(cmd, "input" | "include") {
                                "tex"
                            } else {
                                "bib"
                            });
                        }
                        files.push(path);
                    }
                }
                _ => {}
            }
        }
    }
}

fn bib_entries(text: &str, name: &str, rows: &mut Entries) {
    for entry in text.split('@').skip(1) {
        let Some((kind, rest)) = entry.split_once(['{', '(']) else {
            continue;
        };
        if matches!(
            kind.trim().to_ascii_lowercase().as_str(),
            "comment" | "preamble" | "string"
        ) {
            continue;
        }
        let Some((key, fields)) = rest.split_once(',') else {
            continue;
        };
        let title = std::iter::once(fields)
            .chain(fields.match_indices(',').map(|(i, _)| &fields[i + 1..]))
            .find_map(|s| {
                let s = s.trim_start();
                if !s.get(..5)?.eq_ignore_ascii_case("title") {
                    return None;
                }
                let value = s[5..].trim_start().strip_prefix('=')?.trim_start();
                let mut depth = 0usize;
                let mut quoted = false;
                let mut escaped = false;
                for (i, c) in value.char_indices() {
                    if !escaped {
                        match c {
                            '{' => depth += 1,
                            '}' if depth > 0 => depth -= 1,
                            '"' if depth == 0 => quoted = !quoted,
                            ',' | '}' | ')' if depth == 0 && !quoted => return Some(&value[..i]),
                            _ => {}
                        }
                    }
                    escaped = c == '\\' && !escaped;
                }
                Some(value)
            });
        let label = title.map(|t| {
            t.trim()
                .trim_matches(['{', '}', '"'])
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        });
        add(rows, key, label.as_deref().unwrap_or(name));
    }
}

fn collect(source: &Rope, path: Option<&Path>, root: Option<&Path>, kind: Kind) -> Entries {
    let mut rows = Entries::new();
    let mut extra = Vec::new();
    let name = |p: &Path| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let file = path.map(name).unwrap_or_default();
    tex_entries(
        &source
            .slice(..source.len_chars().min(2_000_000))
            .to_string(),
        &file,
        kind,
        &mut rows,
        &mut extra,
    );
    let Some(path) = path.filter(|p| !winc_backend::is_remote(p)) else {
        return rows;
    };
    let Some(dir) = path.parent() else {
        return rows;
    };
    let root = root.filter(|r| path.starts_with(r)).unwrap_or(dir);
    let Ok(boundary) = root.canonicalize() else {
        return rows;
    };
    let mut seen = HashSet::from([path.canonicalize().unwrap_or_else(|_| path.to_owned())]);
    let mut queue = std::collections::VecDeque::new();
    for folder in [dir, root] {
        queue.extend(extra.iter().map(|p| folder.join(p)));
        if let Ok(entries) = winc_editor::list_dir(folder) {
            queue.extend(
                entries
                    .into_iter()
                    .filter(|e| e.kind == winc_editor::EntryKind::File)
                    .map(|e| e.path),
            );
        }
        if dir == root {
            break;
        }
    }
    // Límites por consulta para evitar leer un proyecto entero en cada argumento.
    let mut budget = 8u64 * 1024 * 1024;
    while let Some(path) = queue.pop_front() {
        if seen.len() > 128 || budget == 0 {
            break;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        let bib = ext.eq_ignore_ascii_case("bib");
        if !(ext.eq_ignore_ascii_case("tex") || bib && kind == Kind::Citation) {
            continue;
        }
        let Ok(path) = path.canonicalize() else {
            continue;
        };
        if !path.starts_with(&boundary) || !seen.insert(path.clone()) {
            continue;
        }
        let Ok(meta) = winc_backend::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len > budget.min(4 * 1024 * 1024) {
            continue;
        }
        budget -= meta.len;
        let Ok(text) = winc_backend::fs::read_to_string(&path) else {
            continue;
        };
        if bib {
            bib_entries(&text, &name(&path), &mut rows);
        } else {
            extra.clear();
            tex_entries(&text, &name(&path), kind, &mut rows, &mut extra);
            for p in &extra {
                queue.push_front(root.join(p));
                if let Some(parent) = path.parent() {
                    queue.push_front(parent.join(p));
                }
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bibliography_titles_can_contain_commas() {
        let mut rows = Entries::new();
        bib_entries(
            "@book{k, title = {Álgebra, teoría\n y práctica}, year=2000}",
            "a.bib",
            &mut rows,
        );
        assert_eq!(rows["k"], "Álgebra, teoría y práctica");
    }

    #[test]
    fn latex_reference_arguments() {
        assert_eq!(context(r"véase \eqref{eq:"), Some((Kind::Reference, "eq:")));
        assert_eq!(
            context(r"\citep[p. 3]{smith, wal"),
            Some((Kind::Citation, "wal"))
        );
        assert_eq!(context(r"% \ref{x"), None);
        assert_eq!(context(r"\ref{done}"), None);
        assert_eq!(context(r"\\ref{"), None);
        assert_eq!(context(r"\label{fig"), None);
    }
}
