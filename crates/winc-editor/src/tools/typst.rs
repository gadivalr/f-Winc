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

/// 在 `PATH` 里找 `typst` 程序；找不到时返回 `None`。
pub fn find(shell: &Shell) -> Option<PathBuf> {
    shell.find("typst")
}

/// 编译文档 `root`：把 PDF 写到 `out` 目录（调用方给出的缓存目录），成功时再复制一份到
/// 主文件所在的目录（覆盖同名文件），与 LaTeX 的行为一致。被 `cancel` 取消时返回 `None`。
pub fn compile(
    shell: &Shell,
    program: &Path,
    root: &Path,
    out: &Path,
    cancel: &Cancel,
) -> Option<Compiled> {
    let dir = root.parent().unwrap_or(Path::new("")).to_path_buf();
    let stem = root
        .file_stem()
        .map_or_else(|| "main".to_owned(), |s| s.to_string_lossy().into_owned());
    let pdf = out.join(format!("{stem}.pdf"));
    let _ = std::fs::create_dir_all(out);

    // 写成 `./名字`：以 `-` 开头的文件名不会被当作选项。
    let name = root.file_name().map_or_else(OsString::default, |name| {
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
    // 读不出位置的错误算主文件的。
    for problem in &mut problems {
        if problem.file.is_none() {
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
