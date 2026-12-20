//! Local Spanish spelling for prose. Hunspell runs only after editing pauses.
use super::{App, UserEvent};
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    io::Write,
    ops::Range,
    process::{Command, Stdio},
    sync::{LazyLock, mpsc},
    time::{Duration, Instant},
};
use winc_editor::{Document, DocumentId};

type Key = (DocumentId, u64, &'static str, usize);
type Cache = HashMap<String, Option<Vec<String>>>;

#[derive(Clone)]
struct Typo {
    span: Range<usize>,
    word: String,
    choices: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Spelling {
    disabled: bool,
    wanted: Option<Key>,
    due: Option<Instant>,
    pending: Option<mpsc::Receiver<(Key, Cache, Option<Vec<Typo>>)>>,
    cache: Cache,
    checked: Option<Key>,
    errors: Vec<Typo>,
    ignored: HashSet<String>,
    menu: Option<(Key, Typo)>,
}

fn matches_doc(key: Key, doc: &Document) -> bool {
    key.0 == doc.id && key.1 == doc.revision && key.2 == doc.highlighter.language().id
}

impl Spelling {
    pub(crate) fn errors(
        &self,
        doc: &Document,
        row: Range<usize>,
    ) -> impl Iterator<Item = Range<usize>> + '_ {
        let valid = self.checked.is_some_and(|k| matches_doc(k, doc));
        let first = self.errors.partition_point(|t| t.span.end <= row.start);
        self.errors[first..]
            .iter()
            .take_while(move |t| valid && t.span.start < row.end)
            .map(move |t| t.span.start.max(row.start)..t.span.end.min(row.end))
    }

    pub(super) fn prepare(&mut self, doc: &Document) -> Option<usize> {
        self.menu = None;
        let key = self.checked.filter(|&k| matches_doc(k, doc))?;
        let typo = self
            .errors
            .iter()
            .find(|t| t.span.start <= doc.selection.from() && doc.selection.to() <= t.span.end)?;
        self.menu = Some((key, typo.clone()));
        Some(typo.choices.len())
    }

    pub(super) fn label(&self, i: usize) -> &str {
        self.menu
            .as_ref()
            .and_then(|(_, t)| t.choices.get(i))
            .map_or("", String::as_str)
    }
}

impl App {
    pub(super) fn toggle_spelling(&mut self) {
        let disabled = !self.spelling.disabled;
        self.spelling = Spelling {
            disabled,
            ignored: std::mem::take(&mut self.spelling.ignored),
            ..Default::default()
        };
        self.flash(if disabled {
            "Corrector en español desactivado"
        } else {
            "Corrector en español activado"
        });
        self.request_redraw();
    }

    pub(super) fn correct_spelling(&mut self, index: Option<usize>) {
        let Some((key, typo)) = self.spelling.menu.take() else {
            return;
        };
        let Some(doc) = self
            .editor
            .active_mut()
            .filter(|d| matches_doc(key, d) && d.readonly_reason().is_none())
        else {
            return;
        };
        if let Some(i) = index {
            if let Some(choice) = typo.choices.get(i) {
                doc.set_selections(
                    vec![winc_core::Selection::new(typo.span.start, typo.span.end)],
                    0,
                );
                self.run(winc_editor::Command::Paste(choice.clone()));
            }
        } else {
            self.spelling.errors.retain(|t| t.word != typo.word);
            self.spelling.ignored.insert(typo.word);
            self.request_redraw();
        }
    }

    pub(super) fn spelling_tick(&mut self, now: Instant) -> Option<Instant> {
        let state = &mut self.spelling;
        if state.disabled || state.pending.is_some() {
            return None;
        }
        let doc = self.editor.active()?;
        let lang = doc.highlighter.language().id;
        if !matches!(lang, "latex" | "markdown" | "text")
            || !doc.shows_text()
            || doc.is_large()
            || doc.readonly_reason().is_some()
        {
            return None;
        }
        let source = doc.text().rope()?;
        let (line, _) = doc.line_and_part(doc.scroll_line as usize);
        let block = line / 32 * 32;
        let key = (doc.id, doc.revision, lang, block);
        if state.wanted != Some(key) {
            state.wanted = Some(key);
            state.due = Some(now + Duration::from_millis(350));
        }
        let due = state.due?;
        if now < due {
            return Some(due);
        }
        state.due = None;
        let source = source.clone();
        let (tx, rx) = mpsc::channel();
        state.pending = Some(rx);
        let mut cache = std::mem::take(&mut state.cache);
        self.spawn_blocking_then(UserEvent::SpellingReady, move || {
            let start = source.line_to_char(block.saturating_sub(128));
            let from = source.line_to_char(block);
            let end = source
                .line_to_char((block + 160).min(source.len_lines()))
                .min(from + 48000);
            let start = start.max(from.saturating_sub(24000));
            let text = source.slice(start..end).to_string();
            let result = check(&text, lang, start, from, &mut cache);
            let _ = tx.send((key, cache, result));
        });
        None
    }

    pub(super) fn poll_spelling(&mut self) {
        let state = &mut self.spelling;
        let Some((key, cache, result)) = state.pending.as_ref().and_then(|rx| rx.try_recv().ok())
        else {
            return;
        };
        state.pending = None;
        state.cache = cache;
        state.checked = Some(key);
        if let Some(mut errors) = result {
            errors.retain(|t| !state.ignored.contains(&t.word));
            state.errors = errors;
        } else {
            state.errors.clear();
            state.disabled = true;
            self.flash(
                "Corrector desactivado. Se necesita Hunspell con el diccionario es_CL o es_ES.",
            );
        }
        self.request_redraw();
    }
}

fn words(text: &str, lang: &str, start: usize, from: usize) -> Vec<(Range<usize>, String)> {
    static TEX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?sx)
            \\begin\{(?:align|equation|gather|verbatim|lstlisting|tikzpicture|tabular|math|displaymath)\*?\}
            .*?\\end\{(?:align|equation|gather|verbatim|lstlisting|tikzpicture|tabular|math|displaymath)\*?\}
            | \\\[.*?\\\] | \\\(.*?\\\) | \$\$.*?\$\$ | \$[^\n$]*\$ | %[^\n]*
            | \\addcontentsline\{[^}]*\}\{[^}]*\}
            | \\(?:begin|end|documentclass|usepackage|geometry|includegraphics|include|input|label|
                   [a-zA-Z]*ref|[a-zA-Z]*cite[a-zA-Z]*|bibliography[a-zA-Z]*|url|path|bibitem|
                   texttt|pagestyle|pagenumbering|setlength|hspace|vspace|rule|newcommand)
              \*?(?:\[[^\]\n]*\])*\{[^}\n]*\}
            | \\[a-zA-Z]+\*?(?:\[[^\]\n]*\])* | \\.
        ").unwrap()
    });
    static MD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?sx)
            \x60{3}.*?\x60{3} | ~~~.*?~~~ | \x60[^\n\x60]*\x60
            | \]\([^)\n]*\) | <[^>\n]*> | \$\$.*?\$\$ | \$[^\n$]*\$
        ",
        )
        .unwrap()
    });
    static TOKEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"https?://\S+|www\.\S+|\S+@\S+|\w+").unwrap());
    let mut skip = match lang {
        "latex" => Some(&*TEX),
        "markdown" => Some(&*MD),
        _ => None,
    }
    .into_iter()
    .flat_map(|re| re.find_iter(text))
    .peekable();
    let mut result = Vec::new();
    let (mut byte, mut pos) = (0, start);
    for m in TOKEN.find_iter(text) {
        while skip.peek().is_some_and(|s| s.end() <= m.start()) {
            skip.next();
        }
        if skip.peek().is_some_and(|s| s.start() < m.end()) {
            continue;
        }
        let word = m.as_str();
        let letters = word.chars().count();
        if word.len() > 48
            || letters < 2
            || word.chars().all(char::is_uppercase)
            || !word
                .chars()
                .all(|c| c.is_ascii_alphabetic() || "áéíóúñüÁÉÍÓÚÑÜ".contains(c))
        {
            continue;
        }
        pos += text[byte..m.start()].chars().count();
        byte = m.start();
        if pos >= from {
            result.push((pos..pos + letters, word.to_owned()))
        }
    }
    result
}

fn check(
    text: &str,
    lang: &str,
    start: usize,
    from: usize,
    cache: &mut Cache,
) -> Option<Vec<Typo>> {
    if cache.len() > 16000 {
        cache.clear();
    }
    let tokens = words(text, lang, start, from);
    let mut seen = HashSet::new();
    let unknown: Vec<_> = tokens
        .iter()
        .map(|(_, w)| w.as_str())
        .filter(|w| !cache.contains_key(*w) && seen.insert(*w))
        .collect();
    // Each request fits in the stdin pipe even if Hunspell fills stdout.
    for batch in unknown.chunks(64) {
        let answers = query(batch, "es_CL").or_else(|| query(batch, "es_ES"))?;
        for (word, choices) in batch.iter().zip(answers) {
            cache.insert((*word).into(), choices);
        }
    }
    Some(
        tokens
            .into_iter()
            .filter_map(|(span, word)| {
                let choices = cache.get(&word)?.clone()?;
                Some(Typo {
                    span,
                    word,
                    choices,
                })
            })
            .collect(),
    )
}

fn query(batch: &[&str], dict: &str) -> Option<Vec<Option<Vec<String>>>> {
    let mut cmd = Command::new("hunspell");
    #[cfg(unix)]
    cmd.current_dir("/");
    let mut child = cmd
        .args(["-a", "-i", "UTF-8", "-d", dict])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let input: String = batch.iter().map(|w| format!("^{w}\n")).collect();
    let sent = child.stdin.take()?.write_all(input.as_bytes());
    let out = child.wait_with_output().ok()?;
    if sent.is_err() || !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let replies: Vec<_> = text
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|line| {
            if line.starts_with(['&', '#', '?']) {
                Some(
                    line.split_once(": ")
                        .map(|(_, s)| s.split(", ").take(4).map(String::from).collect())
                        .unwrap_or_default(),
                )
            } else {
                None
            }
        })
        .collect();
    (replies.len() == batch.len()).then_some(replies)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spelling_prose() {
        let src = r"\section{Árbol y canción} \label{invalida} $x=\alpha$ \begin{align}foo\end{align} % prueba";
        let got = words(src, "latex", 0, 0);
        assert_eq!(
            got,
            vec![(9..14, "Árbol".into()), (17..24, "canción".into())]
        );
        assert_eq!(
            words(
                "¡Hola! `foo` [mundo](ruta) https://example.com",
                "markdown",
                0,
                0
            )
            .len(),
            2
        );
    }
    #[test]
    #[ignore = "requires Hunspell and a Spanish dictionary"]
    fn spelling_real() {
        let errors = check(
            "El árbol tiene una faltá de ortografia.",
            "text",
            0,
            0,
            &mut Cache::new(),
        )
        .unwrap();
        assert!(
            errors
                .iter()
                .any(|t| t.word == "ortografia" && t.choices.contains(&"ortografía".to_string()))
        );
    }
}
