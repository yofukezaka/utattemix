//! 原曲とのキーの差 (移調量)。

/// 移調量 (自分の歌 − お手本) の半音の数。 −24〜24。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransposeSemitones(i32);

impl TransposeSemitones {
    pub const MIN: i32 = -24;
    pub const MAX: i32 = 24;

    /// 範囲の外は `None`。
    pub fn new(semitones: i32) -> Option<Self> {
        (Self::MIN..=Self::MAX)
            .contains(&semitones)
            .then_some(Self(semitones))
    }

    pub fn get(self) -> i32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transpose_semitones_accepts_only_the_range() {
        let get = |semitones| TransposeSemitones::new(semitones).map(TransposeSemitones::get);
        assert_eq!(get(-25), None);
        assert_eq!(get(-24), Some(-24));
        assert_eq!(get(0), Some(0));
        assert_eq!(get(24), Some(24));
        assert_eq!(get(25), None);
    }
}
