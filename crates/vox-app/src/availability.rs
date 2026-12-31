//! 部品が押せるかどうかと、押せないときにホバーで出す理由 (feature doc f199 の `### 理由の決め方`)。
//!
//! 条件と理由を 1 つの値にまとめ、部品はこの値を受けて、押せないときだけ理由を出す。 定数は、`### 理由の表` の
//! 最初の表 (複数の部品が出す理由) の文である (最後の句点は f203 で外した)。

/// まだない機能の部品の理由。
pub const NOT_YET: &str = "今後のバージョンで使えるようになります";
pub const NO_VOCAL: &str = "歌ってみたボーカルを読み込むと使えます";
pub const NO_KARAOKE: &str = "カラオケ音源を読み込むと使えます";
/// 参照切れのトラックの理由。 トラック一覧の `参照切れ` の説明も同じ文。
pub const SOURCE_MISSING: &str = "音源が見つからないか、読み込めません。 トラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください";
pub const KARAOKE_SOURCE_MISSING: &str = "カラオケ音源が見つからないか、読み込めません。 そのトラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください";
pub const ANALYZING: &str = "音符に分け終わると使えます";
pub const NOT_ANALYZED: &str = "「解析」→「音符を解析し直す」で音符に分けると使えます";
pub const NO_NOTES: &str = "このトラックには音符がありません";
pub const NO_SELECTION: &str = "音符を選ぶと使えます";
/// 補正の強さとタイミングの強さが、両方とも `しない` のときの理由。
pub const BOTH_STRENGTHS_OFF: &str = "補正の強さかタイミングの強さを選ぶと使えます";
pub const SAVING: &str = "保存が終わると使えます";
pub const OPENING: &str = "プロジェクトを開き終わると使えます";
pub const NO_ORIGINAL: &str = "オリジナル音源を読み込むと使えます";
pub const SEPARATING: &str = "ボーカルの分離が終わると使えます";
pub const NO_SEPARATED_VOCAL: &str = "ボーカルを分離すると使えます";
pub const NO_ORIGINAL_OR_VOCAL: &str = "オリジナル音源かオリジナルボーカルを読み込むと使えます";
pub const NO_ORIGINAL_VOCAL: &str = "オリジナルボーカルを読み込むと使えます";
/// 分離で作った音源が参照切れで、作り直せるときの説明。
pub const SEPARATED_SOURCE_MISSING: &str = "分離した音声が見つからないか、読み込めません。 「解析」→「ボーカルを分離し直す」で作り直してください";
pub const ANALYSIS_NOT_LOADED: &str = "このトラックの解析の結果を読み込めていません。 「解析」→「音符を解析し直す」でやり直してください";

/// 押せるかどうかと、押せないときにホバーで出す理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Availability {
    enabled: bool,
    reason: Option<&'static str>,
}

impl Availability {
    /// 押せる。
    pub const ENABLED: Self = Self {
        enabled: true,
        reason: None,
    };

    /// 押せないなら `reason` を呼んで理由を決める。 押せるなら呼ばない。
    pub fn when(enabled: bool, reason: impl FnOnce() -> Option<&'static str>) -> Self {
        Self {
            enabled,
            reason: if enabled { None } else { reason() },
        }
    }

    /// いつも押せない。
    pub const fn disabled(reason: &'static str) -> Self {
        Self {
            enabled: false,
            reason: Some(reason),
        }
    }

    /// 理由を出さない条件を重ねる。 `allowed` が偽なら押せない。 すでにある理由は残す。
    pub fn and_quiet(self, allowed: bool) -> Self {
        Self {
            enabled: self.enabled && allowed,
            reason: self.reason,
        }
    }

    pub fn enabled(self) -> bool {
        self.enabled
    }

    /// 押せないときに出す理由。 押せるときと、理由を出さないときは `None`。
    pub fn reason(self) -> Option<&'static str> {
        self.reason
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_enabled_does_not_ask_for_the_reason() {
        let mut asked = false;
        let availability = Availability::when(true, || {
            asked = true;
            Some("reason")
        });
        assert!(!asked, "押せるときは理由を調べない");
        assert!(availability.enabled());
        assert_eq!(availability.reason(), None);
    }

    #[test]
    fn when_disabled_keeps_the_reason_or_none() {
        let with_reason = Availability::when(false, || Some("reason"));
        assert!(!with_reason.enabled());
        assert_eq!(with_reason.reason(), Some("reason"));
        let without = Availability::when(false, || None);
        assert!(!without.enabled());
        assert_eq!(without.reason(), None);
    }

    #[test]
    fn enabled_and_disabled_constructors() {
        assert!(Availability::ENABLED.enabled());
        assert_eq!(Availability::ENABLED.reason(), None);
        let disabled = Availability::disabled("reason");
        assert!(!disabled.enabled());
        assert_eq!(disabled.reason(), Some("reason"));
    }

    #[test]
    fn and_quiet_disables_without_a_sentence_and_keeps_the_reason() {
        let quiet = Availability::ENABLED.and_quiet(false);
        assert!(!quiet.enabled());
        assert_eq!(quiet.reason(), None);
        let kept = Availability::disabled("reason").and_quiet(false);
        assert!(!kept.enabled());
        assert_eq!(kept.reason(), Some("reason"));
        assert!(Availability::ENABLED.and_quiet(true).enabled());
        let still = Availability::disabled("reason").and_quiet(true);
        assert!(!still.enabled());
        assert_eq!(still.reason(), Some("reason"));
    }

    #[test]
    fn the_shared_reasons_are_the_sentences_of_the_feature_doc() {
        for (actual, expected) in [
            (NOT_YET, "今後のバージョンで使えるようになります"),
            (NO_VOCAL, "歌ってみたボーカルを読み込むと使えます"),
            (NO_KARAOKE, "カラオケ音源を読み込むと使えます"),
            (NO_ORIGINAL, "オリジナル音源を読み込むと使えます"),
            (SEPARATING, "ボーカルの分離が終わると使えます"),
            (NO_SEPARATED_VOCAL, "ボーカルを分離すると使えます"),
            (
                NO_ORIGINAL_OR_VOCAL,
                "オリジナル音源かオリジナルボーカルを読み込むと使えます",
            ),
            (NO_ORIGINAL_VOCAL, "オリジナルボーカルを読み込むと使えます"),
            (
                SEPARATED_SOURCE_MISSING,
                "分離した音声が見つからないか、読み込めません。 「解析」→「ボーカルを分離し直す」で作り直してください",
            ),
            (
                SOURCE_MISSING,
                "音源が見つからないか、読み込めません。 トラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください",
            ),
            (
                KARAOKE_SOURCE_MISSING,
                "カラオケ音源が見つからないか、読み込めません。 そのトラックを選んで「詳細」の「再リンク」で元のファイルを選び直してください",
            ),
            (ANALYZING, "音符に分け終わると使えます"),
            (
                NOT_ANALYZED,
                "「解析」→「音符を解析し直す」で音符に分けると使えます",
            ),
            (NO_NOTES, "このトラックには音符がありません"),
            (NO_SELECTION, "音符を選ぶと使えます"),
            (SAVING, "保存が終わると使えます"),
            (OPENING, "プロジェクトを開き終わると使えます"),
            (
                ANALYSIS_NOT_LOADED,
                "このトラックの解析の結果を読み込めていません。 「解析」→「音符を解析し直す」でやり直してください",
            ),
        ] {
            assert_eq!(actual, expected);
        }
    }
}
