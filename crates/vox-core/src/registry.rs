//! ソースの登録簿。 ドキュメントの版には入れず、Undo/Redo で変わらない。

use std::collections::HashMap;
use std::sync::Arc;

use vox_io::PcmMap;
use vox_model::{Source, SourceHash};

use crate::peaks::WaveformPeaks;

/// 登録したソースと、そのサンプル (メモリマップ) と波形ピーク。
struct Entry {
    source: Source,
    pcm: Arc<PcmMap>,
    peaks: WaveformPeaks,
}

/// 読み込みが完了したソースの登録簿 (ハッシュ → ソースの情報)。
///
/// 同じハッシュのソースは 1 件だけ持ち、最初に登録したパスのまま変えない。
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

    /// 登録したソースの件数。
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
            pcm: Arc::new(pcm),
            peaks,
        });
    }

    /// ソースのサンプルのメモリマップ (レンダリングが読む。 登録簿が生きている間、共有して持つ)。
    pub(crate) fn pcm(&self, hash: &SourceHash) -> Option<Arc<PcmMap>> {
        self.entries.get(hash).map(|entry| Arc::clone(&entry.pcm))
    }

    /// キャッシュファイルをメモリマップして読むサンプル (チャンネルを交互に並べた 32-bit float)。
    pub(crate) fn samples(&self, hash: &SourceHash) -> Option<&[f32]> {
        self.entries.get(hash).map(|entry| entry.pcm.samples())
    }

    pub(crate) fn peaks(&self, hash: &SourceHash) -> Option<&WaveformPeaks> {
        self.entries.get(hash).map(|entry| &entry.peaks)
    }
}
