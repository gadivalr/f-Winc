//! `typst` 的测试：错误格式的解析与一次编译。不需要装 Typst（编译用脚本冒充）。

use super::*;
#[cfg(unix)]
use crate::test_util::scratch;
#[cfg(unix)]
use crate::tools::format::tests::fake_tool;

#[test]
fn typst_errors_carry_their_file_and_line() {
    let dir = Path::new("/p");
    let stderr = "error: unknown variable: foo\n  ┌─ main.typ:3:1\n  │\n3 │ #foo()\n  │  ^\n\n\
        error: expected semicolon\n  ┌─ chapters/intro.typ:12:5\n";
    assert_eq!(
        problems(stderr, dir),
        [
            Problem {
                file: Some("/p/main.typ".into()),
                line: Some(3),
                message: "unknown variable: foo".into(),
            },
            Problem {
                file: Some("/p/chapters/intro.typ".into()),
                line: Some(12),
                message: "expected semicolon".into(),
            },
        ]
    );
    // 没有位置行：文件与行留空，由调用方算作主文件。
    assert_eq!(
        problems("error: file not found\n", dir),
        [Problem {
            file: None,
            line: None,
            message: "file not found".into(),
        }]
    );
}

/// 用脚本冒充的 `typst`：最后一个参数是输出 PDF 的路径，像真程序一样写到那里。
#[cfg(unix)]
fn fake_typst(name: &str, body: &str) -> (PathBuf, Shell, PathBuf, PathBuf) {
    let root = scratch(name);
    let tool = fake_tool(&root.join("bin"), "typst", body);
    let main = root.join("main.typ");
    std::fs::write(&main, "= Hola\n").unwrap();
    let out = root.join("out");
    let shell = Shell::with_vars(vec![("PATH".into(), "/bin:/usr/bin".into())]);
    (root, shell, tool, out)
}

#[cfg(unix)]
#[test]
fn a_successful_compile_writes_the_pdf_and_copies_it_to_the_project() {
    let (root, shell, tool, out) = fake_typst(
        "typst-compile",
        "for last; do :; done\necho fake-pdf > \"$last\"",
    );
    let main = root.join("main.typ");
    let compiled = compile(&shell, &tool, &main, &out, &Cancel::default(), None).unwrap();
    assert!(compiled.pdf, "{compiled:?}");
    assert!(compiled.problems.is_empty() && compiled.failure.is_none());
    assert_eq!(
        std::fs::read_to_string(out.join("main.pdf")).unwrap(),
        "fake-pdf\n"
    );
    // 编译出的 PDF 落到主文件所在的目录，覆盖同名文件。
    assert_eq!(
        std::fs::read_to_string(root.join("main.pdf")).unwrap(),
        "fake-pdf\n"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn a_failed_compile_reports_the_error_with_its_place() {
    let body = "printf '%s\\n' 'error: unknown variable: foo' '  ┌─ main.typ:1:3' '  │' \
                '1 │ = #foo()' '  │    ^^^' >&2\nexit 1";
    let (root, shell, tool, out) = fake_typst("typst-errors", body);
    let main = root.join("main.typ");
    let compiled = compile(&shell, &tool, &main, &out, &Cancel::default(), None).unwrap();
    assert!(!compiled.pdf);
    assert_eq!(compiled.problems.len(), 1);
    assert_eq!(compiled.problems[0].file.as_deref(), Some(main.as_path()));
    assert_eq!(compiled.problems[0].line, Some(1));
    assert_eq!(compiled.problems[0].message, "unknown variable: foo");
    let _ = std::fs::remove_dir_all(&root);
}

/// 实时编译（还没保存）时用缓冲区的文字：写同目录的隐藏临时文件编译，临时文件删掉，
/// 错误里的临时路径换回主文件。
#[cfg(unix)]
#[test]
fn unsaved_buffer_text_is_compiled_from_a_hidden_temp_file() {
    let (root, shell, tool, out) = fake_typst(
        "typst-buffer",
        "for last; do :; done\ncp \"$6\" captured.txt\necho fake-pdf > \"$last\"",
    );
    let main = root.join("main.typ");
    let compiled = compile(
        &shell,
        &tool,
        &main,
        &out,
        &Cancel::default(),
        Some("= Borrador sin guardar\n"),
    )
    .unwrap();
    assert!(compiled.pdf, "{compiled:?}");
    assert_eq!(
        std::fs::read_to_string(root.join("captured.txt")).unwrap(),
        "= Borrador sin guardar\n"
    );
    assert!(!root.join(".main.winc-tmp.typ").exists());
    assert!(root.join("main.pdf").is_file());
    let _ = std::fs::remove_dir_all(&root);

    let body = "printf '%s\\n' 'error: unknown variable: foo' \
                '  ┌─ .main.winc-tmp.typ:1:3' '  │' '1 │ = #foo()' '  │    ^^^' >&2\nexit 1";
    let (root, shell, tool, out) = fake_typst("typst-buffer-errors", body);
    let main = root.join("main.typ");
    let compiled = compile(
        &shell,
        &tool,
        &main,
        &out,
        &Cancel::default(),
        Some("= #foo()\n"),
    )
    .unwrap();
    assert_eq!(compiled.problems.len(), 1);
    assert_eq!(compiled.problems[0].file.as_deref(), Some(main.as_path()));
    assert!(!root.join(".main.winc-tmp.typ").exists());
    let _ = std::fs::remove_dir_all(&root);
}
