//! タイミングの補正の試聴のコマンド `listen_timing_correction` (f140): 合成した伴奏と歌の WAV (一時フォルダ) を
//! `run` に渡し、書いたファイルと出力の文を確かめる。

use std::fs;
use std::path::{Path, PathBuf};

use vox_core::dev::listen_timing_correction::run;
use vox_testkit::{AccompanimentSpec, SynthNote, TempDir, accompaniment, note_sequence, wav_f32};

/// 歌とカラオケのレート。
const RATE: u32 = 16_000;

/// `count` 個の 0.25 秒の音符を 0.5 秒おきに並べた歌声。 16 分の線 (120 BPM で 125 ms ごと) から 50 ms 外れる
/// (偶数番目は後ろ、奇数番目は前)。
fn vocal_signal(sample_rate: u32, count: u32) -> Vec<f32> {
    let notes: Vec<SynthNote> = (0..count)
        .map(|index| {
            let offset = if index % 2 == 0 { 0.175 } else { 0.075 };
            let start = offset + f64::from(index) * 0.5;
            SynthNote {
                start,
                end: start + 0.25,
                cents: if index % 2 == 0 { 6000.0 } else { 6400.0 },
            }
        })
        .collect();
    note_sequence(sample_rate, f64::from(count) * 0.5 + 0.5, &notes)
}

/// 120 BPM の伴奏のモノラルの PCM。
fn karaoke_signal(sample_rate: u32) -> Vec<f32> {
    accompaniment(&AccompanimentSpec::new(sample_rate, 13.0, 120.0)).pcm
}

/// 一時フォルダの疑似のリポジトリ (`repo`: `.git` フォルダを持つ) と、その外の入力と出力の置き場所 (`outside`)。
struct Fixture {
    _root: TempDir,
    repo: PathBuf,
    outside: PathBuf,
    karaoke: PathBuf,
    vocal: PathBuf,
}

impl Fixture {
    fn new(label: &str, karaoke: (u16, u32, &[f32]), vocal: (u16, u32, &[f32])) -> Self {
        let root = TempDir::new(label);
        let repo = root.path().join("repo");
        let outside = root.path().join("outside");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let write = |name: &str, (channels, rate, samples): (u16, u32, &[f32])| {
            let path = outside.join(name);
            fs::write(&path, wav_f32(channels, rate, samples)).unwrap();
            path
        };
        let karaoke = write("secret-karaoke.wav", karaoke);
        let vocal = write("secret-vocal.wav", vocal);
        Self {
            _root: root,
            repo,
            outside,
            karaoke,
            vocal,
        }
    }

    /// 8 個の音符の歌と、伴奏。 どちらもモノラルで `RATE`。
    fn mono(label: &str) -> Self {
        Self::new(
            label,
            (1, RATE, &karaoke_signal(RATE)),
            (1, RATE, &vocal_signal(RATE, 8)),
        )
    }

    fn outputs(&self, name: &str) -> (PathBuf, PathBuf) {
        (
            self.outside.join(format!("secret-{name}-1.wav")),
            self.outside.join(format!("secret-{name}-2.wav")),
        )
    }

    fn run_paths(
        &self,
        timing: [&str; 2],
        one: &Path,
        two: &Path,
        options: &[&str],
    ) -> Result<String, String> {
        let text = |path: &Path| path.display().to_string();
        let mut args = vec![
            text(&self.karaoke),
            text(&self.vocal),
            timing[0].to_string(),
            timing[1].to_string(),
            text(one),
            text(two),
        ];
        args.extend(options.iter().map(|option| (*option).to_string()));
        run(&args, &self.repo)
    }

    /// 出力の名前 `name` で実行して、成功した文と 2 つの出力を返す。
    fn written(&self, name: &str, timing: [&str; 2], options: &[&str]) -> (String, Wav, Wav) {
        let (one, two) = self.outputs(name);
        let result = self.run_paths(timing, &one, &two, options);
        assert!(result.is_ok(), "{result:?}");
        (result.unwrap_or_default(), read_wav(&one), read_wav(&two))
    }

    /// 置き場所の中のファイルの名前と中身。
    fn snapshot(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let mut files: Vec<(PathBuf, Vec<u8>)> = [&self.outside, &self.repo]
            .iter()
            .flat_map(|folder| fs::read_dir(folder).unwrap())
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_file())
            .map(|path| {
                let bytes = fs::read(&path).unwrap();
                (path, bytes)
            })
            .collect();
        files.sort();
        files
    }
}

/// 32-bit float の WAV (44 バイトのヘッダー) の中身。
struct Wav {
    channels: u16,
    sample_rate: u32,
    samples: Vec<f32>,
}

fn read_wav(path: &Path) -> Wav {
    let bytes = fs::read(path).unwrap_or_default();
    assert!(bytes.len() >= 44, "出力がない");
    Wav {
        channels: u16::from_le_bytes([bytes[22], bytes[23]]),
        sample_rate: u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
        samples: bytes[44..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&b| f32::from_le_bytes(b))
            .collect(),
    }
}

fn bits(samples: &[f32]) -> Vec<u32> {
    samples.iter().map(|sample| sample.to_bits()).collect()
}

/// `重ねた音量` の行の dB。
fn gain_db(text: &str) -> f64 {
    let found = text
        .lines()
        .find_map(|line| line.strip_prefix("重ねた音量: ")?.strip_suffix(" dB"))
        .and_then(|value| value.parse().ok());
    assert!(found.is_some(), "{text}");
    found.unwrap_or_default()
}

/// 表の行 (元の開始 (s)、動いた量 (ms))。
fn moves(text: &str) -> Vec<(f64, f64)> {
    text.lines()
        .skip_while(|line| *line != "元の開始 (s)\t動いた量 (ms)")
        .skip(1)
        .filter_map(|line| {
            let (start, amount) = line.split_once('\t')?;
            Some((start.parse().ok()?, amount.parse().ok()?))
        })
        .collect()
}

#[test]
fn zero_strength_writes_the_vocal_as_it_is() {
    let karaoke = karaoke_signal(RATE);
    let mono = vocal_signal(RATE, 8);
    let stereo: Vec<f32> = mono.iter().flat_map(|&s| [s, s * 0.5]).collect();
    for (channels, vocal) in [(1u16, &mono), (2, &stereo)] {
        let fixture = Fixture::new(
            "listen-timing-zero",
            (1, RATE, &karaoke),
            (channels, RATE, vocal),
        );
        let before = fixture.snapshot();
        let (text, one, two) = fixture.written("zero", ["0", "16"], &["--mix-gain-db", "0"]);
        assert_eq!((one.channels, one.sample_rate), (channels, RATE));
        assert_eq!(bits(&one.samples), bits(vocal), "{channels} ch");
        assert!(text.contains("動かした音符: 0 / 8\n"), "{text}");
        assert!(moves(&text).is_empty(), "{text}");

        // 重ねたものは、長い方 (カラオケ) の長さで、歌のチャンネル数
        assert_eq!((two.channels, two.sample_rate), (channels, RATE));
        let width = usize::from(channels);
        assert_eq!(two.samples.len(), karaoke.len() * width);
        for (at, &sample) in two.samples.iter().enumerate() {
            let expected = one.samples.get(at).copied().unwrap_or(0.0) + karaoke[at / width];
            assert!(
                (sample - expected).abs() < 1e-6,
                "{at}: {sample} {expected}"
            );
        }

        // 入力は変わらない
        let after = fixture.snapshot();
        assert_eq!(after.len(), before.len() + 2);
        for file in &before {
            assert!(after.contains(file), "入力が変わった");
        }
    }
}

#[test]
fn the_report_shows_the_moved_notes() {
    let fixture = Fixture::mono("listen-timing-report");
    let (text, one, two) = fixture.written("report", ["80", "16"], &["--mix-gain-db", "-6"]);
    let lines: Vec<&str> = text.lines().collect();
    let bpm: f64 = lines[0]
        .strip_prefix("BPM: ")
        .and_then(|value| value.parse().ok())
        .unwrap_or_default();
    assert!((bpm - 120.0).abs() < 0.5, "{text}");
    assert_eq!(
        &lines[1..6],
        [
            "動かした音符: 8 / 8",
            "狙いに届かなかった音符: 0",
            "重ねた音量: -6.000 dB",
            "",
            "元の開始 (s)\t動いた量 (ms)",
        ],
        "{text}"
    );
    // 50 ms の外れを 80% 寄せるので、40 ms 動く。 後ろに外れた音符は前へ、前に外れた音符は後ろへ
    let moves = moves(&text);
    assert_eq!(moves.len(), 8, "{text}");
    for (index, &(start, amount)) in (0u32..).zip(&moves) {
        let (offset, expected) = if index % 2 == 0 {
            (0.175, -40.0)
        } else {
            (0.075, 40.0)
        };
        let written = offset + f64::from(index) * 0.5;
        assert!((start - written).abs() < 0.02, "{text}");
        assert!((amount - expected).abs() < 10.0, "{text}");
    }

    // 2 つ目は、1 つ目とカラオケの和に -6 dB を掛けたもの
    let karaoke = karaoke_signal(RATE);
    for (at, &sample) in two.samples.iter().enumerate() {
        let expected = (one.samples.get(at).copied().unwrap_or(0.0) + karaoke[at]) * 0.501_187_2;
        assert!(
            (sample - expected).abs() < 1e-6,
            "{at}: {sample} {expected}"
        );
    }
}

#[test]
fn the_second_output_has_the_rate_of_the_vocal() {
    let fixture = Fixture::new(
        "listen-timing-rates",
        (1, 24_000, &karaoke_signal(24_000)),
        (1, 48_000, &vocal_signal(48_000, 4)),
    );
    let (text, one, two) = fixture.written("rates", ["0", "16"], &[]);
    assert_eq!((one.channels, one.sample_rate), (1, 48_000));
    assert_eq!((two.channels, two.sample_rate), (1, 48_000));
    // 長いのはカラオケ (13 秒)
    assert_eq!(two.samples.len(), 13 * 48_000);
    assert!(gain_db(&text) <= 0.0, "{text}");
    assert!(two.samples.iter().all(|sample| sample.abs() <= 1.000_001));
}

#[test]
fn a_shifted_vocal_is_reproducible_from_the_seed() {
    let fixture = Fixture::mono("listen-timing-shift");
    let input = vocal_signal(RATE, 8);
    let first_output = |name: &str, options: &[&str]| {
        let (_, one, _) = fixture.written(name, ["0", "16"], options);
        assert_eq!(one.samples.len(), input.len());
        bits(&one.samples)
    };
    let shifted = first_output("a", &["--shift-ms", "40", "--delay-ms", "30"]);
    assert_ne!(shifted, bits(&input), "ずれている");
    // 既定の種は 0
    let again = first_output(
        "b",
        &["--shift-ms", "40", "--delay-ms", "30", "--seed", "0"],
    );
    assert_eq!(again, shifted);
    let other = first_output(
        "c",
        &["--shift-ms", "40", "--delay-ms", "30", "--seed", "1"],
    );
    assert_ne!(other, shifted);
    // ばらつきか遅れのどちらか一方でも、ずらした歌を作る
    assert_ne!(first_output("d", &["--delay-ms", "30"]), bits(&input));
    assert_ne!(first_output("e", &["--shift-ms", "40"]), bits(&input));
}

#[test]
fn a_song_too_short_to_estimate_the_beat_is_written_unchanged() {
    let fixture = Fixture::mono("listen-timing-short");
    let (text, one, _) = fixture.written("auto", ["80", "auto"], &[]);
    assert!(
        text.contains("\n推定: できない (音符が足りない)\n動かした音符: 0 / 8\n"),
        "{text}"
    );
    assert_eq!(bits(&one.samples), bits(&vocal_signal(RATE, 8)));
    let (text, _, _) = fixture.written("sixteenth", ["80", "16"], &[]);
    assert!(!text.contains("推定"), "{text}");
}

#[test]
fn a_refused_output_writes_neither_file() {
    let fixture = Fixture::mono("listen-timing-refused");
    let existing = fixture.outside.join("secret-existing.wav");
    fs::write(&existing, b"existing").unwrap();
    let good = fixture.outside.join("secret-good.wav");
    let cases = [
        (
            fixture.repo.join("secret-inside.wav"),
            "出力のファイルがリポジトリの作業ツリーの中にあります",
        ),
        (fixture.karaoke.clone(), "出力のファイルが入力と同じです"),
        (fixture.vocal.clone(), "出力のファイルが入力と同じです"),
        (existing, "出力のファイルがすでにあります"),
    ];
    let before = fixture.snapshot();
    for (bad, reason) in &cases {
        for (one, two, position) in [(bad, &good, 5), (&good, bad, 6)] {
            let result = fixture.run_paths(["80", "16"], one, two, &[]);
            assert_eq!(result, Err(format!("{position} 番目の引数: {reason}")));
            assert!(before == fixture.snapshot(), "{reason}: 何も変わらない");
        }
    }
    // 出力のフォルダがない
    let missing = fixture.outside.join("secret-folder").join("out.wav");
    for (one, two, position) in [(&missing, &good, 5), (&good, &missing, 6)] {
        let message = fixture
            .run_paths(["80", "16"], one, two, &[])
            .err()
            .unwrap_or_default();
        let prefix = format!("{position} 番目の引数: 出力のフォルダを確認できません: ");
        assert!(message.starts_with(&prefix), "{message}");
        assert!(!message.contains("secret"), "{message}");
        assert!(before == fixture.snapshot(), "何も変わらない");
    }
}

#[test]
fn two_outputs_that_are_the_same_file_are_refused() {
    let fixture = Fixture::mono("listen-timing-same");
    let one = fixture.outside.join("secret-out.wav");
    let before = fixture.snapshot();
    for two in [
        one.clone(),
        fixture.outside.join("SECRET-OUT.WAV"),
        fixture.outside.join(".").join("secret-out.wav"),
    ] {
        let result = fixture.run_paths(["80", "16"], &one, &two, &[]);
        assert_eq!(
            result,
            Err("6 番目の引数: 出力のファイルが 5 番目の引数と同じです".to_string()),
            "{}",
            two.display()
        );
        assert!(before == fixture.snapshot(), "何も変わらない");
    }
}

#[test]
fn bad_arguments_fail_before_reading() {
    let usage = "使い方: listen_timing_correction <カラオケ> <ボーカル> <強さ> <細かさ> <出力 1> <出力 2> [オプション]...";
    let run_args = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
        run(&args, Path::new("."))
    };
    let base = ["no-such-k", "no-such-v", "80", "16", "one", "two"];
    for count in 0..6 {
        assert_eq!(run_args(&base[..count]), Err(usage.to_string()), "{count}");
    }
    const STRENGTH: &str = "3 番目の引数: 0 以上 100 以下の数を指定してください";
    for strength in ["-1", "101", "NaN", "inf", "", "a"] {
        let mut args = base;
        args[2] = strength;
        assert_eq!(run_args(&args), Err(STRENGTH.to_string()), "{strength}");
    }
    for resolution in ["2", "32", "Auto", "secret"] {
        let mut args = base;
        args[3] = resolution;
        assert_eq!(
            run_args(&args),
            Err(
                "4 番目の引数: 細かさは auto、4、8、8t、16、16t のどれかを指定してください"
                    .to_string()
            ),
            "{resolution}"
        );
    }
    let cases: [(&str, &[&str], &str); 4] = [
        (
            "--mix-gain-db",
            &["0.1", "NaN", "inf", "-inf", "a"],
            "0 以下の数を指定してください",
        ),
        (
            "--shift-ms",
            &["-0.001", "NaN", "inf"],
            "0 以上の数を指定してください",
        ),
        (
            "--delay-ms",
            &["NaN", "inf", ""],
            "有限の数を指定してください",
        ),
        (
            "--seed",
            &["-1", "1.5", "a"],
            "0 以上の整数を指定してください",
        ),
    ];
    let with = |options: &[&str]| {
        let mut args = base.to_vec();
        args.extend_from_slice(options);
        run_args(&args)
    };
    for (name, values, reason) in cases {
        for value in values {
            assert_eq!(
                with(&[name, value]),
                Err(format!("8 番目の引数: {reason}")),
                "{name} {value}"
            );
        }
    }
    assert_eq!(
        with(&["--secret-option", "1"]),
        Err("7 番目の引数: オプションの名前ではありません".to_string())
    );
    assert_eq!(
        with(&["--seed", "1", "--seed", "1"]),
        Err("9 番目の引数: 同じオプションが 2 回指定されています".to_string())
    );
    assert_eq!(
        with(&["--seed", "1", "--delay-ms"]),
        Err("9 番目の引数: 値がありません".to_string())
    );
}

#[test]
fn bad_inputs_are_reported_by_position() {
    let fixture = Fixture::mono("listen-timing-inputs");
    let write = |name: &str, bytes: &[u8]| {
        let path = fixture.outside.join(format!("secret-{name}.wav"));
        fs::write(&path, bytes).unwrap();
        path
    };
    let silent = write("silent", &wav_f32(1, RATE, &[0.0; 64_000]));
    let slow = write("slow", &wav_f32(1, 7999, &[0.0; 16_000]));
    let text = write("text", b"not audio");
    let missing = fixture.outside.join("secret-missing.wav");
    let (one, two) = fixture.outputs("bad");
    let before = fixture.snapshot();

    let cases = [
        (&missing, &fixture.vocal, "1 番目の引数: 入力を読めません"),
        (&fixture.karaoke, &missing, "2 番目の引数: 入力を読めません"),
        (&text, &fixture.vocal, "1 番目の引数: 入力を読めません"),
        (&fixture.karaoke, &text, "2 番目の引数: 入力を読めません"),
        (&slow, &fixture.vocal, "1 番目の引数: サンプルレートが"),
        (&fixture.karaoke, &slow, "2 番目の引数: サンプルレートが"),
        (
            &silent,
            &fixture.vocal,
            "1 番目の引数: テンポを判定できません",
        ),
        (
            &fixture.karaoke,
            &silent,
            "2 番目の引数: 音符が見つかりません",
        ),
    ];
    for (karaoke, vocal, expected) in cases {
        let args: Vec<String> = [karaoke, vocal]
            .iter()
            .map(|path| path.display().to_string())
            .chain(["80".to_string(), "16".to_string()])
            .chain([&one, &two].iter().map(|path| path.display().to_string()))
            .collect();
        let message = run(&args, &fixture.repo).err().unwrap_or_default();
        assert!(message.starts_with(expected), "{expected}: {message}");
        assert!(!message.contains("secret"), "{message}");
        assert!(before == fixture.snapshot(), "{expected}: 何も書かない");
    }
}

#[test]
fn a_karaoke_with_a_non_finite_sample_is_refused() {
    let vocal = vocal_signal(RATE, 8);
    let refused = Err("1 番目の引数: 有限でないサンプルがあります".to_string());
    let (mut found, mut expected) = (Vec::new(), Vec::new());
    // カラオケのレートが歌と同じときと、違うとき
    for karaoke_rate in [RATE, 24_000] {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut karaoke = karaoke_signal(karaoke_rate);
            karaoke[1000] = bad;
            let fixture = Fixture::new(
                "listen-timing-non-finite",
                (1, karaoke_rate, &karaoke),
                (1, RATE, &vocal),
            );
            let (one, two) = fixture.outputs("bad");
            let before = fixture.snapshot();
            let result = fixture.run_paths(["80", "16"], &one, &two, &[]);
            let case = format!("{karaoke_rate} Hz, {bad}");
            let unchanged = before == fixture.snapshot();
            found.push((case.clone(), result.map(|_| ()), unchanged));
            expected.push((case, refused.clone(), true));
        }
    }
    // 2 つ目の真偽は、何も書かなかったか
    assert_eq!(found, expected);
}
