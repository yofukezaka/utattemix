//! 分離の結果の受け渡し (f223) で、ワーカーと UI スレッドが共有する状態。 掃除から守る音源と一時ファイルの印と、
//! 登録簿の写し。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use vox_io::source_files::is_same_place;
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

    #[cfg_attr(not(test), expect(dead_code, reason = "f226 (#468) が使う"))]
    pub(crate) fn holds_source(&self, hash: &SourceHash) -> bool {
        self.held()
            .items
            .iter()
            .any(|(_, item)| matches!(item, Item::Source(held) if held == hash))
    }

    /// `is_same_place` と同じ規則で比べる。
    #[cfg_attr(not(test), expect(dead_code, reason = "f226 (#468) が使う"))]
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
    places: Arc<Mutex<HashMap<SourceHash, RegisteredPlace>>>,
}

impl RegisteredPlaces {
    fn places(&self) -> MutexGuard<'_, HashMap<SourceHash, RegisteredPlace>> {
        self.places
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn get(&self, hash: &SourceHash) -> Option<RegisteredPlace> {
        self.places().get(hash).cloned()
    }

    /// 写しを、今の `registry` の内容に入れ替える。
    pub(crate) fn replace(&self, registry: &SourceRegistry) {
        let places = registry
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
        *self.places() = places;
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use vox_model::SourceHash;

    use super::SourceHolds;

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
