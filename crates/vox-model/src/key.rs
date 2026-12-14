//! 楽曲のキー (主音と長調・短調)。

/// 長調か短調か。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyMode {
    Major,
    Minor,
}

/// 楽曲のキー。 主音の番号 (0 = C 〜 11 = B) と長調・短調で表す。 主音の番号は 11 以下に限る。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MusicalKey {
    tonic: u8,
    mode: KeyMode,
}

/// 長調の主音の名前 (主音の番号の順)。
const MAJOR_NAMES: [&str; 12] = [
    "C major", "Db major", "D major", "Eb major", "E major", "F major", "F# major", "G major",
    "Ab major", "A major", "Bb major", "B major",
];

/// 短調の主音の名前 (主音の番号の順)。
const MINOR_NAMES: [&str; 12] = [
    "C minor", "C# minor", "D minor", "Eb minor", "E minor", "F minor", "F# minor", "G minor",
    "G# minor", "A minor", "Bb minor", "B minor",
];

impl MusicalKey {
    /// 24 種のキー。 長調を主音の番号の順 (`C major`〜`B major`)、続けて短調を主音の番号の順 (`C minor`〜`B minor`)。
    pub const ALL: [MusicalKey; 24] = {
        let mut keys = [MusicalKey {
            tonic: 0,
            mode: KeyMode::Major,
        }; 24];
        let mut index = 0;
        while index < 24 {
            keys[index] = MusicalKey {
                tonic: (index % 12) as u8,
                mode: if index < 12 {
                    KeyMode::Major
                } else {
                    KeyMode::Minor
                },
            };
            index += 1;
        }
        keys
    };

    /// `tonic` が 11 を超えるなら `None`。
    pub fn new(tonic: u8, mode: KeyMode) -> Option<MusicalKey> {
        (tonic <= 11).then_some(MusicalKey { tonic, mode })
    }

    pub fn tonic(self) -> u8 {
        self.tonic
    }

    pub fn mode(self) -> KeyMode {
        self.mode
    }

    /// 「主音の名前 + 半角の空白 + `major` か `minor`」。
    pub fn name(self) -> &'static str {
        match self.mode {
            KeyMode::Major => MAJOR_NAMES[self.tonic as usize],
            KeyMode::Minor => MINOR_NAMES[self.tonic as usize],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn musical_key_new_rejects_tonic_above_11() {
        assert!(MusicalKey::new(0, KeyMode::Major).is_some());
        assert!(MusicalKey::new(11, KeyMode::Minor).is_some());
        assert!(MusicalKey::new(12, KeyMode::Major).is_none());
        assert!(MusicalKey::new(255, KeyMode::Minor).is_none());
    }

    #[test]
    fn musical_key_accessors_return_the_given_values() {
        let key = MusicalKey::new(9, KeyMode::Minor);
        assert!(key.is_some());
        let key = key.unwrap();
        assert_eq!(key.tonic(), 9);
        assert_eq!(key.mode(), KeyMode::Minor);
    }

    #[test]
    fn musical_key_names_match_the_table() {
        let majors = [
            "C major", "Db major", "D major", "Eb major", "E major", "F major", "F# major",
            "G major", "Ab major", "A major", "Bb major", "B major",
        ];
        let minors = [
            "C minor", "C# minor", "D minor", "Eb minor", "E minor", "F minor", "F# minor",
            "G minor", "G# minor", "A minor", "Bb minor", "B minor",
        ];
        for tonic in 0..12u8 {
            let major = MusicalKey::new(tonic, KeyMode::Major);
            let minor = MusicalKey::new(tonic, KeyMode::Minor);
            assert!(major.is_some() && minor.is_some());
            assert_eq!(major.unwrap().name(), majors[tonic as usize]);
            assert_eq!(minor.unwrap().name(), minors[tonic as usize]);
        }
    }

    #[test]
    fn musical_key_all_is_majors_then_minors() {
        let first = MusicalKey::ALL[0];
        assert_eq!((first.tonic(), first.mode()), (0, KeyMode::Major));
        let b_major = MusicalKey::ALL[11];
        assert_eq!((b_major.tonic(), b_major.mode()), (11, KeyMode::Major));
        let c_minor = MusicalKey::ALL[12];
        assert_eq!((c_minor.tonic(), c_minor.mode()), (0, KeyMode::Minor));
        let last = MusicalKey::ALL[23];
        assert_eq!((last.tonic(), last.mode()), (11, KeyMode::Minor));
        assert_eq!(MusicalKey::ALL[0].name(), "C major");
        assert_eq!(MusicalKey::ALL[23].name(), "B minor");
        assert_eq!(
            MusicalKey::ALL.map(MusicalKey::name),
            [
                "C major", "Db major", "D major", "Eb major", "E major", "F major", "F# major",
                "G major", "Ab major", "A major", "Bb major", "B major", "C minor", "C# minor",
                "D minor", "Eb minor", "E minor", "F minor", "F# minor", "G minor", "G# minor",
                "A minor", "Bb minor", "B minor",
            ]
        );
        for (i, a) in MusicalKey::ALL.iter().enumerate() {
            for b in &MusicalKey::ALL[i + 1..] {
                assert_ne!(a, b, "24 個はすべて異なる");
            }
        }
    }
}
