//! LaTeX graphics paths are literal file names, not Markdown URLs.
use std::io;
use std::path::{Path, PathBuf};
use winc_editor::{Document, paste::Snippet};

pub(super) fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|x| x.to_str())
        .is_some_and(|ext| {
            ["png", "jpg", "jpeg", "pdf"]
                .iter()
                .any(|x| ext.eq_ignore_ascii_case(x))
        })
}

pub(super) fn safe(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_alphanumeric() || " _-./()".contains(c))
}

pub(super) fn argument(before: &str) -> Option<&str> {
    let (prefix, query) = before.rsplit_once('{')?;
    if !safe(query) {
        return None;
    }
    let mut prefix = prefix.trim_end();
    while let Some(rest) = prefix.strip_suffix(']') {
        prefix = rest.rsplit_once('[')?.0.trim_end();
    }
    let left = prefix
        .trim_end_matches('*')
        .strip_suffix(r"\includegraphics")?;
    if left.chars().rev().take_while(|&c| c == '\\').count() % 2 != 0 {
        return None;
    }
    let mut escaped = false;
    for c in left.chars() {
        if c == '%' && !escaped {
            return None;
        }
        escaped = c == '\\' && !escaped;
    }
    Some(query)
}

pub(super) fn in_argument(doc: &Document) -> Option<usize> {
    let rope = doc.text().rope()?;
    let pos = doc.selection.from();
    let from = rope
        .line_to_char(rope.char_to_line(pos))
        .max(pos.saturating_sub(512));
    let before = rope.slice(from..pos).to_string();
    Some(pos - argument(&before)?.chars().count())
}

fn slug(name: &str) -> String {
    let slug = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    if slug.is_empty() {
        "imagen".into()
    } else {
        slug
    }
}

pub(super) fn prepare(
    dir: &Path,
    files: Vec<PathBuf>,
    png: Option<Vec<u8>>,
    inline: bool,
    source: &ropey::Rope,
    created: &mut Vec<PathBuf>,
) -> io::Result<Snippet> {
    let folder = dir.join("figuras");
    let mut paths = Vec::new();
    let mut save = |name: &str, bytes: &[u8]| -> io::Result<String> {
        let path = winc_editor::paste::save_image(&folder, name, bytes)?;
        let relative = format!("figuras/{}", path.file_name().unwrap().to_string_lossy());
        created.push(path);
        Ok(relative)
    };
    if let Some(bytes) = png {
        paths.push(save("imagen.png", &bytes)?);
    }
    for file in files {
        let meta = winc_backend::fs::metadata(&file)?;
        if !meta.is_file() {
            return Err(io::Error::other("Se esperaba un archivo de imagen"));
        }
        if let Some(relative) = winc_backend::relative_lossy(&file, dir)
            && safe(&relative.replace(std::path::MAIN_SEPARATOR, "/"))
        {
            paths.push(relative.replace(std::path::MAIN_SEPARATOR, "/"));
        } else {
            if meta.len > 64 * 1024 * 1024 {
                return Err(io::Error::other("La imagen supera los 64 MiB"));
            }
            let stem = slug(&file.file_stem().unwrap_or_default().to_string_lossy());
            let ext = file
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase();
            paths.push(save(
                &format!("{stem}.{ext}"),
                &winc_backend::fs::read(&file)?,
            )?);
        }
    }
    if !created.is_empty() {
        created.push(folder)
    }
    if inline {
        return Ok(Snippet {
            text: paths.remove(0),
            placeholder: None,
        });
    }
    let mut text = String::new();
    let mut placeholder = None;
    let existing = source.to_string();
    for path in &paths {
        let stem = slug(
            &Path::new(path)
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy(),
        );
        let mut label = stem.clone();
        let mut i = 1;
        while existing.contains(&format!("\\label{{fig:{label}}}"))
            || text.contains(&format!("\\label{{fig:{label}}}"))
        {
            i += 1;
            label = format!("{stem}-{i}");
        }
        if !text.is_empty() {
            text.push('\n')
        }
        text.push_str(&format!("\\begin{{figure}}[htbp]\n  \\centering\n  \\includegraphics[width=0.8\\linewidth]{{{path}}}\n  \\caption{{"));
        let at = text.chars().count();
        text.push_str("Descripción de la figura");
        if paths.len() == 1 {
            placeholder = Some(at..text.chars().count())
        }
        text.push_str(&format!("}}\n  \\label{{fig:{label}}}\n\\end{{figure}}\n"));
    }
    Ok(Snippet { text, placeholder })
}
