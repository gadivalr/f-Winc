//! `latex` 的测试：找程序、`% !TEX` 指令、主文件、引擎和编译命令。不需要装 TeX。

use super::*;

#[test]
fn the_root_is_the_document_that_includes_the_file() {
    let main = PathBuf::from("/p/main.tex");
    let chapter = PathBuf::from("/p/chapters/intro.tex");
    let main_text = "\\documentclass{book}\n% \\input{chapters/old}\n\\include{chapters/intro}\n";
    let other = (
        PathBuf::from("/p/other.tex"),
        "\\documentclass{article}\n".to_owned(),
    );
    let candidates = vec![other, (main.clone(), main_text.to_owned())];
    // 本身是完整的文档：编译自己。
    assert_eq!(root_of(&main, main_text, &candidates), Some(main.clone()));
    // 章节文件：找引入它的文档；注释掉的引入不算。
    assert_eq!(
        root_of(&chapter, "\\section{引言}", &candidates),
        Some(main.clone())
    );
    let old = PathBuf::from("/p/chapters/old.tex");
    assert_eq!(root_of(&old, "x", &candidates), None);
    // `% !TEX root` 优先，按文件所在的目录解析。
    let text = "% !TEX root = ../main.tex\n\\section{a}";
    assert_eq!(root_of(&chapter, text, &[]), Some(main));
    // 注释掉的 `\documentclass` 不算完整的文档。
    assert_eq!(root_of(&old, "% \\documentclass{article}", &[]), None);
}

#[test]
fn jobs_write_into_the_output_directory() {
    let root = Path::new("/p/paper.tex");
    let out = Path::new("/cache/latex/paper-1");
    let args = |job: &Job| -> Vec<String> {
        job.args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };

    let latexmk = Toolchain::Latexmk("/bin/latexmk".into());
    let run = job(&latexmk, root, Engine::Xe, out, None);
    assert_eq!(
        args(&run),
        [
            "-xelatex",
            "-synctex=1",
            "-interaction=nonstopmode",
            "-file-line-error",
            "-outdir=/cache/latex/paper-1",
            "./paper.tex"
        ]
    );
    assert_eq!(run.dir, Path::new("/p"));
    assert_eq!(run.pdf, out.join("paper.pdf"));
    assert_eq!(run.synctex, out.join("paper.synctex.gz"));
    assert_eq!(run.log, out.join("paper.log"));
    // 用户同意过的 `latexmkrc` 设置了 `$pdf_mode` 时按它，不指定引擎。
    let rc = |run| {
        Some(ProjectRc {
            text: "$pdf_mode = 5;\nsystem('x');",
            run,
        })
    };
    let run = job(&latexmk, root, Engine::Pdf, out, rc(true));
    assert_eq!(args(&run)[0], "-synctex=1");
    // 没有同意的不读取，只沿用其中选的引擎；文件名不会被当作选项。
    let run = job(&latexmk, root, Engine::Pdf, out, rc(false));
    let unread = args(&run);
    assert_eq!(unread[0], "-norc");
    assert!(unread.contains(&"-xelatex".to_owned()) && !unread.contains(&"-pdf".to_owned()));
    assert_eq!(unread.last().unwrap(), "./paper.tex");
    assert_eq!(pdf_mode("$pdf_mode=4;"), Some(Engine::Lua));
    assert_eq!(pdf_mode("$pdf_mode = 3;"), None);
    assert_eq!(pdf_mode("# no mode"), None);

    let tectonic = Toolchain::Tectonic("/bin/tectonic".into());
    let run = job(&tectonic, root, Engine::Pdf, out, None);
    assert_eq!(
        args(&run),
        [
            "-Z",
            "continue-on-errors",
            "--synctex",
            "--keep-logs",
            "--outdir",
            "/cache/latex/paper-1",
            "./paper.tex"
        ]
    );

    // 只有引擎：用文档要的那个，没有时用装了的第一个。
    let engines = Toolchain::Engines(vec![
        (Engine::Pdf, "/bin/pdflatex".into()),
        (Engine::Xe, "/bin/xelatex".into()),
    ]);
    assert_eq!(
        job(&engines, root, Engine::Xe, out, None).program,
        Path::new("/bin/xelatex")
    );
    let run = job(&engines, root, Engine::Lua, out, None);
    assert_eq!(run.program, Path::new("/bin/pdflatex"));
    assert!(args(&run).contains(&"-output-directory=/cache/latex/paper-1".to_owned()));
}

/// 回归：`\include{Contenidos/Portada}` 的 `.aux` 写进产物目录的同名子目录；子目录不存在时
/// 编译停在第一行 `\include`（`I can't write on file 'Contenidos/Portada.aux'`）。
/// 编译前要把这些子目录建好。
#[cfg(unix)]
#[test]
fn include_subdirectories_are_created_in_the_output_dir() {
    let shell = Shell::with_vars(vec![("PATH".into(), "/bin:/usr/bin".into())]);
    let (root, run) = fake_compile("latex-include-dirs", "", "exit 0");
    std::fs::create_dir_all(root.join("Contenidos")).unwrap();
    std::fs::write(root.join("Contenidos/Portada.tex"), "contenido").unwrap();
    std::fs::write(
        &run.root,
        "\\documentclass{article}\n\\include{Contenidos/Portada}\n",
    )
    .unwrap();
    let out = run.pdf.parent().unwrap().to_path_buf();
    assert!(!out.join("Contenidos").exists());
    let compiled = compile(&shell, &run, &Cancel::default(), |_| {}).unwrap();
    assert!(compiled.failure.is_none(), "{compiled:?}");
    assert!(out.join("Contenidos").is_dir());
    let _ = std::fs::remove_dir_all(&root);
}

/// 回归：上次编译失败后，latexmk 的数据库记着失败，源文件没变时它拒绝重跑，只回
/// 「gave an error in previous invocation」。编译前删掉该数据库，让它重新判断。
#[cfg(unix)]
#[test]
fn a_stale_latexmk_database_is_removed_before_compiling() {
    let shell = Shell::with_vars(vec![("PATH".into(), "/bin:/usr/bin".into())]);
    let (root, mut run) = fake_compile(
        "latex-stale-fdb",
        "",
        "touch out/main.pdf && test ! -e out/main.fdb_latexmk",
    );
    run.fresh = true;
    let out = run.pdf.parent().unwrap().to_path_buf();
    std::fs::write(out.join("main.fdb_latexmk"), "stale").unwrap();
    let compiled = compile(&shell, &run, &Cancel::default(), |_| {}).unwrap();
    assert!(compiled.failure.is_none(), "{compiled:?}");
    // 编译出的 PDF 落到主文件所在的目录，覆盖同名文件。
    assert!(root.join("main.pdf").is_file());
    let _ = std::fs::remove_dir_all(&root);
}
#[cfg(unix)]
fn fake_compile(name: &str, log: &str, body: &str) -> (std::path::PathBuf, Job) {
    use crate::test_util::scratch;
    use crate::tools::format::tests::fake_tool;
    let root = scratch(name);
    let tool = fake_tool(&root.join("bin"), "tectonic", body);
    let main = root.join("main.tex");
    std::fs::write(&main, "\\documentclass{article}").unwrap();
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("main.log"), log).unwrap();
    let job = job(&Toolchain::Tectonic(tool), &main, Engine::Pdf, &out, None);
    (root, job)
}
