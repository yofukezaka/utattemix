//! 編集履歴。 ドキュメントの版のスタック (`docs/tech-spec.md` の `## 編集と Undo/Redo`)。

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use vox_model::{Document, Phrase};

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
/// 版を積むとき (`push`) は、新しく作られたフレーズのうち中身が履歴にあるものと同じものを、その `Arc` に置き換える
/// (`docs/tech-spec.md` の `## 編集と Undo/Redo`)。 索引は `Weak` で持ち、履歴が持たなくなったフレーズを生かさない。
/// 仮の版 (トランザクションの最中の版) は入れない。 履歴の件数に上限は設けない。
pub(crate) struct History {
    versions: Vec<Arc<Document>>,
    /// `versions` と同じ長さ。 版ごとの識別子。
    ids: Vec<VersionId>,
    position: usize,
    /// 中身のハッシュから、そのハッシュのフレーズ (`Weak`) への索引。 ハッシュは候補を絞るだけで、一致は `same_bits` で確かめる。
    index: HashMap<u64, Vec<Weak<Phrase>>>,
    /// フレーズの中身のハッシュ。 既定は `phrase_hash`。
    hash: fn(&Phrase) -> u64,
    /// 偽なら `push` は同じ中身のフレーズをまとめない (索引を引かず、更新もしない)。
    sharing: bool,
    /// テストのときだけ。 `push` で求めたハッシュの回数 (索引を作るときのハッシュは数えない)。
    #[cfg(test)]
    commit_hashes: usize,
}

impl History {
    /// `initial` を最初の版にした、空の履歴。
    pub(crate) fn new(initial: Arc<Document>) -> History {
        History::with_versions(vec![initial], 0)
    }

    /// 保存した履歴から戻す。 `versions` は古い順で空でなく、`position` はその範囲の中にあること。
    /// 版ごとに新しい識別子を振る。
    pub(crate) fn from_parts(versions: Vec<Arc<Document>>, position: usize) -> History {
        debug_assert!(position < versions.len());
        History::with_versions(versions, position)
    }

    /// 版ごとに新しい識別子を振り、すべての版のフレーズから索引を作る。
    fn with_versions(versions: Vec<Arc<Document>>, position: usize) -> History {
        let ids = versions.iter().map(|_| next_version_id()).collect();
        let mut history = History {
            versions,
            ids,
            position,
            index: HashMap::new(),
            hash: phrase_hash,
            sharing: true,
            #[cfg(test)]
            commit_hashes: 0,
        };
        history.rebuild_index();
        history
    }

    /// 索引を、すべての版のフレーズ (ポインターで重複を除く) から作り直す。 ハッシュは `commit_hashes` に数えない。
    fn rebuild_index(&mut self) {
        let mut seen: HashSet<*const Phrase> = HashSet::new();
        let mut index: HashMap<u64, Vec<Weak<Phrase>>> = HashMap::new();
        for version in &self.versions {
            for phrase in version_phrases(version) {
                if seen.insert(Arc::as_ptr(phrase)) {
                    index
                        .entry((self.hash)(phrase))
                        .or_default()
                        .push(Arc::downgrade(phrase));
                }
            }
        }
        self.index = index;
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
    ///
    /// 同じ中身のフレーズをまとめる (`set_sharing`) ときは、積む版のフレーズのうち、積む前の現在の版から引き継いでいない `Arc` を
    /// 中身で調べ、履歴にすでにある同じ中身のフレーズの `Arc` に置き換えた版を積む。 置き換えがなければ渡された版をそのまま積む。
    pub(crate) fn push(&mut self, version: Arc<Document>) {
        let discards_redo = self.versions.len() > self.position + 1;
        self.versions.truncate(self.position + 1);
        self.ids.truncate(self.position + 1);
        if discards_redo {
            self.prune_index();
        }
        let version = if self.sharing {
            self.share_phrases(version)
        } else {
            version
        };
        self.versions.push(version);
        self.ids.push(next_version_id());
        self.position += 1;
    }

    /// 持たなくなったフレーズの項目と、空になった鍵を索引から取り除く。
    fn prune_index(&mut self) {
        self.index.retain(|_, entries| {
            entries.retain(|entry| entry.strong_count() > 0);
            !entries.is_empty()
        });
    }

    /// `version` のフレーズのうち、積む前の現在の版のどのフレーズともポインターが同じでないものを、索引の同じ中身のフレーズに
    /// 置き換える。 相手がなければ索引に加える。 置き換えるフレーズを持つトラックだけを作り直す。
    fn share_phrases(&mut self, version: Arc<Document>) -> Arc<Document> {
        let carried: HashSet<*const Phrase> =
            version_phrases(self.current()).map(Arc::as_ptr).collect();
        // 積む版の新しいフレーズ (ポインター) と、積むフレーズ。 同じ `Arc` は 1 回だけ調べる
        let mut resolved: HashMap<*const Phrase, Arc<Phrase>> = HashMap::new();
        let mut rebuilt: Option<Document> = None;
        for track in version.tracks() {
            let Some(analysis) = &track.analysis else {
                continue;
            };
            let mut phrases = Vec::with_capacity(analysis.phrases.len());
            let mut replaced = false;
            for phrase in &analysis.phrases {
                let pointer = Arc::as_ptr(phrase);
                if carried.contains(&pointer) {
                    phrases.push(Arc::clone(phrase));
                    continue;
                }
                let chosen = match resolved.get(&pointer) {
                    Some(chosen) => Arc::clone(chosen),
                    None => {
                        let chosen = self.find_or_register(phrase);
                        resolved.insert(pointer, Arc::clone(&chosen));
                        chosen
                    }
                };
                replaced |= !Arc::ptr_eq(&chosen, phrase);
                phrases.push(chosen);
            }
            if replaced {
                let mut new_track = (**track).clone();
                if let Some(new_analysis) = new_track.analysis.as_mut() {
                    new_analysis.phrases = phrases;
                }
                let base = rebuilt.as_ref().unwrap_or(&*version);
                // トラックは同じ版から取っており識別子が重ならないので、`None` は不変条件が崩れたときだけ返る
                rebuilt = Some(
                    base.with_track_replaced(new_track)
                        .expect("同じ版のトラックを置き換えるので、トラックの識別子は重ならない"),
                );
            }
        }
        match rebuilt {
            Some(document) => Arc::new(document),
            None => version,
        }
    }

    /// 索引に `phrase` と同じ中身のフレーズがあればその `Arc`、なければ `phrase` を索引に加えて `phrase` を返す。
    fn find_or_register(&mut self, phrase: &Arc<Phrase>) -> Arc<Phrase> {
        #[cfg(test)]
        {
            self.commit_hashes += 1;
        }
        let key = (self.hash)(phrase);
        let entries = self.index.entry(key).or_default();
        for entry in entries.iter() {
            if let Some(found) = entry.upgrade()
                && found.same_bits(phrase)
            {
                return found;
            }
        }
        entries.push(Arc::downgrade(phrase));
        Arc::clone(phrase)
    }

    /// 同じ中身のフレーズをまとめるか切り替える。 `Session` が履歴を作り直すたびに呼ぶ。 真にするときは、索引を履歴の版から作り直す。
    pub(crate) fn set_sharing(&mut self, enabled: bool) {
        if enabled && !self.sharing {
            self.rebuild_index();
        }
        self.sharing = enabled;
        if !enabled {
            self.index.clear();
        }
    }

    /// テストのときだけ。 ハッシュの関数を差し替え、索引を作り直す。
    #[cfg(test)]
    pub(crate) fn set_hash_for_test(&mut self, hash: fn(&Phrase) -> u64) {
        self.hash = hash;
        self.rebuild_index();
    }

    /// テストのときだけ。 `push` で求めたハッシュの回数。
    #[cfg(test)]
    pub(crate) fn commit_hashes_for_test(&self) -> usize {
        self.commit_hashes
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

/// フレーズの中身のハッシュ。 `DefaultHasher::new()` は鍵が固定で、同じ実行の中では同じ値になる。
fn phrase_hash(phrase: &Phrase) -> u64 {
    let mut hasher = DefaultHasher::new();
    phrase.hash_bits(&mut hasher);
    hasher.finish()
}

/// 版のすべてのトラックのフレーズ。 解析結果のないトラックは飛ばす。
fn version_phrases(version: &Document) -> impl Iterator<Item = &Arc<Phrase>> {
    version
        .tracks()
        .iter()
        .filter_map(|track| track.analysis.as_ref())
        .flat_map(|analysis| analysis.phrases.iter())
}

#[cfg(test)]
#[path = "history_index_tests.rs"]
mod index_tests;
