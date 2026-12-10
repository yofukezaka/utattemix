//! 編集履歴。 ドキュメントの版のスタック (`docs/tech-spec.md` の `## 編集と Undo/Redo`)。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use vox_model::Document;

/// 版の識別子。 版を積むたび、プロジェクトを開いて履歴を作るたびに、アプリの実行中で一意の値を振る。
/// 未保存の変更の判定は、内容の等価ではなくこの識別子の一致で行う (Undo で保存したときの版に戻れば同じ識別子になる)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VersionId(u64);

/// 版の識別子の採番。 セッションをまたいでも重ならない。
static NEXT_VERSION_ID: AtomicU64 = AtomicU64::new(1);

fn next_version_id() -> VersionId {
    VersionId(NEXT_VERSION_ID.fetch_add(1, Ordering::SeqCst))
}

/// ドキュメントの版のスタック。
///
/// 先頭は最初の版。 `position` が現在の版の位置で、それより前が Undo できる版、後ろが Redo できる版。
/// 構造共有のため、1 つの版が持つメモリは、前の版から変わったトラックの分だけになる。
/// 仮の版 (トランザクションの最中の版) は入れない。 履歴の件数に上限は設けない。
pub(crate) struct History {
    versions: Vec<Arc<Document>>,
    /// `versions` と同じ長さ。 版ごとの識別子。
    ids: Vec<VersionId>,
    position: usize,
}

impl History {
    /// `initial` を最初の版にした、空の履歴。
    pub(crate) fn new(initial: Arc<Document>) -> History {
        History {
            versions: vec![initial],
            ids: vec![next_version_id()],
            position: 0,
        }
    }

    /// 保存した履歴から戻す。 `versions` は古い順で空でなく、`position` はその範囲の中にあること。
    /// 版ごとに新しい識別子を振る。
    pub(crate) fn from_parts(versions: Vec<Arc<Document>>, position: usize) -> History {
        debug_assert!(position < versions.len());
        let ids = versions.iter().map(|_| next_version_id()).collect();
        History {
            versions,
            ids,
            position,
        }
    }

    /// 現在の版。
    pub(crate) fn current(&self) -> &Arc<Document> {
        &self.versions[self.position]
    }

    /// 現在の版の識別子。
    pub(crate) fn current_id(&self) -> VersionId {
        self.ids[self.position]
    }

    /// すべての版 (古い順。 Redo の側を含む)。
    pub(crate) fn versions(&self) -> &[Arc<Document>] {
        &self.versions
    }

    /// 現在の版の位置 (0 始まり)。
    pub(crate) fn position(&self) -> usize {
        self.position
    }

    /// 新しい版を積んで現在の版にする。 Redo の側の履歴は捨てる。
    pub(crate) fn push(&mut self, version: Arc<Document>) {
        self.versions.truncate(self.position + 1);
        self.ids.truncate(self.position + 1);
        self.versions.push(version);
        self.ids.push(next_version_id());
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
