//! 「比較して聴く」の設定のテスト (feature doc f078 の U1・U2)。 設定は UI の状態で、ドキュメントの変更ではない。

use crate::test_support::{TempDir, config};
use crate::{CompareTarget, Session};

fn session(tmp: &TempDir) -> Session {
    Session::new(config(tmp.cache_dir()))
}

#[test]
fn u2_a_new_session_starts_with_no_compare_and_no_split() {
    let tmp = TempDir::new("cmp-a");
    let session = session(&tmp);
    assert_eq!(session.compare_target(), CompareTarget::None);
    assert!(!session.split_compare());
}

#[test]
fn u1_the_target_and_the_split_are_read_back() {
    let tmp = TempDir::new("cmp-b");
    let mut session = session(&tmp);
    session.set_compare_target(CompareTarget::Uncorrected);
    assert_eq!(session.compare_target(), CompareTarget::Uncorrected);
    session.set_compare_target(CompareTarget::None);
    assert_eq!(session.compare_target(), CompareTarget::None);
    // 比較なしのままでも、左右で比較は切り替えられる
    session.set_split_compare(true);
    assert!(session.split_compare());
    assert_eq!(session.compare_target(), CompareTarget::None);
    session.set_split_compare(false);
    assert!(!session.split_compare());
}

#[test]
fn u2_changing_the_settings_is_not_a_document_change() {
    let tmp = TempDir::new("cmp-c");
    let mut session = session(&tmp);
    assert!(!session.is_dirty());
    assert_eq!(session.history_len(), 0);
    let document = session.document().clone();
    session.set_compare_target(CompareTarget::Uncorrected);
    session.set_split_compare(true);
    assert!(!session.is_dirty());
    assert_eq!(session.history_len(), 0);
    assert!(!session.can_undo());
    assert_eq!(&document, session.document());
}

#[test]
fn u2_a_new_project_keeps_the_settings() {
    let tmp = TempDir::new("cmp-d");
    let mut session = session(&tmp);
    session.set_compare_target(CompareTarget::Uncorrected);
    session.set_split_compare(true);
    assert!(session.new_project());
    assert_eq!(session.compare_target(), CompareTarget::Uncorrected);
    assert!(session.split_compare());
}
