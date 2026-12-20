//! 编辑命令 [`Command`] 及其在 [`Document`] 上的执行。
//!
//! 移动类命令直接修改选区；编辑类命令生成事务（[`Transaction`]）并记入撤销历史。
//! 只读文档拒绝编辑类命令，有多个选区时命令在每个选区上各执行一次。

use std::borrow::Cow;

use winc_config::{AutoPair, AutoPairs};
use winc_core::edit::{self, EditKind, EditOptions, Transaction};
use winc_core::text::Aligned;
use winc_core::transform::{self, Case, JsonLayout};
use winc_core::{Lines, Restored, Selection, movement};
use winc_syntax::{Highlighter, Language};

use crate::Document;
use crate::document::Measured;
use crate::editing::folding::Tracked;

/// 编辑命令推算行首状态时最多推算的行数：超出时，查找内嵌代码的语言按整个文件的语言，判断
/// 结束引号按不在字符串中。
const STATE_SCAN: usize = 20_000;

/// 编辑命令。
///
/// 界面层把按键映射成编辑命令，再交给 [`Document::execute`] 执行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// 光标左移一个字素，或按词左移（`word`）；`extend` 为真时保留选区起点。
    MoveLeft {
        /// 是否按词移动，而不是按字素。
        word: bool,
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 光标右移一个字素，或按词右移（`word`）；`extend` 为真时保留选区起点。
    MoveRight {
        /// 是否按词移动，而不是按字素。
        word: bool,
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 光标上移一行，按显示列对齐。
    MoveUp {
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 光标下移一行，按显示列对齐。
    MoveDown {
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 光标上移一页（一页的行数由界面按可视高度给出）。
    PageUp {
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 光标下移一页（一页的行数由界面按可视高度给出）。
    PageDown {
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 光标移到行首：不在首个非空白字符处时先移到该字符，否则移到第 0 列。
    LineStart {
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 光标移到行末。
    LineEnd {
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 光标移到这一行的第 0 列：不按折行分段，也不停在首个非空白字符处。
    WholeLineStart {
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 光标移到这一行的末尾，不按折行分段。
    WholeLineEnd {
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 光标移到上一个段落边界：空行或只含空白的行的行首，没有时移到文档开头。
    ParagraphUp {
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 光标移到下一个段落边界：空行或只含空白的行的行首，没有时移到文档末尾。
    ParagraphDown {
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 光标移到文档开头。
    DocStart {
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 光标移到文档末尾。
    DocEnd {
        /// 是否扩展选区（按住 Shift）。
        extend: bool,
    },
    /// 选中整个文档。
    SelectAll,
    /// 输入文本：替换选区（没有选区时在光标处插入），单个括号或引号补全另一半或包住选区。
    Insert(String),
    /// 粘贴文本；多行代码在满足条件时先调整到光标所在的缩进。
    Paste(String),
    /// 粘贴整行文本，插到当前行的上方。
    InsertLinesAbove(String),
    /// 回车：沿用当前行缩进，必要时多缩进一级。
    Newline,
    /// 退格：有选区时删除选区，否则删除前一个字素或一个词（`word` 为真时按词）。
    Backspace {
        /// 是否按词删除，而不是按字素。
        word: bool,
    },
    /// 向后删除一个字素或一个词（`word` 为真时按词）。
    Delete {
        /// 是否按词删除，而不是按字素。
        word: bool,
    },
    /// 删除光标到行首之间的文本（`⌘⌫`）。
    DeleteToLineStart,
    /// 删除光标到行尾之间的文本；光标在行尾时删除换行符。
    DeleteToLineEnd,
    /// 插入一级缩进；有选区时按整块缩进处理。
    Indent,
    /// 光标所在的行（或选区覆盖的行）整行加一级缩进（`⌘]`）。
    IndentLines,
    /// 选中的每一行去掉最多一级缩进。
    Outdent,
    /// 切换行注释：全部已注释时取消注释，否则加上注释前缀。
    ToggleComment,
    /// 切换块注释：选区已包在块注释中时去掉注释符，否则用块注释包住选区。
    ToggleBlockComment,
    /// 删除当前行（或选区覆盖的行），包括换行符。
    DeleteLine,
    /// 选中的行与上一行（`down` 为真时为下一行）交换位置（`⌥↑`、`⌥↓`）。
    MoveLines {
        /// 是否向下移动。
        down: bool,
    },
    /// 复制整行，放在下方（`down` 为真时）或上方（`⇧⌥↑`、`⇧⌥↓`）。
    CopyLines {
        /// 是否向下复制。
        down: bool,
    },
    /// 把选中的文字拖放到位置 `at`（字符偏移）：`copy` 为真时复制，否则移动。
    DropText {
        /// 放下的位置（字符偏移）。
        at: usize,
        /// 是否复制，而不是移动。
        copy: bool,
    },
    /// 改变选区的大小写；没有选区时改变光标所在的词。
    ChangeCase(Case),
    /// 交换光标两侧的两个字素；光标在行尾时交换行末的两个字素。
    TransposeChars,
    /// 在光标处换行（缩进与回车相同），光标留在原处。
    LineBreakInsert,
    /// 在当前行（或选区覆盖的行）下方（`below` 为真）或上方开一个新行，光标移到新行。
    OpenLine {
        /// 是否开在下方。
        below: bool,
    },
    /// 对选中的行排序；选区在一行之内时对整个文件排序。
    SortLines {
        /// 是否按降序排列。
        descending: bool,
    },
    /// 删除重复行，每组相同的行保留第一行。选区在一行之内时处理整个文件。
    RemoveDuplicateLines,
    /// 删除空行和只含空白的行。选区在一行之内时处理整个文件。
    RemoveBlankLines,
    /// 合并行（`⌃J`）。
    JoinLines,
    /// 删除整个文件中每行行尾的空白。
    TrimTrailingWhitespace,
    /// 把 `\uXXXX` 转义换成对应的字符：`whole` 为真时（所有选区都是空的）转换整个文件，否则只
    /// 转换各个选区。
    UnescapeUnicode {
        /// 是否转换整个文件。
        whole: bool,
    },
    /// 把 ASCII 以外的字符写成 `\uXXXX` 转义，`whole` 同 [`Command::UnescapeUnicode`]。
    EscapeUnicode {
        /// 是否转换整个文件。
        whole: bool,
    },
    /// 按排版方式美化或压缩 JSON。
    ///
    /// 转换各个选区；没有选区时转换整个文件（文件是一个 JSON 值时），
    /// 否则转换光标所在行中包住光标的 JSON。无法转换的选区不变，原因见 [`Document::json_problem`]。
    ReformatJson(JsonLayout),
    /// 跳到配对的括号（`⇧⌘\`）。
    JumpToBracket,
    /// 扩大选区（`⌃⇧⌘→`）。
    ExpandSelection,
    /// 缩小选区（`⌃⇧⌘←`）：退回到上一次扩大之前的选区。
    ShrinkSelection,
    /// 选取当前行（含行尾换行符）；重复执行时向下扩展一行。
    SelectLine,
    /// 撤销上一个撤销单元。
    Undo,
    /// 重做最近撤销的撤销单元。
    Redo,
}

impl Command {
    /// 是否会修改文本。
    ///
    /// 只读文档拒绝返回真值的命令。
    pub fn is_edit(&self) -> bool {
        !matches!(
            self,
            Command::MoveLeft { .. }
                | Command::MoveRight { .. }
                | Command::MoveUp { .. }
                | Command::MoveDown { .. }
                | Command::PageUp { .. }
                | Command::PageDown { .. }
                | Command::LineStart { .. }
                | Command::LineEnd { .. }
                | Command::WholeLineStart { .. }
                | Command::WholeLineEnd { .. }
                | Command::ParagraphUp { .. }
                | Command::ParagraphDown { .. }
                | Command::DocStart { .. }
                | Command::DocEnd { .. }
                | Command::SelectAll
                | Command::JumpToBracket
                | Command::ExpandSelection
                | Command::ShrinkSelection
                | Command::SelectLine
        )
    }
}

impl Document {
    /// 在文档上执行 `command`，括号和引号的自动配对全部开启。
    ///
    /// `page_lines` 是翻页命令一次移动的行数（行），`tab_width` 是制表符宽度（列）。只读文档
    /// 拒绝编辑类命令；有多个选区时，除撤销、重做外的命令在每个选区上各执行一次。按用户设置
    /// 执行时使用 [`Self::execute_with_auto_pairs`]。
    pub fn execute(&mut self, command: Command, page_lines: usize, tab_width: usize) {
        self.execute_with_auto_pairs(command, page_lines, tab_width, AutoPairs::default());
    }

    /// 按指定的自动配对设置执行命令，其余参数与 [`Self::execute`] 相同。
    pub fn execute_with_auto_pairs(
        &mut self,
        command: Command,
        page_lines: usize,
        tab_width: usize,
        auto_pairs: AutoPairs,
    ) {
        if self.edit_blocked(&command).is_some() || self.replace_oversized(&command) {
            return;
        }

        // 移动选区的命令记下移动前的选区，供光标撤销（`⌘U`）退回。
        if !command.is_edit() {
            self.record_cursors();
        }

        if self.has_cursors() && !matches!(command, Command::Undo | Command::Redo) {
            self.execute_each(command, page_lines, tab_width, auto_pairs);
        } else {
            self.execute_one(command, page_lines, tab_width, auto_pairs);
        }
    }

    /// 只按主选区执行 `command`；参数含义同 [`Self::execute`]，调用方已检查过能否执行。
    pub(crate) fn execute_one(
        &mut self,
        command: Command,
        page_lines: usize,
        tab_width: usize,
        auto_pairs: AutoPairs,
    ) {
        let page = page_lines.max(1) as isize;
        let vertical = match command {
            Command::MoveUp { extend } => Some((-1, extend)),
            Command::MoveDown { extend } => Some((1, extend)),
            Command::PageUp { extend } => Some((-page, extend)),
            Command::PageDown { extend } => Some((page, extend)),
            _ => None,
        };

        // 连续上下移动时保持目标显示列，其他命令都会重置它。
        if let Some((delta, extend)) = vertical {
            self.move_vertically(delta, extend, tab_width);
            return;
        }

        self.goal_cell = None;

        match command {
            Command::ExpandSelection => {
                // 光标或选区被其他操作改动过，此前记录的扩大层级作废。
                if self.grown.last().map(|&(_, to)| to) != Some(self.selection) {
                    self.grown.clear();
                }
                if let Some(next) = transform::expand_selection(&self.text, self.selection) {
                    self.grown.push((self.selection, next));
                    self.selection = next;
                }
                return;
            }
            Command::ShrinkSelection => {
                match self.grown.pop() {
                    Some((before, to)) if to == self.selection => self.selection = before,
                    _ => self.grown.clear(),
                }
                return;
            }
            Command::SelectLine => {
                let start = self
                    .text
                    .line_start(self.text.line_of(self.selection.from()));
                let end = self
                    .text
                    .line_span(self.text.line_of(self.selection.to()))
                    .end;
                self.selection = Selection::new(start, end);
                return;
            }
            _ => {}
        }

        match command {
            Command::Undo | Command::Redo => {
                let undo = command == Command::Undo;
                let (back, forward) = self.history.upcoming();
                let next = if undo { back } else { forward };
                let measured = next.and_then(|t| self.measure_change(&t.changes, undo));
                let mut text = Tracked {
                    text: &mut self.text,
                    folds: &mut self.folds,
                    bookmarks: &mut self.bookmarks,
                    whole: &mut self.whole,
                    marks: &mut self.marks,
                    parked: &mut self.parked,
                    lsp: &mut self.lsp,
                    inlays: &mut self.inlays,
                    run: &mut self.run,
                    snippet: &mut self.snippet_edits,
                };
                let result = if undo {
                    self.history.undo(&mut text)
                } else {
                    self.history.redo(&mut text)
                };
                drop(text);
                if let Some(version) = result.as_ref().and_then(|r| r.replaced) {
                    self.swap_replaced(version);
                }
                self.restore(result, measured);
            }
            command if command.is_edit() => {
                if let Some(transaction) = self.transaction(&command, tab_width, auto_pairs) {
                    self.apply(transaction);
                }
            }
            command => {
                let before = self.selection.head;
                // 左右移动、按段落移动、移到文件末尾时跳过折叠隐藏的行。跳到配对括号、全选
                // 不跳过，目标在哪里就展开到哪里。
                let steps = matches!(
                    command,
                    Command::MoveLeft { .. }
                        | Command::MoveRight { .. }
                        | Command::ParagraphUp { .. }
                        | Command::ParagraphDown { .. }
                        | Command::DocEnd { extend: false }
                );
                self.selection = self.moved(command);
                if steps {
                    self.skip_hidden(before);
                }
            }
        }
    }

    /// 光标上下移动 `delta` 个显示行，`extend` 为真时保留选区起点；连续移动时保持目标显示列。
    ///
    /// 已折叠隐藏的行不计入；自动换行时按屏幕上的行移动。
    pub(crate) fn move_vertically(&mut self, delta: isize, extend: bool, tab_width: usize) {
        let before = self.selection.head;
        if let Some((pos, goal)) = self.wrapped_vertical(delta) {
            self.goal_cell = Some(goal);
            self.selection = self.selection.moved_to(pos, extend);
            self.skip_hidden(before);
            return;
        }
        let delta = self.line_delta(delta);
        // CSV 按列对齐显示时，按绘制出的列位置上下移动，保持在同一列。
        let rule = self.cell_rule(tab_width);
        let (pos, goal) = match self.columns(tab_width) {
            Some(columns) => movement::vertical(
                &self.text,
                self.selection.head,
                delta,
                self.goal_cell,
                Aligned {
                    columns: &columns,
                    rule: rule.with_advance(winc_core::text::Advance::GRID),
                },
            ),
            // 内联提示和色块的宽度因行而异，按各行自己的显示列换算。
            None if !self.inlays.is_empty()
                || self.shows_whole_line(self.text.line_of(before))
                || self
                    .shows_whole_line(self.text.line_of(before).saturating_add_signed(delta)) =>
            {
                self.indexed_vertical(delta, tab_width)
            }
            None => movement::vertical(
                &self.text,
                self.selection.head,
                delta,
                self.goal_cell,
                winc_core::text::Units {
                    rule,
                    gaps: winc_core::text::Gaps::NONE,
                },
            ),
        };
        self.goal_cell = Some(goal);
        self.selection = self.selection.moved_to(pos, extend);
        self.skip_hidden(before);
    }

    /// 返回光标上下移动 `delta` 行后的（位置，目标显示列），显示列计入各行的内联提示；越过首尾
    /// 的规则见 [`movement::vertical`]。
    fn indexed_vertical(&self, delta: isize, tab_width: usize) -> (usize, usize) {
        let (line, col) = self.text.pos_to_line_col(self.selection.head);
        let goal = (self.goal_cell).unwrap_or_else(|| self.col_to_x(line, col, tab_width));
        let Some(target) = line.checked_add_signed(delta) else {
            return (0, goal);
        };
        if target >= self.text.line_count() {
            return (self.text.end_pos(), goal);
        }
        let col = self.x_to_col(target, goal, tab_width);
        let pos = self.text.line_col_to_pos(target, col);
        (movement::snap_to_grapheme(&self.text, pos), goal)
    }

    /// 应用撤销或重做的结果：刷新受影响的缓存，把选区夹取到文档范围内，并恢复多光标。
    fn restore(&mut self, result: Option<Restored>, measured: Option<Measured>) {
        if let Some(Restored {
            selection,
            extra,
            first,
            ..
        }) = result
        {
            self.changed(first, measured);
            self.redetect_line_ending();
            self.selection = selection.clamped(self.text.end_pos());
            self.restore_extra(extra);
        }
    }

    /// 返回移动类命令 `command` 执行后的选区；其他命令返回当前选区。
    fn moved(&self, command: Command) -> Selection {
        let text = &self.text;
        let sel = self.selection;

        match command {
            Command::MoveLeft { word, extend } => {
                if !extend && !word && !sel.is_empty() {
                    return Selection::point(sel.from());
                }

                let pos = if word {
                    movement::prev_word(text, sel.head)
                } else {
                    movement::prev_grapheme(text, sel.head)
                };
                sel.moved_to(pos, extend)
            }
            Command::MoveRight { word, extend } => {
                if !extend && !word && !sel.is_empty() {
                    return Selection::point(sel.to());
                }

                let pos = if word {
                    movement::next_word(text, sel.head)
                } else {
                    movement::next_grapheme(text, sel.head)
                };
                sel.moved_to(pos, extend)
            }
            Command::LineStart { extend } => {
                let pos = self
                    .wrapped_home_end(false)
                    .unwrap_or_else(|| movement::smart_home(text, sel.head));
                sel.moved_to(pos, extend)
            }
            Command::LineEnd { extend } => {
                let (line, _) = text.pos_to_line_col(sel.head);
                let pos = self
                    .wrapped_home_end(true)
                    .unwrap_or_else(|| text.line_end(line));
                sel.moved_to(pos, extend)
            }
            Command::WholeLineStart { extend } => {
                sel.moved_to(text.line_start(text.line_of(sel.head)), extend)
            }
            Command::WholeLineEnd { extend } => {
                sel.moved_to(text.line_end(text.line_of(sel.head)), extend)
            }
            Command::ParagraphUp { extend } | Command::ParagraphDown { extend } => {
                let forward = matches!(command, Command::ParagraphDown { .. });
                let hidden = |line| self.folds.hidden_span(line);
                sel.moved_to(
                    movement::paragraph_edge(text, sel.head, forward, hidden),
                    extend,
                )
            }
            Command::DocStart { extend } => sel.moved_to(0, extend),
            Command::DocEnd { extend } => sel.moved_to(text.end_pos(), extend),
            Command::SelectAll => Selection::new(0, text.end_pos()),
            Command::JumpToBracket => {
                transform::jump_to_bracket(text, sel.head).map_or(sel, Selection::point)
            }
            _ => sel,
        }
    }

    /// 把编辑类命令转换为事务；命令没有产生修改时返回 `None`。
    pub(crate) fn transaction(
        &self,
        command: &Command,
        tab_width: usize,
        auto_pairs: AutoPairs,
    ) -> Option<Transaction> {
        let text = &self.text;
        let sel = self.selection;
        let language = self.highlighter.language();
        let line_ending = self.line_ending.as_str();
        if let Command::Insert(s) = command {
            return Some(insert(
                text,
                sel,
                &normalize_newlines(s, line_ending),
                &self.highlighter,
                auto_pairs,
            ));
        }
        let (comment_target, code) = match command {
            Command::ToggleComment
            | Command::ToggleBlockComment
            | Command::Newline
            | Command::LineBreakInsert
            | Command::OpenLine { .. } => self.highlighter.comment_scope(text, sel, STATE_SCAN),
            _ => (Some(sel), language),
        };
        let options = EditOptions {
            tab_width,
            indent_unit: self.indent().unit(),
            line_ending,
            indent_after: language.indent_after,
            tag_indent: language.tag_indent,
            line_comment: code.comment_prefix(),
            block_comment: code.block_comments.first().copied(),
            single_quote_string: language.single_quote_string,
        };

        match command {
            Command::Paste(s) => Some(edit::paste(text, sel, &normalize_newlines(s, line_ending))),
            Command::InsertLinesAbove(s) => Some(edit::insert_lines_above(
                text,
                sel,
                &normalize_newlines(s, line_ending),
            )),
            Command::Newline => Some(
                latex_newline(text, sel, language, &options)
                    .unwrap_or_else(|| edit::newline(text, sel, &options)),
            ),
            &Command::Backspace { word } => {
                if !word && inside_empty_pair(text, sel, language, auto_pairs) {
                    edit::delete_pair(text, sel)
                } else {
                    edit::backspace(text, sel, word, &options)
                }
            }
            &Command::Delete { word } => edit::delete_forward(text, sel, word),
            Command::DeleteToLineStart => edit::delete_to_line_start(text, sel),
            Command::DeleteToLineEnd => edit::delete_to_line_end(text, sel),
            Command::Indent => Some(
                latex_snippet(text, sel, language, &options)
                    .unwrap_or_else(|| edit::indent(text, sel, &options)),
            ),
            Command::IndentLines => Some(edit::indent_lines(text, sel, &options)),
            Command::Outdent => edit::outdent(text, sel, &options),
            Command::ToggleComment => {
                let target = comment_target?;
                let mut transaction = edit::toggle_comment(text, target, &options)?;
                if target != sel {
                    transaction.before = sel;
                    transaction.after = edit::shift_selection(sel, &transaction.changes);
                }
                Some(transaction)
            }
            Command::ToggleBlockComment => {
                edit::toggle_selection_block_comment(text, sel, options.block_comment)
            }
            Command::DeleteLine => edit::delete_lines(text, sel),
            &Command::MoveLines { down } => edit::move_lines(text, sel, down),
            &Command::CopyLines { down } => Some(edit::copy_lines(text, sel, down, &options)),
            &Command::DropText { at, copy } => edit::drop_text(text, sel, at, copy),
            &Command::ChangeCase(case) => transform::change_case(text, sel, case),
            Command::TransposeChars => transform::transpose(text, sel),
            Command::LineBreakInsert => {
                let mut transaction = edit::newline(text, sel, &options);
                transaction.after = Selection::point(sel.from());
                Some(transaction)
            }
            &Command::OpenLine { below } => Some(edit::open_line(text, sel, below, &options)),
            &Command::SortLines { descending } => transform::sort_lines(text, sel, descending),
            Command::RemoveDuplicateLines => transform::remove_duplicate_lines(text, sel),
            Command::RemoveBlankLines => transform::remove_blank_lines(text, sel),
            Command::JoinLines => transform::join_lines(text, sel),
            Command::TrimTrailingWhitespace => transform::trim_trailing_whitespace(text, sel),
            // 只转换选区时，空的选区不转换（否则会转换整个文件）。
            &Command::UnescapeUnicode { whole } if whole || !sel.is_empty() => {
                transform::unescape_unicode(text, sel)
            }
            &Command::EscapeUnicode { whole } if whole || !sel.is_empty() => {
                transform::escape_unicode(text, sel)
            }
            &Command::ReformatJson(layout) => {
                let (unit, whole) = (options.indent_unit, self.json_whole_file());
                transform::reformat_json(text, sel, layout, unit, line_ending, whole)
                    .ok()
                    .flatten()
            }
            _ => None,
        }
    }
}

/// 把外部文本中的换行统一为 `line_ending`；一致时直接借用原文。
pub(crate) fn normalize_newlines<'a>(s: &'a str, line_ending: &str) -> Cow<'a, str> {
    if !s.contains('\r') && line_ending == "\n" {
        return Cow::Borrowed(s);
    }

    let unified = s.replace("\r\n", "\n").replace('\r', "\n");

    Cow::Owned(if line_ending == "\n" {
        unified
    } else {
        unified.replace('\n', line_ending)
    })
}

/// LaTeX 回车：在以 `\begin{环境}`（可带可选/必需参数）结尾的行后回车时，在下一行补上
/// `\end{环境}`，光标停在两行之间的空行上。光标不在行尾、该环境后面已有对应的 `\end`、或
/// 不是 LaTeX 文档时返回 `None`，按普通回车处理。
fn latex_newline(
    text: &impl Lines,
    sel: Selection,
    language: &Language,
    options: &EditOptions<'_>,
) -> Option<Transaction> {
    if language.id != "latex" || !sel.is_empty() {
        return None;
    }
    let pos = sel.head;
    let line = text.line_of(pos);
    let line_start = text.line_start(line);
    let line_end = text.line_end(line);
    // 光标后同一行还有文字时不补：普通回车拆行即可。
    if !text.substring(pos, line_end).trim().is_empty() {
        return None;
    }
    let prefix = text.substring(line_start, pos);
    let trimmed = prefix.trim_end();
    let begin = trimmed.rfind("\\begin{")?;
    // `\begin` 在注释里不算。
    if trimmed[..begin].contains('%') {
        return None;
    }
    let rest = &trimmed[begin + "\\begin{".len()..];
    let close = rest.find('}')?;
    let name = &rest[..close];
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '*' | '@'))
    {
        return None;
    }
    // `\begin{...}` 之后只能跟空白和成对的参数（`[htbp]`、`{cc}` 等）。
    if !latex_args(&rest[close + 1..]) {
        return None;
    }
    // 后面已经有这个环境的 `\end`（例如片段插入的成对环境）时不再补一个。
    if latex_end_after(text, pos, name) {
        return None;
    }

    let indent: String = prefix
        .chars()
        .take_while(|&c| c == ' ' || c == '\t')
        .collect();
    let le = options.line_ending;
    let middle = format!("{le}{indent}{}", options.indent_unit);
    let inserted = format!("{middle}{le}{indent}\\end{{{name}}}");
    let caret = pos + middle.chars().count();
    let mut transaction = edit::replace_selection(text, sel, &inserted, EditKind::Other);
    transaction.after = Selection::point(caret);
    Some(transaction)
}

/// `s` 是否只是空白与成对的参数组（`[...]`、`{...}`，可嵌套同种括号）。
fn latex_args(s: &str) -> bool {
    let mut chars = s.chars();
    loop {
        match chars.next() {
            None => return true,
            Some(c) if c.is_whitespace() => {}
            Some(open @ ('[' | '{')) => {
                let close = if open == '[' { ']' } else { '}' };
                let mut depth = 1;
                let mut closed = false;
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => {
                            chars.next();
                        }
                        c if c == open => depth += 1,
                        c if c == close => {
                            depth -= 1;
                            if depth == 0 {
                                closed = true;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if !closed {
                    return false;
                }
            }
            Some(_) => return false,
        }
    }
}

/// 位置 `from` 之后是否还有与本环境配对的 `\end{name}`：从深度 1 起数同名环境的开/闭，
/// 深度归零即已有配对的结束。
fn latex_end_after(text: &impl Lines, from: usize, name: &str) -> bool {
    let hay = text.substring(from, text.end_pos());
    let begin = format!("\\begin{{{name}}}");
    let end = format!("\\end{{{name}}}");
    let mut depth = 1i32;
    let mut at = 0;
    while at < hay.len() {
        let next_begin = hay[at..].find(&begin).map(|i| at + i);
        let next_end = hay[at..].find(&end).map(|i| at + i);
        match (next_begin, next_end) {
            (Some(b), Some(e)) if b < e => {
                depth += 1;
                at = b + begin.len();
            }
            (_, Some(e)) => {
                depth -= 1;
                if depth == 0 {
                    return true;
                }
                at = e + end.len();
            }
            _ => return false,
        }
    }
    false
}

/// LaTeX 片段：行首只写了触发词时按 Tab 整段替换。触发词须单独占一行首（前面只有空白），
/// 行内正文里的同名单词不会展开，照常缩进。展开后选中第一处占位文字，直接键入即可替换。
fn latex_snippet(
    text: &impl Lines,
    sel: Selection,
    language: &Language,
    options: &EditOptions<'_>,
) -> Option<Transaction> {
    if language.id != "latex" || !sel.is_empty() {
        return None;
    }
    let pos = sel.head;
    let line = text.line_of(pos);
    let line_start = text.line_start(line);
    let prefix = text.substring(line_start, pos);
    let chars: Vec<char> = prefix.chars().collect();
    let mut start = chars.len();
    while start > 0 && (chars[start - 1].is_ascii_alphanumeric() || chars[start - 1] == '_') {
        start -= 1;
    }
    let trigger: String = chars[start..].iter().collect();
    let template = latex_snippet_template(&trigger)?;
    // 行首规则：触发词之前只能有空白，本行的缩进在展开后保留。
    if !chars[..start].iter().all(|&c| c == ' ' || c == '\t') {
        return None;
    }
    let base: String = chars[..start].iter().collect();

    // 模板里每行开头的制表符表示一级缩进，第一处 `⟦…⟧` 是展开后要选中的占位文字。
    let mut built = String::new();
    for (i, template_line) in template.lines().enumerate() {
        let levels = template_line.chars().take_while(|&c| c == '\t').count();
        let content = &template_line[levels..];
        if i > 0 {
            built.push_str(options.line_ending);
            if !content.is_empty() {
                built.push_str(&base);
                for _ in 0..levels {
                    built.push_str(options.indent_unit);
                }
            }
        }
        built.push_str(content);
    }

    let mut clean = String::new();
    let mut placeholder: Option<(usize, usize)> = None;
    let mut opening: Option<usize> = None;
    for c in built.chars() {
        match c {
            '⟦' => {
                if placeholder.is_none() && opening.is_none() {
                    opening = Some(clean.chars().count());
                }
            }
            '⟧' => {
                if placeholder.is_none()
                    && let Some(from) = opening.take()
                {
                    placeholder = Some((from, clean.chars().count()));
                }
            }
            _ => clean.push(c),
        }
    }
    let (from, to) = placeholder?;

    let word_start = line_start + start;
    let mut transaction = edit::replace_selection(
        text,
        Selection::new(word_start, pos),
        &clean,
        EditKind::Other,
    );
    transaction.after = Selection::new(word_start + from, word_start + to);
    Some(transaction)
}

/// 触发词对应的片段模板（`⟦…⟧` 标出占位文字）；没有这个触发词时为 `None`。
fn latex_snippet_template(word: &str) -> Option<&'static str> {
    Some(match word {
        "fig" | "figure" => {
            "\\begin{figure}[htbp]\n\t\\centering\n\t\\includegraphics[width=\\textwidth]{⟦archivo⟧}\n\t\\caption{⟦pie⟧}\n\t\\label{fig:⟦etiqueta⟧}\n\\end{figure}"
        }
        "tab" | "table" => {
            "\\begin{table}[htbp]\n\t\\centering\n\t\\begin{tabular}{⟦cc⟧}\n\t\t\\toprule\n\t\t⟦columna1⟧ & columna2 \\\\\n\t\t\\midrule\n\t\tdato & dato \\\\\n\t\t\\bottomrule\n\t\\end{tabular}\n\t\\caption{⟦pie⟧}\n\t\\label{tab:⟦etiqueta⟧}\n\\end{table}"
        }
        "eq" | "eqn" | "equation" => "\\begin{equation}\n\t⟦contenido⟧\n\\end{equation}",
        "align" => "\\begin{align}\n\t⟦a &= b⟧ \\\\\n\\end{align}",
        "enum" | "enumerate" => "\\begin{enumerate}\n\t\\item ⟦elemento⟧\n\\end{enumerate}",
        "item" | "items" | "itemize" => "\\begin{itemize}\n\t\\item ⟦elemento⟧\n\\end{itemize}",
        "doc" | "document" => {
            "\\documentclass[12pt]{article}\n\n\\usepackage{graphicx}\n\\usepackage{booktabs}\n\n\\begin{document}\n\n⟦contenido⟧\n\n\\end{document}"
        }
        "sec" | "section" => "\\section{⟦titulo⟧}",
        "subsec" | "subsection" => "\\subsection{⟦titulo⟧}",
        "subsubsec" | "subsubsection" => "\\subsubsection{⟦titulo⟧}",
        "chap" | "chapter" => "\\chapter{⟦titulo⟧}",
        "part" => "\\part{⟦titulo⟧}",
        "img" | "includegraphics" => "\\includegraphics[width=0.8\\textwidth]{⟦archivo⟧}",
        "href" => "\\href{⟦url⟧}{⟦texto⟧}",
        "center" => "\\begin{center}\n\t⟦contenido⟧\n\\end{center}",
        "quote" => "\\begin{quote}\n\t⟦contenido⟧\n\\end{quote}",
        "abstract" => "\\begin{abstract}\n\t⟦contenido⟧\n\\end{abstract}",
        "proof" => "\\begin{proof}\n\t⟦contenido⟧\n\\end{proof}",
        "theorem" => "\\begin{theorem}\n\t⟦enunciado⟧\n\\end{theorem}",
        "lemma" => "\\begin{lemma}\n\t⟦enunciado⟧\n\\end{lemma}",
        "corollary" => "\\begin{corollary}\n\t⟦enunciado⟧\n\\end{corollary}",
        "frame" => "\\begin{frame}{⟦titulo⟧}\n\t⟦contenido⟧\n\\end{frame}",
        "minipage" => "\\begin{minipage}{⟦0.5⟧\\textwidth}\n\t⟦contenido⟧\n\\end{minipage}",
        _ => return None,
    })
}

/// 输入文字：单个括号或引号自动补全另一半，有选区时包住选区；右半边已在光标之后时直接跳过。
///
/// 补全只在光标之后是空隙（见 [`before_gap`]）时进行；括号在字符串中结束引号之前也补全。
///
/// `auto_pairs` 中关掉的字符组不补全、不跳过，有选区时仍包住选区。
fn insert(
    text: &impl Lines,
    sel: Selection,
    s: &str,
    highlighter: &Highlighter,
    auto_pairs: AutoPairs,
) -> Transaction {
    let language = highlighter.language();
    let typing = sel.is_empty() && s.chars().count() == 1;
    let kind = if typing {
        EditKind::Typing
    } else {
        EditKind::Other
    };

    let mut chars = s.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return edit::replace_selection(text, sel, s, kind);
    };

    let next = text.char_at(sel.head);
    let prev = if matches!(c, '"' | '\'' | '`') {
        quote_predecessor(text, sel.from(), language)
    } else {
        None
    };
    let wrapping = !sel.is_empty();
    if !wrapping && auto_pair_group(c).is_some_and(|pair| !auto_pairs.enabled(pair)) {
        return edit::replace_selection(text, sel, s, kind);
    }

    let skips = matches!(c, ')' | ']' | '}' | '"' | '\'' | '`')
        || (language.cjk_pairs && CJK_PAIRS.iter().any(|p| p.1 == c));
    if !wrapping && skips && next == Some(c) {
        return Transaction::new(
            Vec::new(),
            sel,
            Selection::point(sel.head + 1),
            EditKind::Other,
        );
    }

    let cjk_close = CJK_PAIRS.iter().find(|&&(open, _)| open == c).map(|p| p.1);
    let close = match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        // 单引号不是字符串定界符的语言（如 Rust），单引号多用于生命周期，不补全。
        '\'' if !wrapping && !language.single_quote_string => None,
        '`' if !wrapping && !language.backtick_string => None,
        // 紧跟在单词之后的引号多用作撇号（如 don't），不补全；紧跟在同种引号之后时通常是在
        // 输入连续引号（```、"""），同样不补全。
        '"' | '\'' | '`' => (wrapping || !follows_word_or_quote(prev, c)).then_some(c),
        _ if language.cjk_pairs && cjk_close.is_some() => cjk_close,
        _ if wrapping && language.surround.contains(&c) => Some(c),
        _ => None,
    };

    match close {
        Some(close)
            if wrapping
                || before_gap(next)
                || (auto_pair_group(c) == Some(AutoPair::Brackets)
                    && matches!(next, Some('"' | '\'' | '`'))
                    && highlighter.closes_quote(text, sel.head, STATE_SCAN)) =>
        {
            let inner = text.substring(sel.from(), sel.to());
            let mut transaction =
                edit::replace_selection(text, sel, &format!("{c}{inner}{close}"), EditKind::Other);
            let start = sel.from() + 1;
            transaction.after = Selection::new(start, start + inner.chars().count());
            transaction
        }
        _ => edit::replace_selection(text, sel, s, kind),
    }
}

/// Markdown 中自动补全的中文括号和引号（左半边，右半边）。
///
/// 中文的左右引号是不同的字符，没有撇号的歧义，按括号处理。
const CJK_PAIRS: [(char, char); 7] = [
    ('（', '）'),
    ('【', '】'),
    ('《', '》'),
    ('「', '」'),
    ('『', '』'),
    ('“', '”'),
    ('‘', '’'),
];

/// 返回字符所属的自动配对组，左右两侧使用同一个开关。
fn auto_pair_group(c: char) -> Option<AutoPair> {
    Some(match c {
        '(' | ')' | '[' | ']' | '{' | '}' => AutoPair::Brackets,
        '"' | '\'' | '`' => AutoPair::Quotes,
        _ if CJK_PAIRS
            .iter()
            .any(|&(open, close)| c == open || c == close) =>
        {
            AutoPair::Cjk
        }
        _ => return None,
    })
}

/// 位于字符 `prev` 之后的引号 `quote` 是否不作为字符串的起始引号。
///
/// 紧跟单词的引号是撇号（如 don't），紧跟同种引号的是代码块围栏或三引号字符串的一部分。
fn follows_word_or_quote(prev: Option<char>, quote: char) -> bool {
    prev.is_some_and(|p| p.is_alphanumeric() || p == '_' || p == quote)
}

/// 返回位置 `pos` 处的引号前的字符；引号前是语言的字符串前缀（`f"`、`rb'`、`u8"`）时返回
/// `None`，引号按字符串的起始引号处理。
///
/// 前缀须是引号前的完整单词：`elif"`、`self'` 中的引号仍是紧跟单词的撇号。
fn quote_predecessor(text: &impl Lines, pos: usize, language: &Language) -> Option<char> {
    let prev = text.char_at(pos.checked_sub(1)?)?;
    let has_prefix = prev.is_ascii_alphanumeric()
        && language.string_prefixes.iter().any(|prefix| {
            pos.checked_sub(prefix.len()).is_some_and(|start| {
                let before = start.checked_sub(1).and_then(|at| text.char_at(at));
                // 非 ASCII 标识符可含组合记号，不能从中拆出前缀。
                !before.is_some_and(|c| {
                    language.is_name_char(c) || (!c.is_ascii() && !c.is_whitespace())
                }) && text.substring(start, pos).eq_ignore_ascii_case(prefix)
            })
        });
    (!has_prefix).then_some(prev)
}

/// 光标后的字符 `next` 是否允许自动补全右侧字符：只有文档末尾、空白、右括号和分隔符允许。
fn before_gap(next: Option<char>) -> bool {
    next.is_none_or(|n| {
        n.is_whitespace()
            || matches!(n, ')' | ']' | '}' | ',' | ';' | ':')
            || matches!(
                n,
                '）' | '】' | '》' | '」' | '』' | '”' | '’' | '，' | '。' | '、'
            )
            || matches!(n, '；' | '：' | '！' | '？')
    })
}

/// 光标是否位于空的括号或引号对之间，此时退格同时删除左右两个字符。
///
/// 引号沿用自动补全的判断规则：`"a"|"b"` 中光标两侧的引号分属两个字符串，不构成引号对。
fn inside_empty_pair(
    text: &impl Lines,
    sel: Selection,
    language: &Language,
    auto_pairs: AutoPairs,
) -> bool {
    if !sel.is_empty() {
        return false;
    }
    let Some(open_at) = sel.head.checked_sub(1) else {
        return false;
    };
    let (Some(open), Some(close)) = (text.char_at(open_at), text.char_at(sel.head)) else {
        return false;
    };
    if auto_pair_group(open).is_some_and(|pair| !auto_pairs.enabled(pair)) {
        return false;
    }
    match (open, close) {
        ('(', ')') | ('[', ']') | ('{', '}') => true,
        ('"', '"') => quotes_pair(text, open_at, open, language),
        ('\'', '\'') => language.single_quote_string && quotes_pair(text, open_at, open, language),
        ('`', '`') => language.backtick_string && quotes_pair(text, open_at, open, language),
        pair => language.cjk_pairs && CJK_PAIRS.contains(&pair),
    }
}

/// 从 `open_at` 开始的两个引号是否满足自动补全的条件。
fn quotes_pair(text: &impl Lines, open_at: usize, quote: char, language: &Language) -> bool {
    !follows_word_or_quote(quote_predecessor(text, open_at, language), quote)
        && before_gap(text.char_at(open_at + 2))
}

#[cfg(test)]
mod tests;
