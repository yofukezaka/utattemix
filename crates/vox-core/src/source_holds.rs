//! 分離の結果の受け渡し (f223) で、ワーカーと UI スレッドが共有する状態。 掃除から守る音源と一時ファイルの印と、
//! 登録簿の写し。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use vox_io::source_files::{is_same_place, source_hash_in_file_name};
use vox_model::SourceHash;

use crate::registry::SourceRegistry;

/// 掃除から守る音源 (ハッシュ) と分離の一時ファイル (場所) の一覧。 複製は同じ一覧を指す。 音源をハッシュで持つのは、
/// 守っている間に読む場所が替わっても効くようにするため。
#[derive(Clone, Default)]
pub(crate) struct SourceHolds {
    held: Arc<Mutex<Held>>,
}

#[derive(Default)]
struct Held {
    items: Vec<(u64, Item)>,
    next: u64,
}

enum Item {
    Source(SourceHash),
    File(PathBuf),
}

/// 守っている印。 捨てると外れる。
#[must_use = "捨てると、掃除からすぐに守られなくなる"]
pub(crate) struct SourceHold {
    holds: SourceHolds,
    number: u64,
}

impl Drop for SourceHold {
    fn drop(&mut self) {
        self.holds
            .held()
            .items
            .retain(|(number, _)| *number != self.number);
    }
}

impl SourceHolds {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn hold(&self, item: Item) -> SourceHold {
        let mut held = self.held();
        let number = held.next;
        held.next += 1;
        held.items.push((number, item));
        SourceHold {
            holds: self.clone(),
            number,
        }
    }

    pub(crate) fn hold_source(&self, hash: SourceHash) -> SourceHold {
        self.hold(Item::Source(hash))
    }

    pub(crate) fn hold_file(&self, path: &Path) -> SourceHold {
        self.hold(Item::File(path.to_path_buf()))
    }

    pub(crate) fn holds_source(&self, hash: &SourceHash) -> bool {
        self.held()
            .items
            .iter()
            .any(|(_, item)| matches!(item, Item::Source(held) if held == hash))
    }

    /// 今、印の付いている音源。
    pub(crate) fn held_sources(&self) -> Vec<SourceHash> {
        self.held()
            .items
            .iter()
            .filter_map(|(_, item)| match item {
                Item::Source(hash) => Some(*hash),
                Item::File(_) => None,
            })
            .collect()
    }

    /// `is_same_place` と同じ規則で比べる。
    pub(crate) fn holds_file(&self, path: &Path) -> bool {
        self.held()
            .items
            .iter()
            .any(|(_, item)| matches!(item, Item::File(held) if is_same_place(held, path)))
    }
}

/// 登録簿の写しの、音源 1 つ分。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RegisteredPlace {
    pub(crate) path: PathBuf,
    pub(crate) generated: bool,
    pub(crate) missing: bool,
}

/// 登録簿の写し。 `publish_source_places` が入れ替え、ワーカーが読む。 複製は同じ写しを指す。
#[derive(Clone, Default)]
pub(crate) struct RegisteredPlaces {
    places: Arc<Mutex<Places>>,
}

#[derive(Default)]
struct Places {
    registered: HashMap<SourceHash, RegisteredPlace>,
    /// 読み込みと再リンクに成功したファイルの場所。
    loaded: Vec<PathBuf>,
}

impl RegisteredPlaces {
    fn places(&self) -> MutexGuard<'_, Places> {
        self.places
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn get(&self, hash: &SourceHash) -> Option<RegisteredPlace> {
        self.places().registered.get(hash).cloned()
    }

    /// `path` を、印のない音源として読んでいるか (印のない登録の場所と、読み込みに成功した場所)。 読み込みに
    /// 成功した場所は、名前のハッシュの登録に印があるものを除く。 ファイル操作はしない。
    pub(crate) fn is_ordinary(&self, path: &Path) -> bool {
        let places = self.places();
        let unmarked = places
            .registered
            .values()
            .any(|place| !place.generated && is_same_place(&place.path, path));
        if unmarked {
            return true;
        }
        let marked = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(source_hash_in_file_name)
            .and_then(|hash| places.registered.get(&hash))
            .is_some_and(|place| place.generated);
        !marked
            && places
                .loaded
                .iter()
                .any(|loaded| is_same_place(loaded, path))
    }

    /// 写しを、今の `registry` の内容と、読み込みに成功した場所 `loaded` に入れ替える。
    pub(crate) fn replace(&self, registry: &SourceRegistry, loaded: &[PathBuf]) {
        let registered = registry
            .all_sources()
            .into_iter()
            .map(|source| {
                let place = RegisteredPlace {
                    missing: registry.missing(&source.hash).is_some(),
                    generated: source.generated.is_some(),
                    path: source.path,
                };
                (source.hash, place)
            })
            .collect();
        *self.places() = Places {
            registered,
            loaded: loaded.to_vec(),
        };
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use vox_io::PcmPins;
    use vox_model::{FrameCount, GeneratedFrom, Source, SourceHash};

    use super::{RegisteredPlaces, SourceHolds};
    use crate::registry::{MissingKind, SourceRegistry};

    const FIRST: SourceHash = SourceHash([1; 32]);
    const SECOND: SourceHash = SourceHash([2; 32]);

    #[test]
    fn f223_a_source_stays_held_until_every_hold_of_it_is_dropped() {
        let holds = SourceHolds::default();
        let shared = holds.clone();
        assert!(!holds.holds_source(&FIRST), "印を取る前");

        let one = holds.hold_source(FIRST);
        let two = shared.hold_source(FIRST);

        assert!(shared.holds_source(&FIRST), "複製は同じ一覧を指す");
        assert!(!holds.holds_source(&SECOND), "別の音源");
        drop(one);
        assert!(holds.holds_source(&FIRST), "もう 1 つの印が残る");
        drop(two);
        assert!(!holds.holds_source(&FIRST), "すべて捨てた後");
    }

    /// `registry` に、`path` を読む参照切れのソース (ハッシュは `byte` の並び) を登録する。
    fn register(registry: &mut SourceRegistry, byte: u8, path: &str, marked: bool) {
        let source = Source {
            hash: SourceHash([byte; 32]),
            path: PathBuf::from(path),
            sample_rate: 48000,
            channels: 1,
            frames: FrameCount(1),
            generated: marked.then(|| GeneratedFrom {
                from: SourceHash([0xcc; 32]),
                model: "model".to_string(),
            }),
        };
        let missing = MissingKind::NotFound {
            path: source.path.clone(),
        };
        let pin = Arc::new(PcmPins::new()).pin(Path::new("C:\\cache"), source.hash);
        registry.register_missing(source, missing, pin);
    }

    #[test]
    fn f223_a_place_is_ordinary_when_a_source_without_a_mark_is_read_from_it() {
        let named = |byte: &str| format!("C:\\p\\sources\\{}.wav", byte.repeat(32));
        let mut registry = SourceRegistry::new();
        register(&mut registry, 1, "C:\\u\\plain.wav", false);
        register(&mut registry, 2, &named("02"), true);
        register(&mut registry, 3, "C:\\u\\third.wav", false);
        let loaded = [
            PathBuf::from("C:\\u\\loaded.wav"),
            PathBuf::from(named("02")),
            PathBuf::from(named("03")),
            PathBuf::from(named("04")),
        ];
        let places = RegisteredPlaces::default();

        places.replace(&registry, &loaded);

        let ordinary = |path: &str| places.is_ordinary(Path::new(path));
        assert!(ordinary("C:\\u\\plain.wav"), "印のない登録の場所");
        assert!(ordinary("c:\\U\\PLAIN.WAV"), "大文字・小文字");
        assert!(ordinary("C:\\u\\loaded.wav"), "読み込みに成功した場所");
        assert!(ordinary(&named("03")), "名前のハッシュの登録に印がない");
        assert!(ordinary(&named("04")), "名前のハッシュの登録がない");
        assert!(!ordinary(&named("02")), "名前のハッシュの登録に印がある");
        assert!(!ordinary("C:\\u\\other.wav"), "読んでいない");
    }

    #[test]
    fn f223_a_file_is_held_by_its_place_in_any_letter_case_until_the_hold_is_dropped() {
        let holds = SourceHolds::default();
        let path = Path::new("C:\\s\\sources\\separation-1.wav");

        let hold = holds.hold_file(path);
        let source = holds.hold_source(FIRST);

        assert!(holds.holds_file(path));
        assert!(holds.holds_file(Path::new("c:\\S\\sources\\SEPARATION-1.WAV")));
        assert!(!holds.holds_file(Path::new("C:\\s\\sources\\separation-2.wav")));
        drop(hold);
        assert!(!holds.holds_file(path), "捨てた後");
        assert!(holds.holds_source(&FIRST), "別の印は残る");
        drop(source);
    }
}
