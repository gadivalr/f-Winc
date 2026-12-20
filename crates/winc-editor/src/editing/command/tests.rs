//! [`Document::execute`] 的测试：缩进跟随文件、括号补全和成对删除、粘贴调整缩进、撤销、选区扩大与
//! 缩小、上下移动保持显示列、只读文档。

use super::*;
use crate::DocumentId;

fn doc(file: &str, text: &str, pos: usize) -> Document {
    let mut doc = Document::from_text(DocumentId(1), text);
    doc.selection = Selection::point(pos);
    doc.set_language(file);
    doc
}

fn text(doc: &Document) -> String {
    doc.text_range(0, usize::MAX).unwrap()
}

fn backspace(file: &str, content: &str, pos: usize) -> (String, usize) {
    let mut d = doc(file, content, pos);
    d.execute(Command::Backspace { word: false }, 10, 4);
    (text(&d), d.selection.head)
}

#[test]
fn backspace_keeps_what_is_not_an_empty_pair() {
    // 括号内有内容，或光标不在左右括号之间。
    assert_eq!(backspace("a.py", "(a)", 1), ("a)".to_owned(), 0));
    assert_eq!(backspace("a.py", "()", 2), ("(".to_owned(), 1));
    // 左右括号不匹配。
    assert_eq!(backspace("a.py", "(]", 1), ("]".to_owned(), 0));
    // 光标两侧的引号分属两个字符串。
    assert_eq!(
        backspace("a.py", "\"a\"\"b\"", 3),
        ("\"a\"b\"".to_owned(), 2)
    );
    // 该引号不是当前语言的字符串定界符。
    assert_eq!(backspace("a.rs", "\'\'", 1), ("\'".to_owned(), 0));
    // 三引号字符串的引号逐个删除。
    assert_eq!(backspace("a.py", "\"\"\"\"", 2), ("\"\"\"".to_owned(), 1));
}

#[test]
fn paste_normalizes_line_endings() {
    let mut d = doc("a.py", "", 0);
    d.line_ending = winc_core::LineEnding::CrLf;
    d.execute(Command::Paste("a\nb\r\nc".into()), 10, 4);
    assert_eq!(text(&d), "a\r\nb\r\nc");

    // 调整缩进后粘贴：一次撤销即可还原。
    let mut d = doc("a.py", "if x:\n    ", 10);
    d.execute(Command::Paste("        a()\n        b()\n".into()), 10, 4);
    assert_eq!(text(&d), "if x:\n    a()\n    b()\n");
    d.execute(Command::Undo, 10, 4);
    assert_eq!(text(&d), "if x:\n    ");
}

#[test]
fn readonly_rejects_edits_but_moves() {
    let mut d = doc("a.py", "abc", 0);
    d.readonly = true;
    d.execute(Command::Insert("x".into()), 10, 4);
    d.execute(
        Command::MoveRight {
            word: false,
            extend: false,
        },
        10,
        4,
    );
    assert_eq!(text(&d), "abc");
    assert_eq!(d.selection, Selection::point(1));
}

/// 完整折叠和行号栏使用同一组边界。缩进、外层括号和注释后的语句不属于导入。
#[test]
fn import_folds_stop_at_the_last_complete_declaration() {
    for (file, source, start, end) in [
        (
            "x.cpp",
            "namespace x {\n#include <a>\n#include <b>\n}\n",
            1,
            2,
        ),
        (
            "x.ts",
            "import {\na,\nb,\n} from 'a';\nimport 'b';\n  run();",
            0,
            4,
        ),
        (
            "x.ts",
            "import 'a';\n/* note */\nimport 'b';\n/* end */ run();\nimport 'c';",
            0,
            2,
        ),
        (
            "x.go",
            "import (\n  \"a\"\n  \"b\"\n)\nimport \"c\"\nimport \"d\"",
            0,
            5,
        ),
    ] {
        let mut doc = doc(file, source, 0);
        let ranges = doc.fold_ranges(4);
        let [range] = ranges.as_ref() else {
            panic!("{source}: {ranges:?}")
        };
        assert_eq!((range.start, range.end), (start, end), "{source}");
        assert_eq!(
            doc.block_starts(0..source.lines().count(), 4),
            [start],
            "{source}"
        );
    }
}

#[test]
fn latex_enter_after_begin_adds_matching_end() {
    let mut d = doc("main.tex", "\\begin{figure}", 14);
    d.execute(Command::Newline, 10, 4);
    assert_eq!(text(&d), "\\begin{figure}\n  \n\\end{figure}");
    assert_eq!(d.selection, Selection::point(17));

    // 缩进与既有缩进一致；可选参数不影响补全。
    let src = "  \\begin{itemize}[foo]";
    let mut d = doc("main.tex", src, src.chars().count());
    d.execute(Command::Newline, 10, 4);
    assert_eq!(text(&d), "  \\begin{itemize}[foo]\n    \n  \\end{itemize}");

    // 星号环境与必需参数同样补全。
    let mut d = doc("main.tex", "\\begin{figure*}", 15);
    d.execute(Command::Newline, 10, 4);
    assert_eq!(text(&d), "\\begin{figure*}\n  \n\\end{figure*}");

    let mut d = doc("main.tex", "\\begin{tabular}{cc}", 19);
    d.execute(Command::Newline, 10, 4);
    assert_eq!(text(&d), "\\begin{tabular}{cc}\n  \n\\end{tabular}");

    // 撤销一次就撤掉补全的整段。
    d.execute(Command::Undo, 10, 4);
    assert_eq!(text(&d), "\\begin{tabular}{cc}");
}

#[test]
fn latex_enter_keeps_normal_newline_when_end_exists_or_cursor_is_midline() {
    // 后面已有配对的 `\end`：不再补一个，只正常换行。
    let mut d = doc("main.tex", "\\begin{figure}\n\\end{figure}", 14);
    d.execute(Command::Newline, 10, 4);
    assert_eq!(text(&d), "\\begin{figure}\n\n\\end{figure}");

    // 光标不在行尾：正常拆行，不补 `\end`。
    let mut d = doc("main.tex", "\\begin{figure} texto", 14);
    d.execute(Command::Newline, 10, 4);
    assert_eq!(text(&d), "\\begin{figure}\n texto");

    // 非 LaTeX 文档没有这条规则。
    let mut d = doc("a.py", "\\begin{figure}", 14);
    d.execute(Command::Newline, 10, 4);
    assert!(!text(&d).contains("\\end{figure}"), "{}", text(&d));
}

#[test]
fn latex_tab_expands_snippets_at_line_start() {
    let mut d = doc("main.tex", "figure", 6);
    d.execute(Command::Indent, 10, 4);
    let expected = "\\begin{figure}[htbp]\n  \\centering\n  \\includegraphics[width=\\textwidth]{archivo}\n  \\caption{pie}\n  \\label{fig:etiqueta}\n\\end{figure}";
    assert_eq!(text(&d), expected);
    let at = expected.find("archivo").unwrap();
    assert_eq!(d.selection, Selection::new(at, at + "archivo".len()));

    // 撤销恢复触发词本身。
    d.execute(Command::Undo, 10, 4);
    assert_eq!(text(&d), "figure");

    // 行首已有的缩进保留，后续行在它之上再加一级。
    let mut d = doc("main.tex", "  fig", 5);
    d.execute(Command::Indent, 10, 4);
    assert_eq!(
        text(&d),
        "  \\begin{figure}[htbp]\n    \\centering\n    \\includegraphics[width=\\textwidth]{archivo}\n    \\caption{pie}\n    \\label{fig:etiqueta}\n  \\end{figure}"
    );

    let mut d = doc("main.tex", "equation", 8);
    d.execute(Command::Indent, 10, 4);
    assert_eq!(text(&d), "\\begin{equation}\n  contenido\n\\end{equation}");
    let at = text(&d).find("contenido").unwrap();
    assert_eq!(d.selection, Selection::new(at, at + "contenido".len()));
}

#[test]
fn latex_tab_outside_line_start_keeps_indenting() {
    // 行内正文中的单词按 Tab 只是缩进位，不展开片段。
    let mut d = doc("main.tex", "el figure", 9);
    d.execute(Command::Indent, 10, 4);
    assert!(!text(&d).contains("\\begin"), "{}", text(&d));

    // 触发词不是独立单词时也不展开。
    let mut d = doc("main.tex", "xfigure", 7);
    d.execute(Command::Indent, 10, 4);
    assert!(!text(&d).contains("\\begin"), "{}", text(&d));

    // 非 LaTeX 文档没有片段。
    let mut d = doc("a.py", "figure", 6);
    d.execute(Command::Indent, 10, 4);
    assert_eq!(text(&d), "figure  ");
}
