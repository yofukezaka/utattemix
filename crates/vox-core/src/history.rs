//! 編集履歴。 ドキュメントの版のスタック (`docs/tech-spec.md` の `## 編集と Undo/Redo`)。

use std::sync::Arc;

use vox_model::Document;

/// ドキュメントの版のスタック。
///
/// 先頭は最初の版。 `position` が現在の版の位置で、それより前が Undo できる版、後ろが Redo できる版。
/// 構造共有のため、1 つの版が持つメモリは、前の版から変わったトラックの分だけになる。
/// 仮の版 (トランザクションの最中の版) は入れない。 履歴の件数に上限は設けない。
pub(crate) struct History {
    versions: Vec<Arc<Document>>,
    position: usize,
}

impl History {
    /// `initial` を最初の版にした、空の履歴。
    pub(crate) fn new(initial: Arc<Document>) -> History {
        History {
            versions: vec![initial],
            position: 0,
        }
    }

    /// 現在の版。
    pub(crate) fn current(&self) -> &Arc<Document> {
        &self.versions[self.position]
    }

    /// 新しい版を積んで現在の版にする。 Redo の側の履歴は捨てる。
    pub(crate) fn push(&mut self, version: Arc<Document>) {
        self.versions.truncate(self.position + 1);
        self.versions.push(version);
        self.position += 1;
    }

    /// 1 つ前の版に戻る。 戻れなければ `false`。
    pub(crate) fn undo(&mut self) -> bool {
        if self.position == 0 {
            return false;
        }
        self.position -= 1;
        true
    }

    /// 1 つ先の版に進む。 進めなければ `false`。
    pub(crate) fn redo(&mut self) -> bool {
        if self.position + 1 >= self.versions.len() {
            return false;
        }
        self.position += 1;
        true
    }

    pub(crate) fn can_undo(&self) -> bool {
        self.position > 0
    }

    pub(crate) fn can_redo(&self) -> bool {
        self.position + 1 < self.versions.len()
    }

    /// 履歴の件数 (現在の版から Undo できる回数。 Redo の側を含めない)。
    pub(crate) fn len(&self) -> usize {
        self.position
    }
}
