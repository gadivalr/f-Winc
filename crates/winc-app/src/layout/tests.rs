//! `layout` 的测试：命中的区域取靠前一条。

use super::*;

#[test]
fn sidebar_and_tab_bar_share_an_edge_while_opening() {
    for width in [640.0, 1280.0] {
        for shown in [0.0, 0.25, 0.5, 1.0] {
            let layout = Layout::compute(width, 820.0, 280.0, shown, 0, 0, 48.0, 26.0);
            assert_eq!(layout.sidebar.y, layout.top_bar.y);
            assert_eq!(layout.editor.x, layout.top_bar.x);
            assert_eq!(layout.editor.y, layout.top_bar.bottom());
            if shown > 0.0 {
                assert_eq!(layout.sidebar.right(), layout.top_bar.x);
                if shown == 1.0 {
                    assert_eq!(layout.tabs.x, layout.editor.x);
                }
            } else {
                assert_eq!(layout.top_bar.x, ISLAND_MARGIN);
            }
        }
    }
}

#[test]
fn pdf_export_dialog_fits_its_longest_label() {
    // 「Bottom margin (mm)」es la etiqueta más larga: con 76 px de columna quedaba cortada
    // a la izquierda del diálogo. La columna propia del diálogo de exportación la contiene.
    let layout = DialogLayout::pdf_export(Rect::new(0.0, 0.0, 1280.0, 820.0), 8);
    assert_eq!(layout.card.w, 600.0);
    assert_eq!(layout.labels.len(), 8);
    for label in &layout.labels {
        assert!(label.w >= 150.0, "{label:?}");
    }
    assert!(layout.pdf_fields[0].x > layout.labels[0].right());
    assert!(layout.pdf_fields[0].w > 200.0, "{:?}", layout.pdf_fields[0]);

    // En una ventana estrecha el diálogo se encoge sin romper la geometría.
    let narrow = DialogLayout::pdf_export(Rect::new(0.0, 0.0, 320.0, 480.0), 8);
    assert!(narrow.card.w <= 320.0);
    assert!(narrow.pdf_fields.iter().all(|field| field.w >= 0.0));
}

#[test]
fn hit_takes_the_first_region_under_the_point() {
    let regions = [
        (Rect::new(0.0, 0.0, 10.0, 10.0), 'a'),
        (Rect::new(5.0, 5.0, 10.0, 10.0), 'b'),
    ];
    assert_eq!(hit(&regions, 7.0, 7.0), Some('a'));
    assert_eq!(hit(&regions, 12.0, 12.0), Some('b'));
    assert_eq!(hit(&regions, 30.0, 30.0), None);
}
