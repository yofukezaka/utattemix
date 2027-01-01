//! 自分の音符とお手本の音符の対応 (`match_notes`) の時間を測るベンチマーク。 両方 3000 個。
//!
//! 手元で `cargo bench -p vox-analysis --bench note_matching` として実行する。 CI では実行しない
//! (ADR 0025)。 入力は測る範囲の外で 1 回だけ作る。

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use vox_analysis::{MatchRule, NoteToMatch, OwnNoteToMatch, match_notes};
use vox_model::{Cents, Seconds};

/// 片方の音符の数。
const NOTE_COUNT: usize = 3000;
/// お手本の音符の始まりの間隔と、音符の長さ (秒)。
const SPACING_SECONDS: f64 = 0.25;
const NOTE_SECONDS: f64 = 0.2;
/// 自分の音符の、始まりと高さのばらつきの片側の幅。
const START_JITTER_SECONDS: f64 = 0.06;
const PITCH_JITTER_CENTS: f64 = 30.0;

/// 決定的な擬似乱数 (SplitMix64)。 `[0, 1)` の値を返す。
struct Random(u64);

impl Random {
    fn next_unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 40) as f64 / 16_777_216.0
    }

    /// `[-reach, reach)` の値。
    fn around_zero(&mut self, reach: f64) -> f64 {
        (2.0 * self.next_unit() - 1.0) * reach
    }
}

fn note(start: f64, cents: f64) -> NoteToMatch {
    NoteToMatch {
        start: Seconds(start),
        end: Seconds(start + NOTE_SECONDS),
        center: Cents(cents),
    }
}

/// お手本は高さ 5500〜7000 の 100 セント刻み、自分はそれに始まりと高さのばらつきを足した列。
fn inputs() -> (Vec<OwnNoteToMatch>, Vec<Option<NoteToMatch>>) {
    let mut random = Random(501);
    let reference: Vec<NoteToMatch> = (0..NOTE_COUNT)
        .map(|i| {
            let cents = 5500.0 + 100.0 * (random.next_unit() * 16.0).floor();
            note(i as f64 * SPACING_SECONDS, cents)
        })
        .collect();
    let own = reference
        .iter()
        .map(|reference| OwnNoteToMatch {
            note: note(
                reference.start.0 + random.around_zero(START_JITTER_SECONDS),
                reference.center.0 + random.around_zero(PITCH_JITTER_CENTS),
            ),
            rule: MatchRule::Automatic,
        })
        .collect();
    (own, reference.into_iter().map(Some).collect())
}

fn bench_match_notes(criterion: &mut Criterion) {
    let (own, reference) = inputs();
    for (name, transpose) in [
        ("match_notes_3000_transpose_0", Some(0)),
        ("match_notes_3000_no_transpose", None),
    ] {
        criterion.bench_function(name, |bencher| {
            bencher.iter(|| match_notes(black_box(&own), black_box(&reference), transpose));
        });
    }

    // お手本の 10 個に 1 個を、使えない音符にする。
    let marked: Vec<Option<NoteToMatch>> = reference
        .iter()
        .enumerate()
        .map(|(index, &note)| note.filter(|_| index % 10 != 9))
        .collect();
    criterion.bench_function("match_notes_3000_unusable", |bencher| {
        bencher.iter(|| match_notes(black_box(&own), black_box(&marked), Some(0)));
    });
}

criterion_group!(benches, bench_match_notes);
criterion_main!(benches);
