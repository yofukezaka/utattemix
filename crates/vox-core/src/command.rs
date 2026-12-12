//! ドキュメントを変更するコマンド。 適用すると新しい版のドキュメントができる。

use vox_analysis::AnalyzedNote;
use vox_model::{
    AnalysisHash, Document, FrameCount, FrameOffset, PAN_MAX, PAN_MIN, SourceHash, Track, TrackId,
    TrackRole, TrackTimebase, VOLUME_DB_MAX, VOLUME_DB_MIN,
};

use crate::analysis_result::merge_analysis;
use crate::registry::SourceRegistry;

/// ドキュメントを変更する操作の単位 (Undo/Redo の単位でもある)。
///
/// 範囲の外の有限の値は、範囲の端にして適用する。 有限でない値、ドキュメントにないトラック、
/// 登録簿にないソースは、ドキュメントを変えない (`apply_to` が `None` を返す)。
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// トラックを一覧の末尾に加える。 読み込みの完了で使う最初のコマンド。
    AddTrack {
        role: TrackRole,
        source: SourceHash,
        name: String,
    },
    RemoveTrack {
        track: TrackId,
    },
    /// 名前の変更。 空の文字列は受け付けない。
    SetName {
        track: TrackId,
        name: String,
    },
    /// 音量 (dB)。
    SetVolume {
        track: TrackId,
        db: f64,
    },
    /// パン (-1.0 = 左、1.0 = 右)。
    SetPan {
        track: TrackId,
        pan: f64,
    },
    /// フェードインの長さ (トラックのソースのサンプルレートでのサンプル数)。
    SetFadeIn {
        track: TrackId,
        samples: i64,
    },
    SetFadeOut {
        track: TrackId,
        samples: i64,
    },
    SetMute {
        track: TrackId,
        on: bool,
    },
    SetSolo {
        track: TrackId,
        on: bool,
    },
    SetVisible {
        track: TrackId,
        visible: bool,
    },
    /// 開始位置補正 (トラックのソースのサンプルレートでのサンプル数)。
    SetOffset {
        track: TrackId,
        samples: FrameOffset,
    },
    /// ボーカルの解析の結果を、トラックの解析結果に反映する。 `source` はジョブを始めたときのトラックのソース
    /// (今のトラックのソースと違えば拒む)。 `frames` はセッションに加えた解析のフレームの値のハッシュ。
    /// 音符は、今の解析結果の手で直した値を持つフレーズを残して合わせる (解析し直す)。
    ApplyAnalysis {
        track: TrackId,
        source: SourceHash,
        frames: AnalysisHash,
        notes: Vec<AnalyzedNote>,
    },
}

impl Command {
    /// 設定を変えるコマンドの対象のトラック。 トラックの追加と削除、解析の反映は `None` (トランザクションが受けない)。
    pub(crate) fn setting_target(&self) -> Option<TrackId> {
        match self {
            Command::AddTrack { .. }
            | Command::RemoveTrack { .. }
            | Command::ApplyAnalysis { .. } => None,
            Command::SetName { track, .. }
            | Command::SetVolume { track, .. }
            | Command::SetPan { track, .. }
            | Command::SetFadeIn { track, .. }
            | Command::SetFadeOut { track, .. }
            | Command::SetMute { track, .. }
            | Command::SetSolo { track, .. }
            | Command::SetVisible { track, .. }
            | Command::SetOffset { track, .. } => Some(*track),
        }
    }

    /// `doc` にコマンドを適用した新しい版を返す。 `doc` は変わらない。
    /// ドキュメントが変わらない場合 (拒んだ場合と、同じ値の設定) は `None`。
    pub fn apply_to(&self, doc: &Document, registry: &SourceRegistry) -> Option<Document> {
        match self {
            Command::AddTrack { role, source, name } => {
                if name.is_empty() || registry.get(source).is_none() {
                    return None;
                }
                Some(doc.with_track_added(*role, *source, name.clone()))
            }
            Command::RemoveTrack { track } => doc.with_track_removed(*track),
            Command::SetName { track, name } => {
                if name.is_empty() {
                    return None;
                }
                change(doc, *track, |t| t.name = name.clone())
            }
            Command::SetVolume { track, db } => {
                if !db.is_finite() {
                    return None;
                }
                let db = normalize_zero(db.clamp(VOLUME_DB_MIN, VOLUME_DB_MAX));
                change(doc, *track, |t| t.volume_db = db)
            }
            Command::SetPan { track, pan } => {
                if !pan.is_finite() {
                    return None;
                }
                let pan = normalize_zero(pan.clamp(PAN_MIN, PAN_MAX));
                change(doc, *track, |t| t.pan = pan)
            }
            Command::SetFadeIn { track, samples } => {
                let frames = track_frames(doc, registry, *track)?;
                let samples = clamp_fade(*samples, frames);
                change(doc, *track, |t| t.fade_in = samples)
            }
            Command::SetFadeOut { track, samples } => {
                let frames = track_frames(doc, registry, *track)?;
                let samples = clamp_fade(*samples, frames);
                change(doc, *track, |t| t.fade_out = samples)
            }
            Command::SetMute { track, on } => change(doc, *track, |t| t.mute = *on),
            Command::SetSolo { track, on } => change(doc, *track, |t| t.solo = *on),
            Command::SetVisible { track, visible } => change(doc, *track, |t| t.visible = *visible),
            Command::SetOffset { track, samples } => {
                let limit = offset_limit(doc, registry, *track)?;
                let samples = (*samples).clamp(FrameOffset(-limit.0), limit);
                change(doc, *track, |t| {
                    // 音符の出力時刻は、切り詰めた後の開始位置補正の変化量だけずらす
                    let delta = FrameOffset(samples.0.saturating_sub(t.offset.0));
                    t.offset = samples;
                    if delta != FrameOffset(0) {
                        t.analysis = t.analysis.as_ref().map(|analysis| analysis.shifted(delta));
                    }
                })
            }
            Command::ApplyAnalysis {
                track,
                source,
                frames,
                notes,
            } => {
                let target = doc.tracks().iter().find(|t| t.id == *track)?;
                if target.source != *source {
                    return None;
                }
                let sample_rate = registry.get(source)?.sample_rate;
                let timebase = TrackTimebase::new(sample_rate, target.offset);
                let merged = merge_analysis(target.analysis.as_ref(), notes, *frames, timebase);
                doc.with_track_analysis(*track, Some(merged))
            }
        }
    }
}

/// `-0.0` を `0.0` にする (0.0 と同じ値として扱う)。
fn normalize_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

/// 識別子 `id` のトラックに `edit` を施した新しい版を返す。 トラックがない、または変わらなければ `None`。
fn change(doc: &Document, id: TrackId, edit: impl FnOnce(&mut Track)) -> Option<Document> {
    let old = doc.tracks().iter().find(|track| track.id == id)?;
    let mut new = (**old).clone();
    edit(&mut new);
    if new == **old {
        return None;
    }
    doc.with_track_replaced(new)
}

/// トラックのソースのフレーム数。 トラックがない、またはソースが登録簿になければ `None`。
fn track_frames(doc: &Document, registry: &SourceRegistry, id: TrackId) -> Option<FrameCount> {
    let track = doc.tracks().iter().find(|track| track.id == id)?;
    registry.get(&track.source).map(|source| source.frames)
}

/// トラックの開始位置補正の上限 (サンプル数)。 トラックがない、またはソースが登録簿になければ `None`。
fn offset_limit(doc: &Document, registry: &SourceRegistry, id: TrackId) -> Option<FrameOffset> {
    let track = doc.tracks().iter().find(|track| track.id == id)?;
    let source = registry.get(&track.source)?;
    Some(FrameOffset::limit(source.sample_rate))
}

/// フェードの長さを 0 以上 `frames` 以下にする。
fn clamp_fade(samples: i64, frames: FrameCount) -> FrameCount {
    FrameCount(u64::try_from(samples).map_or(0, |samples| samples.min(frames.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestRegistry, example_analysis, registry_with};

    fn hash(byte: u8) -> SourceHash {
        SourceHash([byte; 32])
    }

    const T1: TrackId = TrackId(1);

    /// ハッシュ 1 のソース (`rate` Hz、`frames` フレーム) を持つトラック 1 つ (識別子 1) の登録簿とドキュメント。
    fn setup(label: &str, rate: u32, frames: u64) -> (TestRegistry, Document) {
        let reg = registry_with(label, &[(1, rate, frames)]);
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, hash(1), "a".to_string());
        (reg, doc)
    }

    /// 適用した結果 (`None` ならアサーションで落とす)。
    fn applied(command: &Command, doc: &Document, reg: &TestRegistry) -> Document {
        let result = command.apply_to(doc, &reg.registry);
        assert!(result.is_some(), "{command:?} はドキュメントを変える");
        result.unwrap()
    }

    fn only_track(doc: &Document) -> Track {
        assert_eq!(doc.tracks().len(), 1);
        (*doc.tracks()[0]).clone()
    }

    fn volume_after(db: f64) -> f64 {
        let (reg, doc) = setup("volume", 48000, 10);
        let command = Command::SetVolume { track: T1, db };
        only_track(&applied(&command, &doc, &reg)).volume_db
    }

    fn pan_after(pan: f64) -> f64 {
        let (reg, doc) = setup("pan", 48000, 10);
        let command = Command::SetPan { track: T1, pan };
        only_track(&applied(&command, &doc, &reg)).pan
    }

    // ---- AddTrack ----

    #[test]
    fn add_track_appends_a_track_with_the_next_id_and_leaves_the_old_version_unchanged() {
        let reg = registry_with("add1", &[(7, 48000, 10)]);
        let old = Document::new();
        let command = Command::AddTrack {
            role: TrackRole::CoverVocal,
            source: hash(7),
            name: "song".to_string(),
        };
        let new = applied(&command, &old, &reg);
        assert_eq!(new.tracks().len(), 1);
        assert_eq!(new.tracks()[0].id, TrackId(1));
        assert_eq!(new.tracks()[0].role, TrackRole::CoverVocal);
        assert_eq!(new.tracks()[0].source, hash(7));
        assert_eq!(new.tracks()[0].name, "song");
        assert_eq!(new.next_track_id(), TrackId(2));
        assert!(old.tracks().is_empty());
        assert_eq!(old.next_track_id(), TrackId(1));
    }

    #[test]
    fn add_track_twice_appends_in_order() {
        let reg = registry_with("add2", &[(1, 48000, 10)]);
        let first = Command::AddTrack {
            role: TrackRole::Karaoke,
            source: hash(1),
            name: "a".to_string(),
        };
        let second = Command::AddTrack {
            role: TrackRole::OriginalMix,
            source: hash(1),
            name: "b".to_string(),
        };
        let doc = applied(&second, &applied(&first, &Document::new(), &reg), &reg);
        let names: Vec<&str> = doc.tracks().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(doc.tracks()[1].id, TrackId(2));
    }

    #[test]
    fn h13_c_add_track_with_an_unregistered_hash_is_none() {
        let (reg, doc) = setup("h13c", 48000, 10);
        let command = Command::AddTrack {
            role: TrackRole::Karaoke,
            source: SourceHash([0; 32]),
            name: "ghost".to_string(),
        };
        assert_eq!(command.apply_to(&doc, &reg.registry), None);
        assert_eq!(doc.tracks().len(), 1);
    }

    #[test]
    fn add_track_with_an_empty_name_is_none() {
        let reg = registry_with("addempty", &[(1, 48000, 10)]);
        let command = Command::AddTrack {
            role: TrackRole::Karaoke,
            source: hash(1),
            name: String::new(),
        };
        assert_eq!(command.apply_to(&Document::new(), &reg.registry), None);
    }

    // ---- RemoveTrack ----

    #[test]
    fn remove_track_drops_the_track() {
        let (reg, doc) = setup("remove", 48000, 10);
        let new = applied(&Command::RemoveTrack { track: T1 }, &doc, &reg);
        assert!(new.tracks().is_empty());
        assert_eq!(doc.tracks().len(), 1);
    }

    #[test]
    fn h13_b_remove_track_with_an_unknown_id_is_none() {
        let (reg, doc) = setup("h13b", 48000, 10);
        let command = Command::RemoveTrack { track: TrackId(2) };
        assert_eq!(command.apply_to(&doc, &reg.registry), None);
    }

    // ---- 範囲 (G2、G4、H17) ----

    #[test]
    fn g2_volume_outside_the_range_is_clamped_to_the_nearest_end() {
        assert_eq!(volume_after(-60.5), -60.0);
        assert_eq!(volume_after(6.5), 6.0);
        // 範囲の端と、その内側は変えない
        assert_eq!(volume_after(-60.0), -60.0);
        assert_eq!(volume_after(6.0), 6.0);
        assert_eq!(volume_after(-59.9), -59.9);
        assert_eq!(volume_after(5.9), 5.9);
    }

    #[test]
    fn g4_pan_outside_the_range_is_clamped_to_the_nearest_end() {
        assert_eq!(pan_after(1.5), 1.0);
        assert_eq!(pan_after(-1.5), -1.0);
        assert_eq!(pan_after(1.0), 1.0);
        assert_eq!(pan_after(-1.0), -1.0);
        assert_eq!(pan_after(0.99), 0.99);
        assert_eq!(pan_after(-0.99), -0.99);
    }

    fn fade_in_after(samples: i64) -> u64 {
        let (reg, doc) = setup("fade", 48000, 10);
        let command = Command::SetFadeIn { track: T1, samples };
        // 変わらない値 (0) を設定しても `None` にならないよう、先に 5 にしておく
        let base = applied(
            &Command::SetFadeIn {
                track: T1,
                samples: 5,
            },
            &doc,
            &reg,
        );
        only_track(&applied(&command, &base, &reg)).fade_in.0
    }

    #[test]
    fn h17_fade_in_is_clamped_between_zero_and_the_track_frames() {
        assert_eq!(fade_in_after(10), 10); // (a) 上限ちょうど
        assert_eq!(fade_in_after(11), 10); // (b) 上限にする
        assert_eq!(fade_in_after(0), 0); // (c)
        assert_eq!(fade_in_after(-1), 0); // (d) 下限にする
        assert_eq!(fade_in_after(9), 9);
        assert_eq!(fade_in_after(1), 1);
        assert_eq!(fade_in_after(i64::MAX), 10);
        assert_eq!(fade_in_after(i64::MIN), 0);
    }

    #[test]
    fn fade_out_is_clamped_between_zero_and_the_track_frames() {
        let (reg, doc) = setup("fadeout", 48000, 10);
        let base = applied(
            &Command::SetFadeOut {
                track: T1,
                samples: 5,
            },
            &doc,
            &reg,
        );
        let after = |samples: i64| {
            let command = Command::SetFadeOut { track: T1, samples };
            only_track(&applied(&command, &base, &reg)).fade_out.0
        };
        assert_eq!(after(10), 10);
        assert_eq!(after(11), 10);
        assert_eq!(after(0), 0);
        assert_eq!(after(-1), 0);
    }

    fn offset_after(rate: u32, samples: i64) -> i64 {
        let (reg, doc) = setup("offset", rate, 10);
        let command = Command::SetOffset {
            track: T1,
            samples: FrameOffset(samples),
        };
        only_track(&applied(&command, &doc, &reg)).offset.0
    }

    #[test]
    fn h17_offset_is_clamped_to_plus_minus_3600_seconds_of_samples() {
        assert_eq!(offset_after(48000, 172_800_000), 172_800_000); // (e) 上限ちょうど
        assert_eq!(offset_after(48000, 172_800_001), 172_800_000); // (f)
        assert_eq!(offset_after(48000, -172_800_000), -172_800_000); // (g) 下限ちょうど
        assert_eq!(offset_after(48000, -172_800_001), -172_800_000); // (h)
        assert_eq!(offset_after(48000, 441), 441);
        assert_eq!(offset_after(48000, -441), -441);
        // 上限はソースのサンプルレートで決まる
        assert_eq!(offset_after(44100, i64::MAX), 158_760_000);
        assert_eq!(offset_after(44100, i64::MIN), -158_760_000);
    }

    #[test]
    fn fade_and_offset_of_a_track_whose_source_is_not_registered_are_none() {
        // トラックのソース (ハッシュ 1) が登録簿にない
        let reg = registry_with("noreg", &[(2, 48000, 10)]);
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, hash(1), "a".to_string());
        for command in [
            Command::SetFadeIn {
                track: T1,
                samples: 3,
            },
            Command::SetFadeOut {
                track: T1,
                samples: 3,
            },
            Command::SetOffset {
                track: T1,
                samples: FrameOffset(3),
            },
        ] {
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{command:?}");
        }
    }

    // ---- 拒む値 (H11、H13) ----

    #[test]
    fn h11_non_finite_volume_and_pan_are_none() {
        let (reg, doc) = setup("h11", 48000, 10);
        for db in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let command = Command::SetVolume { track: T1, db };
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{db}");
        }
        for pan in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let command = Command::SetPan { track: T1, pan };
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{pan}");
        }
    }

    #[test]
    fn empty_name_is_none_and_non_empty_name_is_applied() {
        let (reg, doc) = setup("name", 48000, 10);
        let empty = Command::SetName {
            track: T1,
            name: String::new(),
        };
        assert_eq!(empty.apply_to(&doc, &reg.registry), None);
        let one = Command::SetName {
            track: T1,
            name: "b".to_string(),
        };
        assert_eq!(only_track(&applied(&one, &doc, &reg)).name, "b");
    }

    #[test]
    fn h13_a_every_setting_command_for_an_unknown_track_is_none() {
        let (reg, doc) = setup("h13a", 48000, 10);
        let ghost = TrackId(2);
        let commands = [
            Command::SetName {
                track: ghost,
                name: "x".to_string(),
            },
            Command::SetVolume {
                track: ghost,
                db: -6.0,
            },
            Command::SetPan {
                track: ghost,
                pan: 0.5,
            },
            Command::SetFadeIn {
                track: ghost,
                samples: 3,
            },
            Command::SetFadeOut {
                track: ghost,
                samples: 3,
            },
            Command::SetMute {
                track: ghost,
                on: true,
            },
            Command::SetSolo {
                track: ghost,
                on: true,
            },
            Command::SetVisible {
                track: ghost,
                visible: false,
            },
            Command::SetOffset {
                track: ghost,
                samples: FrameOffset(441),
            },
        ];
        for command in commands {
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{command:?}");
        }
        // 識別子 1 のトラックは既定のまま
        let track = only_track(&doc);
        assert_eq!(track.volume_db, 0.0);
        assert_eq!(track.offset, FrameOffset(0));
    }

    // ---- 同じ値は変えない / 各設定の適用 ----

    #[test]
    fn setting_the_current_value_is_none_for_every_setting() {
        let (reg, doc) = setup("same", 48000, 10);
        let commands = [
            Command::SetName {
                track: T1,
                name: "a".to_string(),
            },
            Command::SetVolume { track: T1, db: 0.0 },
            Command::SetPan {
                track: T1,
                pan: 0.0,
            },
            Command::SetFadeIn {
                track: T1,
                samples: 0,
            },
            Command::SetFadeOut {
                track: T1,
                samples: 0,
            },
            Command::SetMute {
                track: T1,
                on: false,
            },
            Command::SetSolo {
                track: T1,
                on: false,
            },
            Command::SetVisible {
                track: T1,
                visible: true,
            },
            Command::SetOffset {
                track: T1,
                samples: FrameOffset(0),
            },
        ];
        for command in commands {
            assert_eq!(command.apply_to(&doc, &reg.registry), None, "{command:?}");
        }
    }

    #[test]
    fn a_value_clamped_to_the_current_value_is_none() {
        // 音量が上限の 6.0 のとき、6.5 は 6.0 に切り詰められて変わらない
        let (reg, doc) = setup("clampsame", 48000, 10);
        let at_max = applied(&Command::SetVolume { track: T1, db: 6.0 }, &doc, &reg);
        let over = Command::SetVolume { track: T1, db: 6.5 };
        assert_eq!(over.apply_to(&at_max, &reg.registry), None);
    }

    #[test]
    fn each_setting_command_changes_only_its_setting() {
        let (reg, doc) = setup("each", 48000, 10);
        let base = only_track(&doc);
        let cases: [(Command, Track); 9] = [
            (
                Command::SetName {
                    track: T1,
                    name: "b".to_string(),
                },
                Track {
                    name: "b".to_string(),
                    ..base.clone()
                },
            ),
            (
                Command::SetVolume {
                    track: T1,
                    db: -6.0,
                },
                Track {
                    volume_db: -6.0,
                    ..base.clone()
                },
            ),
            (
                Command::SetPan {
                    track: T1,
                    pan: 0.5,
                },
                Track {
                    pan: 0.5,
                    ..base.clone()
                },
            ),
            (
                Command::SetFadeIn {
                    track: T1,
                    samples: 4,
                },
                Track {
                    fade_in: FrameCount(4),
                    ..base.clone()
                },
            ),
            (
                Command::SetFadeOut {
                    track: T1,
                    samples: 4,
                },
                Track {
                    fade_out: FrameCount(4),
                    ..base.clone()
                },
            ),
            (
                Command::SetMute {
                    track: T1,
                    on: true,
                },
                Track {
                    mute: true,
                    ..base.clone()
                },
            ),
            (
                Command::SetSolo {
                    track: T1,
                    on: true,
                },
                Track {
                    solo: true,
                    ..base.clone()
                },
            ),
            (
                Command::SetVisible {
                    track: T1,
                    visible: false,
                },
                Track {
                    visible: false,
                    ..base.clone()
                },
            ),
            (
                Command::SetOffset {
                    track: T1,
                    samples: FrameOffset(441),
                },
                Track {
                    offset: FrameOffset(441),
                    ..base.clone()
                },
            ),
        ];
        for (command, expected) in cases {
            let new = applied(&command, &doc, &reg);
            assert_eq!(only_track(&new), expected, "{command:?}");
            assert_eq!(new.next_track_id(), doc.next_track_id());
        }
    }

    #[test]
    fn a_setting_command_keeps_the_other_tracks_shared_and_the_old_version_unchanged() {
        let reg = registry_with("share", &[(1, 48000, 10)]);
        let doc = Document::new()
            .with_track_added(TrackRole::Karaoke, hash(1), "a".to_string())
            .with_track_added(TrackRole::CoverVocal, hash(1), "b".to_string());
        let command = Command::SetMute {
            track: TrackId(2),
            on: true,
        };
        let new = applied(&command, &doc, &reg);
        assert!(std::sync::Arc::ptr_eq(&doc.tracks()[0], &new.tracks()[0]));
        assert!(new.tracks()[1].mute);
        assert!(!doc.tracks()[1].mute);
    }

    // ---- -0.0 (H15 (o) のコマンドの部分) ----

    #[test]
    fn h15_o_negative_zero_is_the_same_as_zero_for_volume_and_pan() {
        let (reg, doc) = setup("h15o", 48000, 10);
        let volume = Command::SetVolume {
            track: T1,
            db: -0.0,
        };
        assert_eq!(volume.apply_to(&doc, &reg.registry), None);
        let pan = Command::SetPan {
            track: T1,
            pan: -0.0,
        };
        assert_eq!(pan.apply_to(&doc, &reg.registry), None);
    }

    #[test]
    fn negative_zero_is_stored_as_positive_zero() {
        let (reg, doc) = setup("negzero", 48000, 10);
        let louder = applied(
            &Command::SetVolume {
                track: T1,
                db: -6.0,
            },
            &doc,
            &reg,
        );
        let panned = applied(
            &Command::SetPan {
                track: T1,
                pan: 0.5,
            },
            &louder,
            &reg,
        );
        let volume = Command::SetVolume {
            track: T1,
            db: -0.0,
        };
        let pan = Command::SetPan {
            track: T1,
            pan: -0.0,
        };
        let after = applied(&pan, &applied(&volume, &panned, &reg), &reg);
        let track = only_track(&after);
        assert_eq!(track.volume_db.to_bits(), 0x0000_0000_0000_0000);
        assert_eq!(track.pan.to_bits(), 0x0000_0000_0000_0000);
    }

    #[test]
    fn a_tiny_negative_value_is_kept_as_is() {
        // -0.0 だけを 0.0 にする。 -1e-300 は 0.0 にしない
        assert_eq!(volume_after(-1e-300), -1e-300);
    }

    // ---- SetOffset と音符 (f029 V10) ----

    /// 解析結果 (2 つの音符) を持つ、48000 Hz・48000 フレームのソースのトラック 1 つの登録簿とドキュメント。
    fn vocal_setup(label: &str) -> (TestRegistry, Document) {
        let (reg, doc) = setup(label, 48000, 48000);
        let with_analysis = doc.with_track_analysis(T1, Some(example_analysis()));
        assert!(with_analysis.is_some());
        (reg, with_analysis.unwrap())
    }

    /// `(音符 1 の timing.base.start、音符 2 の timing.base.start、音符 2 の timing.manual.start)`。
    fn note_starts(doc: &Document) -> (i64, i64, i64) {
        let track = only_track(doc);
        let analysis = track.analysis.as_ref();
        assert!(analysis.is_some());
        let phrases = &analysis.unwrap().phrases;
        assert_eq!(phrases.len(), 2);
        let first = &phrases[0].notes()[0];
        let second = &phrases[1].notes()[0];
        assert!(second.timing.manual.is_some());
        (
            first.timing.base.start.0,
            second.timing.base.start.0,
            second.timing.manual.unwrap().start.0,
        )
    }

    /// 音符の `src` (音符 1 の開始と終了、音符 2 の開始と終了)。
    fn note_sources(doc: &Document) -> [u64; 4] {
        let track = only_track(doc);
        let analysis = track.analysis.as_ref();
        assert!(analysis.is_some());
        let phrases = &analysis.unwrap().phrases;
        let first = &phrases[0].notes()[0].src;
        let second = &phrases[1].notes()[0].src;
        [first.start.0, first.end.0, second.start.0, second.end.0]
    }

    fn set_offset(samples: i64) -> Command {
        Command::SetOffset {
            track: T1,
            samples: FrameOffset(samples),
        }
    }

    #[test]
    fn set_offset_shifts_every_note_by_the_offset_change() {
        let (reg, doc) = vocal_setup("shift");
        let later = applied(&set_offset(1000), &doc, &reg);
        assert_eq!(note_starts(&later), (5800, 15400, 15000));
        assert_eq!(note_sources(&later), [4800, 9600, 14400, 19200]);
        let earlier = applied(&set_offset(-500), &doc, &reg);
        assert_eq!(note_starts(&earlier), (4300, 13900, 13500));
        assert_eq!(note_sources(&earlier), [4800, 9600, 14400, 19200]);
    }

    #[test]
    fn set_offset_shifts_by_the_difference_from_the_current_offset() {
        let (reg, doc) = vocal_setup("shiftdiff");
        let at_1000 = applied(&set_offset(1000), &doc, &reg);
        // 1000 → 400 は -600 だけずれる
        let at_400 = applied(&set_offset(400), &at_1000, &reg);
        assert_eq!(note_starts(&at_400), (5200, 14800, 14400));
        // 400 → 0 で、音符は元の位置に戻る
        let at_0 = applied(&set_offset(0), &at_400, &reg);
        assert_eq!(note_starts(&at_0), (4800, 14400, 14000));
    }

    #[test]
    fn set_offset_beyond_the_limit_shifts_by_the_clamped_change_only() {
        let (reg, doc) = vocal_setup("shiftclamp");
        // 上限は 172_800_000。 0 から上限の外を指定すると、上限までの変化量だけずれる
        let over = applied(&set_offset(172_900_000), &doc, &reg);
        assert_eq!(only_track(&over).offset, FrameOffset(172_800_000));
        assert_eq!(note_starts(&over), (172_804_800, 172_814_400, 172_814_000));
        let under = applied(&set_offset(-172_900_000), &doc, &reg);
        assert_eq!(only_track(&under).offset, FrameOffset(-172_800_000));
        assert_eq!(
            note_starts(&under),
            (-172_795_200, -172_785_600, -172_786_000)
        );
        // 上限の手前から上限の外を指定すると、残りの 1000 だけずれる
        let near = applied(&set_offset(172_799_000), &doc, &reg);
        assert_eq!(note_starts(&near), (172_803_800, 172_813_400, 172_813_000));
        let clamped = applied(&set_offset(172_900_000), &near, &reg);
        assert_eq!(
            note_starts(&clamped),
            (172_804_800, 172_814_400, 172_814_000)
        );
    }

    // ---- ApplyAnalysis (f032) ----

    fn analyzed(start: u64, end: u64) -> AnalyzedNote {
        AnalyzedNote {
            src: vox_model::SourceRange {
                start: vox_model::SourceFrame(start),
                end: vox_model::SourceFrame(end),
            },
            center: vox_model::Cents(6000.0),
            confidence: 0.75,
            tags: std::collections::BTreeSet::new(),
        }
    }

    fn apply_analysis(track: TrackId, source: SourceHash, notes: Vec<AnalyzedNote>) -> Command {
        Command::ApplyAnalysis {
            track,
            source,
            frames: AnalysisHash([0xcd; 32]),
            notes,
        }
    }

    /// 全フレーズの音符の識別子。
    fn note_ids(doc: &Document) -> Vec<u64> {
        let track = only_track(doc);
        let analysis = track.analysis.as_ref();
        assert!(analysis.is_some());
        analysis
            .unwrap()
            .phrases
            .iter()
            .flat_map(|phrase| phrase.notes().iter().map(|note| note.id.0))
            .collect()
    }

    #[test]
    fn apply_analysis_rejects_a_missing_track_or_a_different_source() {
        let (reg, doc) = setup("applyreject", 48000, 48000);
        let notes = vec![analyzed(0, 4800)];
        // ドキュメントにないトラック
        let ghost = apply_analysis(TrackId(2), hash(1), notes.clone());
        assert_eq!(ghost.apply_to(&doc, &reg.registry), None);
        // トラックのソース (ハッシュ 1) と違うソース
        let other = apply_analysis(T1, hash(2), notes.clone());
        assert_eq!(other.apply_to(&doc, &reg.registry), None);
        // 一致すれば、解析結果を置く
        let ok = apply_analysis(T1, hash(1), notes);
        let new = applied(&ok, &doc, &reg);
        assert_eq!(note_ids(&new), [1]);
        assert_eq!(
            only_track(&new).analysis.unwrap().frames,
            AnalysisHash([0xcd; 32])
        );
        assert!(only_track(&doc).analysis.is_none());
    }

    #[test]
    fn apply_analysis_to_a_source_missing_from_the_registry_is_none() {
        // トラックのソース (ハッシュ 1) が登録簿にない
        let reg = registry_with("applynoreg", &[(2, 48000, 48000)]);
        let doc = Document::new().with_track_added(TrackRole::CoverVocal, hash(1), "a".to_string());
        let command = apply_analysis(T1, hash(1), vec![analyzed(0, 4800)]);
        assert_eq!(command.apply_to(&doc, &reg.registry), None);
    }

    #[test]
    fn apply_analysis_merges_against_the_current_version() {
        // vocal_setup の解析結果: 音符 1 (4800..9600、手で直していない)、音符 2 (14400..19200、手で直した)
        let (reg, doc) = vocal_setup("applymerge");
        let command = apply_analysis(
            T1,
            hash(1),
            vec![analyzed(5000, 9000), analyzed(15000, 16000)],
        );
        let new = applied(&command, &doc, &reg);
        let old_phrases = only_track(&doc).analysis.unwrap().phrases;
        let new_phrases = only_track(&new).analysis.unwrap().phrases;
        // 音符 2 のフレーズは同じ Arc で残り、重なる新しい音符 (15000..16000) は捨てる
        assert_eq!(new_phrases.len(), 2);
        assert!(std::sync::Arc::ptr_eq(&new_phrases[1], &old_phrases[1]));
        assert_eq!(note_ids(&new), [3, 2]);

        // 手で直していない版では、同じコマンドで何も残らない
        let mut plain_note2 = old_phrases[1].notes()[0].clone();
        plain_note2.center.manual = None;
        plain_note2.timing.manual = None;
        let plain = vox_model::Phrase::new(vec![plain_note2]);
        assert!(plain.is_some());
        let mut analysis = only_track(&doc).analysis.unwrap();
        analysis.phrases[1] = std::sync::Arc::new(plain.unwrap());
        let plain_doc = doc.with_track_analysis(T1, Some(analysis));
        assert!(plain_doc.is_some());
        let replaced = applied(&command, &plain_doc.unwrap(), &reg);
        let replaced_phrases = only_track(&replaced).analysis.unwrap().phrases;
        assert_eq!(replaced_phrases.len(), 2);
        assert!(
            replaced_phrases
                .iter()
                .all(|phrase| !std::sync::Arc::ptr_eq(phrase, &old_phrases[1]))
        );
        assert_eq!(note_ids(&replaced), [3, 4]);
    }

    #[test]
    fn set_volume_does_not_touch_notes() {
        let (reg, doc) = vocal_setup("shiftvolume");
        let louder = applied(
            &Command::SetVolume {
                track: T1,
                db: -6.0,
            },
            &doc,
            &reg,
        );
        let before = only_track(&doc).analysis.unwrap();
        let after = only_track(&louder).analysis.unwrap();
        assert_eq!(before.phrases.len(), 2);
        for (old, new) in before.phrases.iter().zip(&after.phrases) {
            assert!(std::sync::Arc::ptr_eq(old, new));
        }
    }
}
