//! 曲のキーとトラックのキー。

use crate::{Estimated, MusicalKey};

/// 手で選んだキー。 「キーなし」も値として持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyChoice {
    NoKey,
    Key(MusicalKey),
}

impl KeyChoice {
    /// 選んだキー。 「キーなし」は `None`。
    pub fn key(self) -> Option<MusicalKey> {
        match self {
            KeyChoice::NoKey => None,
            KeyChoice::Key(key) => Some(key),
        }
    }
}

impl From<Option<MusicalKey>> for KeyChoice {
    fn from(key: Option<MusicalKey>) -> Self {
        key.map_or(KeyChoice::NoKey, KeyChoice::Key)
    }
}

/// 曲のキー。 判定値は可能性の高い順の 3 つのキー。
pub type SongKey = Estimated<[MusicalKey; 3], KeyChoice>;

impl Estimated<[MusicalKey; 3], KeyChoice> {
    /// 有効なキー。 手の値があればそれ、なければ判定値の 1 つ目。
    pub fn effective(&self) -> Option<MusicalKey> {
        match self.manual {
            Some(choice) => choice.key(),
            None => self.detected.map(|candidates| candidates[0]),
        }
    }
}

/// トラックのキー。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackKey {
    /// 曲のキーと同じ。
    #[default]
    SameAsSong,
    /// トラックだけの手で選んだキー。
    Own(KeyChoice),
}

impl TrackKey {
    /// このトラックの有効なキー。 `song_key` は曲のキーの有効な値。
    pub fn effective(self, song_key: Option<MusicalKey>) -> Option<MusicalKey> {
        match self {
            TrackKey::SameAsSong => song_key,
            TrackKey::Own(choice) => choice.key(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KeyMode;
    use crate::analysis::fixtures;

    fn key(tonic: u8, mode: KeyMode) -> MusicalKey {
        fixtures::expect_some(MusicalKey::new(tonic, mode), "キー")
    }

    #[test]
    fn key_choice_converts_from_and_to_the_optional_key() {
        let a_minor = key(9, KeyMode::Minor);
        assert_eq!(KeyChoice::from(None), KeyChoice::NoKey);
        assert_eq!(KeyChoice::from(Some(a_minor)), KeyChoice::Key(a_minor));
        assert_eq!(KeyChoice::NoKey.key(), None);
        assert_eq!(KeyChoice::Key(a_minor).key(), Some(a_minor));
    }

    #[test]
    fn track_key_effective() {
        let d_major = key(2, KeyMode::Major);
        let a_minor = key(9, KeyMode::Minor);
        assert_eq!(TrackKey::default(), TrackKey::SameAsSong);
        assert_eq!(TrackKey::SameAsSong.effective(Some(d_major)), Some(d_major));
        assert_eq!(
            TrackKey::Own(KeyChoice::NoKey).effective(Some(d_major)),
            None
        );
        assert_eq!(
            TrackKey::Own(KeyChoice::Key(a_minor)).effective(Some(d_major)),
            Some(a_minor)
        );
        assert_eq!(TrackKey::SameAsSong.effective(None), None);
    }
}
