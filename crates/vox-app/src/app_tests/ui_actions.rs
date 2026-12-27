//! 画面の操作と、描いた文字を探す補助のうち、`app_tests` の複数のファイルで使うもの。

use std::panic::{AssertUnwindSafe, catch_unwind};

use egui::accesskit::Role;
use egui::epaint::TextShape;
use egui::{FontId, Rect};

use super::*;

impl Fixture {
    /// `label` のチェックボックスを押して、落ち着くまで描く。 なければ失敗する。
    #[track_caller]
    pub(super) fn click_checkbox(&mut self, label: &str) {
        let node = self.harness.query_by_role_and_label(Role::CheckBox, label);
        assert!(
            node.is_some(),
            "「{label}」のチェックボックスが表示されている"
        );
        if let Some(node) = node {
            node.click();
        }
        self.harness.run();
    }

    /// 開いているメニューの項目 `item` を押して、落ち着くまで描く。 なければ失敗する。
    #[track_caller]
    pub(super) fn press_open_menu_item(&mut self, item: &str) {
        let node = self.menu_item(item);
        assert!(node.is_some(), "「{item}」の項目が表示されている");
        if let Some(node) = node {
            node.click();
        }
        self.harness.run();
    }
}

/// 文が `text` で、中心が `area` の中にある、描いた文字。 ちょうど 1 つでなければ失敗する。
#[track_caller]
pub(super) fn text_in(shapes: &[Shape], area: Rect, text: &str) -> TextShape {
    let found: Vec<&TextShape> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Text(shape)
                if shape.galley.text() == text
                    && area.contains(shape.pos + shape.galley.size() / 2.0) =>
            {
                Some(shape)
            }
            _ => None,
        })
        .collect();
    assert_eq!(found.len(), 1, "{area:?} の中の「{text}」");
    found[0].clone()
}

/// `f` を呼び、パニックしたらその文を返す。 パニックしなければ `None`。
fn panic_message(f: impl FnOnce()) -> Option<String> {
    catch_unwind(AssertUnwindSafe(f)).err().map(|payload| {
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| {
                payload
                    .downcast_ref::<&str>()
                    .map(|text| (*text).to_string())
            })
            .unwrap_or_default()
    })
}

#[test]
fn click_checkbox_toggles_the_named_box() {
    let mut fixture = Fixture::vocal_fixture("ui-check");
    fixture.click_row(0);
    fixture.show_detail();
    assert!(fixture.app().vocal_editor().snap_to_semitone);

    fixture.click_checkbox("半音に合わせる");

    assert!(!fixture.app().vocal_editor().snap_to_semitone);
}

#[test]
fn click_checkbox_fails_with_the_name() {
    let mut fixture = Fixture::new("ui-no-check");

    let message = panic_message(|| fixture.click_checkbox("ない部品"));

    assert!(
        message
            .as_deref()
            .is_some_and(|message| message.contains("「ない部品」")),
        "{message:?}"
    );
}

#[test]
fn press_open_menu_item_presses_the_named_item() {
    let mut fixture = Fixture::new("ui-item");
    fixture.click_menu("ファイル");

    fixture.press_open_menu_item("保存");

    assert_eq!(fixture.dialog.save_calls(), 1);
}

#[test]
fn press_open_menu_item_fails_with_the_name() {
    let mut fixture = Fixture::new("ui-no-item");
    fixture.click_menu("編集");

    let message = panic_message(|| fixture.press_open_menu_item("ない項目"));

    assert!(
        message
            .as_deref()
            .is_some_and(|message| message.contains("「ない項目」")),
        "{message:?}"
    );
}

#[test]
fn text_in_needs_exactly_one_match() {
    let mut harness = Harness::new_ui(|_| {});
    harness.run();
    let painted = |value: &str, y: f32| {
        let galley = harness.ctx.fonts_mut(|fonts| {
            fonts.layout_no_wrap(value.to_owned(), FontId::proportional(14.0), Color32::WHITE)
        });
        Shape::Text(TextShape::new(Pos2::new(10.0, y), galley, Color32::WHITE))
    };
    let area = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));

    // 範囲の中に 1 個 (違う文は数えない)
    let one = [painted("Open", 40.0), painted("Save", 10.0)];
    assert_eq!(text_in(&one, area, "Save").pos, Pos2::new(10.0, 10.0));

    // 同じ文が範囲の外にもう 1 個
    let outside_too = [painted("Save", 200.0), painted("Save", 10.0)];
    assert_eq!(
        text_in(&outside_too, area, "Save").pos,
        Pos2::new(10.0, 10.0)
    );

    for (what, shapes) in [
        ("0 個", vec![painted("Open", 10.0)]),
        ("2 個", vec![painted("Save", 10.0), painted("Save", 40.0)]),
    ] {
        let message = panic_message(|| {
            text_in(&shapes, area, "Save");
        });
        assert!(
            message
                .as_deref()
                .is_some_and(|message| message.contains("「Save」")),
            "{what}: {message:?}"
        );
    }
}
