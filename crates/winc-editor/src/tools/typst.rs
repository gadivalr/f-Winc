//! 用本机的 Typst 编译 `.typ` 文档：一次编译成 PDF，错误按文件与行从标准错误读出。
//!
//! Typst 没有多遍排版：`typst compile` 一次运行就得到最终 PDF。它也不写日志文件，
//! 错误以 `error: 信息` 加位置行（`┌─ 路径:行:列`）的形式写到标准错误。

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::tools::latex::{Compiled, Problem};
use crate::tools::shell::Shell;
use crate::tools::shell::process::{self, Cancel, RunError};

/// 一次编译最长运行的时间，与 LaTeX 编译相同。
const COMPILE_LIMIT: Duration = Duration::from_secs(3600);
/// 最多读出的错误条数，与 LaTeX 编译相同。
const MAX_PROBLEMS: usize = 100;

/// 找 `typst` 程序：先看常见安装位置（pacman/cargo 等），找不到再在 `PATH` 里找。
/// 常见位置命中时不必为了找程序去加载一遍用户 shell 的环境，第一次编译也不会等它。
pub fn find(shell: &Shell) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        let mut candidates = vec![
            PathBuf::from("/usr/bin/typst"),
            PathBuf::from("/usr/local/bin/typst"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            candidates.push(home.join(".local/bin/typst"));
            candidates.push(home.join(".cargo/bin/typst"));
        }
        if let Some(found) = candidates
            .into_iter()
            .find(|path| winc_backend::fs::is_file(path))
        {
            return Some(found);
        }
    }
    shell.find("typst")
}

/// 编译文档 `root`：把 PDF 写到 `out` 目录（调用方给出的缓存目录），成功时再复制一份到
/// 主文件所在的目录（覆盖同名文件），与 LaTeX 的行为一致。被 `cancel` 取消时返回 `None`。
///
/// `text` 是编辑器缓冲区里尚未保存的原文（实时编译时）：写到主文件同目录的隐藏临时文件
/// 里编译（相对导入按临时文件所在目录解析，与编译主文件相同），编译完删掉，错误里的路径
/// 再换回主文件。写临时文件失败时退回编译磁盘上的主文件。
pub fn compile(
    shell: &Shell,
    program: &Path,
    root: &Path,
    out: &Path,
    cancel: &Cancel,
    text: Option<&str>,
) -> Option<Compiled> {
    let dir = root.parent().unwrap_or(Path::new("")).to_path_buf();
    let stem = root
        .file_stem()
        .map_or_else(|| "main".to_owned(), |s| s.to_string_lossy().into_owned());
    let pdf = out.join(format!("{stem}.pdf"));
    let _ = std::fs::create_dir_all(out);

    let temp = text.and_then(|text| {
        let path = dir.join(format!(".{stem}.winc-tmp.typ"));
        std::fs::write(&path, text).ok().map(|()| path)
    });
    let input = temp.as_deref().unwrap_or(root);

    // 写成 `./名字`：以 `-` 开头的文件名不会被当作选项。
    let name = input.file_name().map_or_else(OsString::default, |name| {
        let mut path = OsString::from("./");
        path.push(name);
        path
    });

    let mut command = shell.command(program);
    command
        .args(["compile", "--format", "pdf", "--root"])
        .arg(&dir)
        .arg(name)
        .arg(&pdf)
        .current_dir(&dir)
        .stderr(std::process::Stdio::piped());
    let run = process::run_watched(&mut command, Vec::new(), COMPILE_LIMIT, cancel, None);
    if let Some(temp) = &temp {
        let _ = std::fs::remove_file(temp);
    }
    let output = match run {
        Ok(output) => output,
        Err(RunError::Cancelled) if cancel.is_cancelled() => return None,
        Err(e) => {
            return Some(Compiled {
                pdf: false,
                problems: Vec::new(),
                failure: Some(e.to_string()),
            });
        }
    };

    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut problems = problems(&stderr, &dir);
    // 读不出位置的错误算主文件的；临时文件里的错误换回主文件，否则点错误会跳到临时文件。
    for problem in &mut problems {
        let from_temp = temp.as_ref().is_some_and(|temp| {
            problem
                .file
                .as_ref()
                .is_some_and(|file| file == temp || file.file_name() == temp.file_name())
        });
        if problem.file.is_none() || from_temp {
            problem.file = Some(root.to_path_buf());
        }
    }

    let success = output.status.success() && pdf.is_file();
    if success {
        let target = dir.join(format!("{stem}.pdf"));
        if target != pdf {
            let _ = std::fs::copy(&pdf, &target);
        }
    }
    let failure = (!output.status.success() && problems.is_empty()).then(|| {
        stderr
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .find_map(|line| line.strip_prefix("error: ").or(Some(line)))
            .unwrap_or_default()
            .trim()
            .to_owned()
    });

    Some(Compiled {
        pdf: success,
        problems,
        failure,
    })
}

/// Typst 的标准错误编译成错误列表；文件按工作目录 `dir` 解析。
///
/// 格式为 `error: 信息` 后跟一行位置 `┌─ 路径:行:列`：
/// ```text
/// error: unknown variable: foo
///   ┌─ main.typ:3:1
///   │
/// 3 │ #foo()
/// ```
pub fn problems(stderr: &str, dir: &Path) -> Vec<Problem> {
    let lines: Vec<&str> = stderr.lines().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < lines.len() && found.len() < MAX_PROBLEMS {
        let Some(message) = lines[i].trim_start().strip_prefix("error: ") else {
            i += 1;
            continue;
        };
        let message = message.trim().to_owned();
        // 位置行紧跟在错误行之后（中间最多隔一行空行，不会更远）。
        let mut place = None;
        for next in lines.iter().skip(i + 1).take(2) {
            if let Some(rest) = next.trim_start().strip_prefix("┌─") {
                place = parse_place(rest.trim());
                break;
            }
        }
        let (file, line) = match place {
            Some((path, line)) => {
                let file = if path.is_absolute() {
                    path
                } else {
                    dir.join(path)
                };
                (Some(file), Some(line))
            }
            None => (None, None),
        };
        found.push(Problem {
            file,
            line,
            message,
        });
        i += 1;
    }
    found
}

/// `路径:行:列` 解析成路径与行（行从 1 起）；列只用来定位，不保留。
fn parse_place(place: &str) -> Option<(PathBuf, usize)> {
    let (rest, _col) = place.rsplit_once(':')?;
    let (path, line) = rest.rsplit_once(':')?;
    let path = path.trim();
    if path.is_empty() {
        return None;
    }
    Some((PathBuf::from(path), line.trim().parse().ok()?))
}

#[cfg(test)]
mod tests;
