//! ソースの登録簿。 ドキュメントの版には入れず、Undo/Redo で変わらない。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use vox_io::{PcmMap, PcmPin};
use vox_model::{Source, SourceHash};

use crate::peaks::WaveformPeaks;

/// 参照切れのソースの状態 (プロジェクトを開いたときに決まる)。 `path` は `project.json` の `sources[].path`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissingKind {
    /// パスのファイルがない (パスが絶対パスでないものを含む)。
    NotFound { path: PathBuf },
    /// 内容のハッシュが保存時と違う。
    HashMismatch { path: PathBuf },
    /// ハッシュの計算かサンプルの用意に失敗した。
    Unreadable { path: PathBuf },
}

/// サンプルを用意できたか、参照切れか。
enum Content {
    Ready {
        pcm: Arc<PcmMap>,
        peaks: WaveformPeaks,
    },
    /// `pin` は、参照切れの間も、ソースの `.pcm` をキャッシュの掃除から守る。
    Missing { kind: MissingKind, _pin: PcmPin },
}

/// 登録したソースと、そのサンプル (メモリマップ) と波形ピーク。 参照切れのソースは、サンプルとピークを持たない。
struct Entry {
    source: Source,
    content: Content,
}

/// ソースの登録簿 (ハッシュ → ソースの情報)。
///
/// 同じハッシュのソースは 1 件だけ持ち、最初に登録したパスのまま変えない。 プロジェクトを開いたときの参照切れの
/// ソースは、`project.json` の値のまま登録し、サンプルとピークを持たない。
#[derive(Default)]
pub struct SourceRegistry {
    entries: HashMap<SourceHash, Entry>,
}

impl SourceRegistry {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// ハッシュに対応するソースの情報。
    pub fn get(&self, hash: &SourceHash) -> Option<&Source> {
        self.entries.get(hash).map(|entry| &entry.source)
    }

    /// 参照切れのソースの状態。 参照切れでない (サンプルを用意できた) か、登録していなければ `None`。
    pub fn missing(&self, hash: &SourceHash) -> Option<&MissingKind> {
        match &self.entries.get(hash)?.content {
            Content::Missing { kind, .. } => Some(kind),
            Content::Ready { .. } => None,
        }
    }

    /// 登録したすべてのソースの写し (参照切れを含む。 順序は決めない)。
    pub(crate) fn all_sources(&self) -> Vec<Source> {
        self.entries
            .values()
            .map(|entry| entry.source.clone())
            .collect()
    }

    /// 登録したソースの件数 (参照切れを含む)。
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 同じハッシュがなければ登録する。 すでにあれば何も変えない (パスも最初のまま)。
    pub(crate) fn register(&mut self, source: Source, pcm: PcmMap, peaks: WaveformPeaks) {
        self.entries.entry(source.hash).or_insert(Entry {
            source,
            content: Content::Ready {
                pcm: Arc::new(pcm),
                peaks,
            },
        });
    }

    /// ソースを登録する。 同じハッシュが参照切れのソースなら、サンプルを用意できた `source` (パスを含む) で置き換えて
    /// (再リンク) `true` を返す。 すでにサンプルを用意できているソースなら何も変えず (パスも最初のまま)、まだなければ
    /// 登録する。 どちらも `false`。
    pub(crate) fn register_or_relink(
        &mut self,
        source: Source,
        pcm: PcmMap,
        peaks: WaveformPeaks,
    ) -> bool {
        if self.missing(&source.hash).is_some() {
            return self.relink(source, pcm, peaks);
        }
        self.register(source, pcm, peaks);
        false
    }

    /// 参照切れのソースを、サンプルを用意できた `source` (新しいパス、用意で得たサンプルレート・チャンネル数・
    /// フレーム数) で置き換える。 分離の印は、置き換える前のものを残す。 参照切れでなければ (登録していない・
    /// すでに解消した) 何も変えず `false`。
    pub(crate) fn relink(&mut self, mut source: Source, pcm: PcmMap, peaks: WaveformPeaks) -> bool {
        let Some(entry) = self.entries.get_mut(&source.hash) else {
            return false;
        };
        if !matches!(entry.content, Content::Missing { .. }) {
            return false;
        }
        source.generated = entry.source.generated.take();
        *entry = Entry {
            source,
            content: Content::Ready {
                pcm: Arc::new(pcm),
                peaks,
            },
        };
        true
    }

    /// 参照切れのソースを、`source` (`project.json` の値) のまま登録する。 `pin` は要素が持ち続ける
    /// (ソースの `.pcm` を掃除から守る)。 すでにあれば何も変えない (`pin` は手放す)。
    pub(crate) fn register_missing(&mut self, source: Source, kind: MissingKind, pin: PcmPin) {
        self.entries.entry(source.hash).or_insert(Entry {
            source,
            content: Content::Missing { kind, _pin: pin },
        });
    }

    /// ソースのサンプルのメモリマップ (レンダリングが読む。 登録簿が生きている間、共有して持つ)。
    /// 参照切れなら `None`。
    pub(crate) fn pcm(&self, hash: &SourceHash) -> Option<Arc<PcmMap>> {
        match &self.entries.get(hash)?.content {
            Content::Ready { pcm, .. } => Some(Arc::clone(pcm)),
            Content::Missing { .. } => None,
        }
    }

    /// キャッシュファイルをメモリマップして読むサンプル (チャンネルを交互に並べた 32-bit float)。
    /// 参照切れなら `None`。
    pub(crate) fn samples(&self, hash: &SourceHash) -> Option<&[f32]> {
        match &self.entries.get(hash)?.content {
            Content::Ready { pcm, .. } => Some(pcm.samples()),
            Content::Missing { .. } => None,
        }
    }

    pub(crate) fn peaks(&self, hash: &SourceHash) -> Option<&WaveformPeaks> {
        match &self.entries.get(hash)?.content {
            Content::Ready { peaks, .. } => Some(peaks),
            Content::Missing { .. } => None,
        }
    }
}
