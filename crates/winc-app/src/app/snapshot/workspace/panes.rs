//! 编辑区窗格的测试：拆分、点击换前台、拖动分隔线、关掉窗格最后一个标签时合并、展开前台窗格，
//! 以及随现场保存和恢复。

use super::*;
use crate::keymap::Action;
#[cfg(unix)]
use crate::theme::RADIUS_ISLAND;

#[test]
fn closing_a_document_removes_it_from_every_pane() {
    let dir = sample_folder("panes-close");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.open_path(&dir.join("src/main.rs"));
    let main = app.editor.active().unwrap().id;
    // 左边留着 short.rs 和 main.rs，右边只开 short.rs。
    app.editor.active = app.editor.index_of(app.editor.tabs()[0].id);
    app.run_action(Action::SplitRight);
    let right = app.editor.panes.focused;
    // 文件删掉了：只在左边开着的 main.rs 也关掉。
    app.close_documents(&[main]);
    assert!(app.editor.document(main).is_none());
    assert!(app.editor.panes.is_split());
    assert_eq!(app.editor.panes.focused, right);
    // 左边唯一剩下的 short.rs 也关掉：两边都去掉，只剩一个空的窗格。
    let short = app.editor.active().unwrap().id;
    app.close_documents(&[short]);
    assert!(app.editor.documents.is_empty());
    assert!(!app.editor.panes.is_split());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 前台窗格中第 `index` 个标签的中点。
fn tab_point(app: &App, index: usize) -> (f32, f32) {
    let rect = app.hits.tabs.iter().find(|h| h.index == index).unwrap().tab;
    (rect.x + 20.0, rect.y + rect.h / 2.0)
}

#[test]
fn a_stale_selection_stays_within_its_pane() {
    let dir = sample_folder("panes-tab-selection");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.open_path(&dir.join("src/main.rs"));
    let short = app.editor.tabs()[0].id;
    let main = app.editor.tabs()[1].id;
    // 右侧窗格同样打开 short.rs；在左侧窗格选中两个标签后，关闭其中的 short.rs。
    app.activate_tab(0);
    app.run_action(Action::SplitRight);
    paint(&mut app);
    let left = app.panes.rects[0];
    click(&mut app, (left.editor.x + 120.0, left.editor.y + 60.0));
    app.activate_tab(0);
    app.select_tab_range(1);
    app.close_tab(0);
    paint(&mut app);
    assert_eq!(app.tabs.marked, [short, main]);
    assert_eq!(app.tab_selection(), [main]);

    let at = tab_point(&app, 0);
    right_click(&mut app, at);
    assert!(menu_commands(&app).contains(&(MenuCommand::CloseRight, false)));
    app.run_menu_command(MenuCommand::CloseRight);
    assert_eq!(app.editor.tabs()[0].id, main);
    assert!(app.editor.document(short).is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归：编辑区卡片的圆角按整张卡片修整。此前按前台窗格的编辑区计算，上下拆分、前台在上时
/// 圆角修在了两个窗格之间，卡片底部反而是直角；三栏合并时同样修在了操作栏上沿。
#[cfg(unix)]
#[test]
fn the_editor_card_keeps_its_corners_when_split() {
    let dir = sample_folder("panes-corners");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.panels.sidebar.visible = true;
    app.relayout();
    paint(&mut app);
    let card = app.editor_card();
    let bar = app.layout.top_bar;
    assert_eq!((card.x, card.right(), card.y), (bar.x, bar.right(), bar.y));

    app.run_action(Action::SplitDown);
    paint(&mut app);
    let top = app.panes.rects[0];
    app.focus_pane(top.id);
    paint(&mut app);
    assert_eq!(app.editor.panes.focused, top.id);
    let card = app.editor_card();
    let frame = app.palette.frame_bg;
    // 左下角与侧栏相接，露出侧栏底色；右下角露出窗口底色。窗格之间不修圆角。
    assert!(near(
        pixel(&app, (card.x + 0.5, card.bottom() - 0.5)),
        app.palette.sidebar_bg
    ));
    assert!(near(
        pixel(&app, (card.right() - 0.5, card.bottom() - 0.5)),
        frame
    ));
    let inner = top.editor;
    assert!(!near(
        pixel(&app, (inner.x + 0.5, inner.bottom() - 0.5)),
        frame
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn sidebar_tabs_and_active_content_form_connected_surfaces() {
    let dir = sample_folder("connected-chrome");
    for dark in [false, true] {
        let mut app = app_with(&dir.join("short.rs"), dark);
        app.panels.sidebar.visible = true;
        app.relayout();
        shoot_if_asked(
            &mut app,
            if dark {
                "connected-chrome-dark"
            } else {
                "connected-chrome-light"
            },
        );
        let sidebar = app.layout.sidebar;
        let card = app.editor_card();
        let chrome = app.palette.sidebar_bg;
        let content = app.palette.editor_bg;
        assert_eq!(sidebar.right(), card.x);
        for x in [card.x - 0.5, card.x + 0.5] {
            assert!(near(pixel(&app, (x, card.y + 0.5)), chrome));
        }
        let tab = app
            .hits
            .tabs
            .iter()
            .find(|h| Some(h.index) == app.editor.active)
            .unwrap()
            .tab;
        assert_eq!(
            tab.x, app.layout.editor.x,
            "首个标签与正文左边对齐，不留台阶"
        );
        for y in [
            tab.bottom() - 0.5,
            tab.bottom() + 0.5,
            app.layout.editor.y + 0.5,
        ] {
            assert!(near(pixel(&app, (tab.x + 0.5, y)), app.palette.border));
        }
        for y in [
            tab.bottom() - 0.5,
            tab.bottom() + 0.5,
            app.layout.editor.y - 0.5,
        ] {
            assert!(
                near(pixel(&app, (tab.x + tab.w / 2.0, y)), content),
                "dark={dark}, tab={tab:?}, y={y}, pixel={:08x}, content={content:?}",
                pixel(&app, (tab.x + tab.w / 2.0, y))
            );
        }
        assert!(near(
            pixel(&app, (card.x + 0.5, app.layout.editor.y + 80.0)),
            app.palette.border
        ));
        assert!(near(
            pixel(
                &app,
                (app.layout.editor.right() - 20.0, app.layout.editor.y + 0.5)
            ),
            app.palette.border
        ));

        // 切到第二个标签后，正文左上角仍为圆角；切回首个标签则恢复连续竖边。
        app.open_path(&dir.join("src/main.rs"));
        shoot_if_asked(
            &mut app,
            if dark {
                "connected-chrome-second-dark"
            } else {
                "connected-chrome-second-light"
            },
        );
        let area = app.layout.editor;
        assert!(near(pixel(&app, (area.x + 0.5, area.y + 0.5)), chrome));
        assert!(near(
            pixel(&app, (area.x + 0.5, area.y + RADIUS_ISLAND + 2.0)),
            app.palette.border
        ));
        assert!(near(
            pixel(&app, (area.x + RADIUS_ISLAND + 2.0, area.y + 0.5)),
            app.palette.border
        ));
        app.activate_tab(0);
        paint(&mut app);
        assert!(near(
            pixel(&app, (area.x + 0.5, area.y + 0.5)),
            app.palette.border
        ));
        app.run_action(Action::SplitDown);
        shoot_if_asked(
            &mut app,
            if dark {
                "connected-chrome-split-dark"
            } else {
                "connected-chrome-split-light"
            },
        );
        for pane in &app.panes.rects {
            assert_eq!(pane.tabs.x, pane.editor.x);
            assert!(near(
                pixel(&app, (pane.whole.right() - 2.0, pane.tabs.y + 16.0)),
                chrome
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 贴近窗口圆角的卡片角与窗口圆角同心，不小于窗口圆角的一半；其余的角，以及窗口没有圆角时，
/// 半径为 `RADIUS_ISLAND`。
#[cfg(unix)]
#[test]
fn island_corners_adapt_to_outer_window_corners() {
    let dir = sample_folder("island-adaptive-corners");
    let mut app = app_with(&dir.join("short.rs"), false);
    app.panels.sidebar.visible = true;
    app.config.status_bar = Some(true);
    app.relayout();
    paint(&mut app);

    let r = crate::theme::RADIUS_ISLAND;
    let frame = app.palette.frame_bg;

    // 窗口圆角为 20：只有贴近窗口顶角的侧栏左上角、编辑区右上角改为 20 - 6 = 14。
    app.window.corner_radii = [20.0; 4];
    assert_eq!(
        app.island_corners(app.layout.sidebar),
        [14.0, r, r, r],
        "状态栏打开时侧栏底部不贴窗底"
    );
    assert_eq!(
        app.island_corners(app.editor_card()),
        [r, 14.0, r, r],
        "侧栏打开时编辑区左上不贴窗左"
    );
    paint(&mut app);
    let sidebar = app.layout.sidebar;
    let card = app.editor_card();
    // 距角 (3, 3) 处：半径 14 的角露出窗口底色，半径 10 的角仍是卡片。
    assert!(near(pixel(&app, (sidebar.x + 3.0, sidebar.y + 3.0)), frame));
    assert!(!near(
        pixel(&app, (sidebar.right() - 3.0, sidebar.y + 3.0)),
        frame
    ));
    assert!(!near(pixel(&app, (card.x + 3.0, card.y + 3.0)), frame));
    assert!(near(pixel(&app, (card.right() - 3.0, card.y + 3.0)), frame));
    assert!(!near(
        pixel(&app, (sidebar.x + 3.0, sidebar.bottom() - 3.0)),
        frame
    ));

    // 隐藏状态栏后，侧栏左下角与编辑区右下角也贴近窗口的底角。
    app.config.status_bar = Some(false);
    app.relayout();
    assert_eq!(app.island_corners(app.layout.sidebar), [14.0, r, r, 14.0]);
    assert_eq!(app.island_corners(app.editor_card()), [r, 14.0, 14.0, r]);
    paint(&mut app);
    let sidebar = app.layout.sidebar;
    let card = app.editor_card();
    assert!(near(
        pixel(&app, (sidebar.x + 3.0, sidebar.bottom() - 3.0)),
        frame
    ));
    assert!(near(
        pixel(&app, (card.right() - 3.0, card.bottom() - 3.0)),
        frame
    ));

    // 收起侧栏后，编辑区的左上角贴近窗口的左上角。
    app.panels.sidebar.visible = false;
    app.relayout();
    assert_eq!(
        app.island_corners(app.editor_card()),
        [14.0, 14.0, 14.0, 14.0]
    );

    // 四角的半径各自生效：只有左上角为圆角时，只修整卡片的左上角。
    app.window.corner_radii = [20.0, 0.0, 0.0, 0.0];
    assert_eq!(app.island_corners(app.editor_card()), [14.0, r, r, r]);

    // 窗口圆角为 8（Windows 11）：同心半径 8 - 6 = 2 小于一半，取 4。
    app.window.corner_radii = [8.0; 4];
    assert_eq!(app.island_corners(app.editor_card()), [4.0; 4]);

    // 窗口圆角为 10：同心半径 10 - 6 = 4 小于一半，取 5。
    app.window.corner_radii = [10.0; 4];
    assert_eq!(app.island_corners(app.editor_card()), [5.0; 4]);

    // 界面缩放为 125% 时，窗口圆角先换算为界面的逻辑像素：20 / 1.25 - 6 = 10。
    app.window.corner_radii = [20.0; 4];
    app.config.ui_zoom = Some(125);
    assert_eq!(app.island_corners(app.editor_card()), [10.0; 4]);

    // 窗口没有圆角（最大化、全屏）。
    app.window.corner_radii = [0.0; 4];
    app.config.ui_zoom = None;
    assert_eq!(app.island_corners(app.editor_card()), [r; 4]);

    let _ = std::fs::remove_dir_all(&dir);
}
