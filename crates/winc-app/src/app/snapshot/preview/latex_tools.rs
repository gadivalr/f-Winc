use super::*;
use crate::app::preview::markdown::suggest::Hit;
use winit::keyboard::{Key, NamedKey};

#[test]
fn latex_suggestions_use_buffer_includes_and_bibliography() {
    let dir = sample_folder("latex-completions");
    let file = dir.join("paper.tex");
    std::fs::create_dir_all(dir.join("parts")).unwrap();
    std::fs::write(dir.join("parts/a.tex"), r"\caption{Map}\label{fig:map}").unwrap();
    std::fs::write(
        dir.join("refs.bib"),
        r#"@article{ramirez2024,
        title = {Geometría aplicada},
        year = {2024}
    }"#,
    )
    .unwrap();
    std::fs::write(&file, "\\input{parts/a}\n% \\label{fig:hidden}\n").unwrap();
    let mut app = app_with(&file, false);
    let end = app.editor.active().unwrap().text().end_pos();
    app.editor.active_mut().unwrap().selection = winc_core::Selection::point(end);
    paint(&mut app);
    app.track_suggest();
    app.run(Command::Insert(
        r"\section{Álgebra}\label{sec:alg} Véase \ref{".into(),
    ));
    app.track_suggest();
    paint(&mut app);
    let hits = &app.preview.markdown.suggest.hits;
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(matches!(&hits[0],Hit::Reference(key,detail) if key=="fig:map" && detail=="Map"));
    assert!(app.suggest_key(&Key::Named(NamedKey::ArrowDown)));
    assert!(app.suggest_key(&Key::Named(NamedKey::Tab)));
    assert!(
        doc_text(&app).ends_with(r"\ref{sec:alg}"),
        "{}",
        doc_text(&app)
    );
    app.track_suggest();
    app.run(Command::Insert(r" \cite{other, geo".into()));
    app.track_suggest();
    paint(&mut app);
    assert!(app.suggest_key(&Key::Named(NamedKey::Enter)));
    assert!(
        doc_text(&app).ends_with(r"\cite{other, ramirez2024}"),
        "{}",
        doc_text(&app)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn latex_formula_follows_typing_hover_and_escape() {
    let dir = sample_folder("latex-formula-tip");
    let path = dir.join("math.tex");
    std::fs::write(&path, "").unwrap();
    let mut app = app_with(&path, true);
    paint(&mut app);
    app.track_formula();
    app.run(Command::Insert(r"$\frac{1}{2}".into()));
    app.track_formula();
    paint(&mut app);
    assert_eq!(app.formula_tip(false).unwrap().1, r"\frac{1}{2}");
    app.dismiss_formula();
    assert!(app.formula_tip(false).is_none());
    app.run(Command::Insert("$".into()));
    app.track_formula();
    paint(&mut app);
    let (x, y) = app.anchor_point(3).unwrap();
    app.on_mouse_move(x + 1., y + app.fonts.line_height / 2.);
    assert_eq!(app.formula_tip(true).unwrap().1, r"\frac{1}{2}");
    app.overlays.tooltip.since =
        Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
    paint(&mut app);
    assert_eq!(doc_text(&app), r"$\frac{1}{2}$");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn latex_completion_respects_existing_braces_and_following_prose() {
    for (name, suffix, expected) in [
        ("latex-closed", "} fin", "} fin"),
        ("latex-prose", "texto final", "}texto final"),
    ] {
        let dir = sample_folder(name);
        let path = dir.join("main.tex");
        let prefix = r"\label{eq:π} Véase ";
        std::fs::write(&path, format!("{prefix}{suffix}")).unwrap();
        let mut app = app_with(&path, false);
        app.editor.active_mut().unwrap().selection =
            winc_core::Selection::point(prefix.chars().count());
        paint(&mut app);
        app.track_suggest();
        app.run(Command::Insert(r"\eqref{eq:".into()));
        app.track_suggest();
        paint(&mut app);
        assert!(app.suggest_key(&Key::Named(NamedKey::Tab)));
        assert_eq!(doc_text(&app), format!("{prefix}\\eqref{{eq:π{expected}"));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn spelling_templates_open_separate_latex_documents() {
    use crate::keymap::Action;
    let file = sample_folder("spanish-templates").join("original.tex");
    std::fs::write(&file, "Original").unwrap();
    let mut app = app_with(&file, false);
    let original = app.editor.active().unwrap().id;
    for (action, title) in [
        (Action::TemplateInforme, "Título del informe"),
        (Action::TemplateInformeUdec, "UNIVERSIDAD DE CONCEPCIÓN"),
        (Action::TemplateTesis, "Título de la tesis"),
        (Action::TemplateArticulo, "Título del artículo"),
    ] {
        assert!(app.run_action(action));
        let doc = app.editor.active().unwrap();
        assert!(doc.path.is_none());
        assert_eq!(doc.highlighter.language().id, "latex");
        assert!(doc.text().rope().unwrap().to_string().contains(title));
    }
    assert_eq!(
        app.editor
            .document(original)
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string(),
        "Original"
    );
}

#[test]
#[ignore = "requires Hunspell and a Spanish dictionary"]
fn spelling_replacement_is_undoable() {
    let file = sample_folder("spanish-replace").join("paper.tex");
    std::fs::write(&file, "¡Qué ortografia!").unwrap();
    let mut app = app_with(&file, false);
    let now = std::time::Instant::now();
    app.spelling_tick(now);
    app.spelling_tick(now + std::time::Duration::from_secs(1));
    paint(&mut app);
    let doc = app.editor.active_mut().unwrap();
    doc.selection = winc_core::Selection::point(8);
    let n = app.spelling.prepare(doc).unwrap();
    let choice = (0..n)
        .find(|&i| app.spelling.label(i) == "ortografía")
        .unwrap();
    app.correct_spelling(Some(choice));
    assert_eq!(
        app.editor
            .active()
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string(),
        "¡Qué ortografía!"
    );
    app.run(Command::Undo);
    assert_eq!(
        app.editor
            .active()
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string(),
        "¡Qué ortografia!"
    );
}

#[test]
fn latex_figure_paste_and_paths() {
    let dir = sample_folder("latex-figure-paste");
    let path = dir.join("main.tex");
    std::fs::write(&path, "").unwrap();
    let mut app = app_with(&path, false);
    app.clipboard.copied_image = Some(b"first".to_vec());
    app.paste();
    let doc = app.editor.active().unwrap();
    assert_eq!(
        doc.text_range(doc.selection.from(), doc.selection.to())
            .unwrap(),
        "Descripción de la figura"
    );
    assert!(
        doc.text()
            .rope()
            .unwrap()
            .to_string()
            .contains(r"\includegraphics[width=0.8\linewidth]{figuras/imagen.png}")
    );
    let end = doc.text().end_pos();
    app.select(end, end);
    app.run(Command::Paste(r"\includegraphics{}".into()));
    let end = app.editor.active().unwrap().text().end_pos() - 1;
    app.select(end, end);
    app.paste();
    assert_eq!(
        std::fs::read(dir.join("figuras/imagen.png")).unwrap(),
        b"first"
    );
    assert!(
        app.editor
            .active()
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string()
            .ends_with(r"\includegraphics{figuras/imagen-1.png}")
    );
}

#[test]
fn latex_graphics_suggestions_preserve_spaces_and_braces() {
    let dir = sample_folder("latex-image-completion");
    let path = dir.join("main.tex");
    std::fs::create_dir_all(dir.join("figuras")).unwrap();
    std::fs::write(dir.join("figuras/datos 1.pdf"), "").unwrap();
    std::fs::write(dir.join("figuras/datos.tex"), "").unwrap();
    std::fs::write(&path, "} texto").unwrap();
    let mut app = app_with(&path, false);
    paint(&mut app);
    app.track_suggest();
    app.run(Command::Paste(
        r"\includegraphics[width=\linewidth]{figuras/dat".into(),
    ));
    app.track_suggest();
    app.track_suggest();
    assert_eq!(app.preview.markdown.suggest.hits.len(), 1);
    app.accept_suggest(0);
    assert_eq!(
        app.editor
            .active()
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string(),
        r"\includegraphics[width=\linewidth]{figuras/datos 1.pdf} texto"
    );
}

#[test]
fn latex_paper_table_live_roundtrip() {
    let path = sample_folder("latex-grid").join("main.tex");
    let source = "\\usepackage{booktabs}\n\\begin{document}\n";
    std::fs::write(&path, format!("{source}\\end{{document}}")).unwrap();
    let mut app = app_with(&path, false);
    let at = source.chars().count();
    app.select(at, at);
    let id = app.editor.active().unwrap().id;
    assert!(app.run_action(crate::keymap::Action::PaperTable));
    settle(&mut app);
    assert!(app.markdown_live());
    let draft = app.editor.active().unwrap().id;
    app.paper_table();
    let doc = app.editor.active().unwrap();
    assert_eq!(doc.id, id);
    let result = doc.text().rope().unwrap().to_string();
    assert!(result.contains(r"\toprule"));
    assert!(result.contains(r"\begin{tabular}{@{}lrr@{}}"));
    assert!(result.ends_with("\\end{table}\n\\end{document}"));
    app.activate_tab(app.editor.index_of(draft).unwrap());
    app.paper_table();
    assert_eq!(
        app.editor
            .active()
            .unwrap()
            .text()
            .rope()
            .unwrap()
            .to_string(),
        result
    );
}
