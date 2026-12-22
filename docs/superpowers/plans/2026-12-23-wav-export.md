# 整数化・ディザと WAV の安全な書き込み 実装計画 (Issue #275 / f145)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 32 bit float の音を 16・24 bit 整数か 32 bit float の WAV にし、途中で失敗しても作りかけを残さず、元のファイルを壊さない部品を作る。

**Architecture:** 計算 (左右の平均、最大、下げる量、整数化とディザ) は vox-dsp の純粋な関数、WAV の形式と一時ファイルからの置き換えは vox-io に置く。 2 つのクレートは互いに依存せず、呼ぶ側 (f146 の vox-core) がつなぐ。 画面とアプリの動きは変わらない。

**Tech Stack:** Rust の標準ライブラリだけ。 新しい依存は加えない。

**Spec:** [f145](../specs/2026-12-22-f145-export-wav-file.md)、[design doc](../specs/2026-12-22-phase3-export-help-design.md) (`### 書き出し: 音量・整数化・ディザ`、`### 書き出し: WAV の形式`、`### 書き出し: 安全な書き込み`、`### 文書と ADR`)

## Global Constraints

- 識別子は英語、コメント・文書は日本語。 新しい依存を加えない。 vox-io は vox-dsp に依存しない (逆も同じ)
- サンプルの列は、チャンネルを交互に並べた形 (インターリーブ) とする
- 最大が 1.0 より大きいときだけ下げる。 量は 0.1 dB 単位の切り上げ。 1.0 ちょうどでは下げない
- 整数化は `値 × 2^(N−1)` を最も近い整数にする。 読み込み (`整数 ÷ 2^(N−1)`) と往復して元に戻る
- ディザは、丸めの前に、整数 1 つ分を単位とする ±1 の三角分布の乱数を足す。 ちょうど表せるサンプルには足さない
- 乱数は、固定の種と「ファイルの中のフレーム番号、チャンネル」だけから決める
- 渡す区切りの大きさを変えても、結果は変わらない
- 16・24 bit は形式の番号 1、32 bit float は形式の番号 3 と `fact`。 データの大きさが奇数なら 1 バイトの詰め物を足す。 曲名などの情報は書かない
- 一時ファイルは書き出し先と同じフォルダに作る。 すでにあるファイルを一時ファイルとして使わず、消しもしない
- 失敗、やめたとき、panic では、一時ファイルを消し、元のファイルを変えない
- テストの期待値は literal で書き、本番コードの関数で計算しない

## Review Focus

1. 有限でない値 (NaN、±∞) が渡る: panic せず、NaN は 0、±∞ は端の整数になる。 最大の計算では無視する (Task 1)
2. 書き出し先のファイル名が長い (255 文字に近い)、日本語や空白を含む: 一時ファイルの名前が長さの上限を超えない (Task 2)
3. 呼ぶ側が書き込みの失敗を無視して成功を返す: 最初の失敗を覚えておき、置き換えずに失敗にする (Task 2)
4. 書き出し先が、ほかのアプリが開いているファイル、フォルダ: 「置き換えられない」で返り、元のものが変わらない (Task 2)
5. 0 フレーム: 見出しだけの正しい WAV になる。 計算でも割り算や空の列で落ちない (Task 1、Task 2)

## 実装計画で決めること への答え

| 項目 | 答え |
| --- | --- |
| 乱数の式と種 | SplitMix64 を、番号から直接引く形で使う。 番号は `フレーム番号 × 4 + チャンネル × 2 + k` (k = 0、1)。 上の 53 bit を `[0, 1)` の値にし、2 つの差を三角分布の乱数とする。 種は固定の定数。 式は vox-dsp の `gap.rs` にあるものを、クレートの中の共通のモジュールに移して使う (`gap.rs` の結果は変えない) |
| ちょうど真ん中の値 | 偶数の側に丸める (`round_ties_even`)。 片方に寄った丸めは、小さな直流のずれになる |
| 計算の型 | f64。 f32 の値の 2^(N−1) 倍が正確に表せる。 平均と、下げる係数をかける計算も f64 で行い、f32 に戻す |
| 下げる量の決め方 | 0.1 dB の整数倍のうち、最大に係数をかけた f64 の積 (f32 に戻す前) が 1.0 以下になる最も小さいもの。 対数の計算で見当をつけ、前後を実際の掛け算で確かめる |
| 一時ファイルの名前 | `utattemix-export-<プロセス番号>-<時刻のナノ秒>-<試した回数>.tmp`。 書き出し先の名前は含めない。 `create_new` が `AlreadyExists` なら、番号を変えて 16 回まで試す |
| WAV の上限 | ファイル全体で 4,294,967,295 バイト (2^32 − 1)。 見出し、`fact`、詰め物を含めて数える。 見出しの 32 bit の欄に必ず収まり、FAT32 の 1 ファイルの上限とも一致する |
| フレームの数が違うとき | 「書き込めない」に含めず、別の種類 (`FrameCount`) で返す。 f146 は「そのほか」に写す |
| 型の名前とビット深度 | vox-dsp は `IntDepth` (`Bits16`・`Bits24`)、vox-io は `WavFormat` (`Int16`・`Int24`・`Float32`)。 別の型とし、呼ぶ側が写す |
| W11 の読み手 | ffmpeg。 CI は ffmpeg を入れていないので、今の `tests/ffmpeg_inputs.rs` と同じく `#[ignore]` のテストにし、手元で実行して版を PR に書く |
| 消せなかった一時ファイルのログ | vox-io は `tracing` に依存しない (今の決まり)。 呼ぶ側が渡す関数に、パスとエラーを伝える。 ログに書くのは f146 (vox-core) とする |
| `docs/adr/README.md` の一覧 | 一覧は今の README にないので、加えない |
| テストの置き場所 | 計算は vox-dsp の各モジュール、形式と置き換えは vox-io、整数化から書き込み・読み込みまでの往復は、両方に依存する vox-core の `tests/` |

---

### Task 1: 音の変換 (vox-dsp)

**Files:** Create `crates/vox-dsp/src/export.rs`、`crates/vox-dsp/src/random.rs`。 Modify `crates/vox-dsp/src/lib.rs`、`crates/vox-dsp/src/gap.rs` (`splitmix` を `random.rs` に移す)

**Interfaces (Produces。 `lib.rs` で再公開):**

- `pub fn mix_to_mono(stereo: &[f32], out: &mut Vec<f32>)`: 左右の平均を `out` に足す
- `pub struct PeakMeter` (`Default`): `push(&mut self, samples: &[f32])`、`peak(&self) -> f32`
- `pub struct Attenuation`: `for_peak(peak: f32) -> Option<Attenuation>`、`tenths_db(self) -> u32`、`gain(self) -> f64`、`apply(self, samples: &mut [f32])`
- `pub enum IntDepth { Bits16, Bits24 }`
- `pub struct Quantizer`: `new(depth: IntDepth, channels: u16, dither: bool) -> Quantizer`、`quantize(&self, first_frame: u64, interleaved: &[f32], out: &mut Vec<i32>)`。 `first_frame` はファイルの中のフレーム番号

**テスト (先に書き、失敗を確かめる):**

- [ ] **W1**: (0.5, −0.25) → 0.125。 左右が同じ値 (0.1、−0.0、最小の非正規化数、`f32::MAX`) は、結果のビットが元と同じ
- [ ] **W2**: 最大 1.0 → なし。 1.0 の次の f32 → 1 (0.1 dB)。 1.0115794 (0.1 dB) → 1、その次の f32 → 2。 2.0 → 61 (6.1 dB)。 どれも、かけた後の最大が 1.0 以下で、1 つ小さい量では、f64 の積が 1.0 を超える。 `tenths_db` と `gain` が合う (61 → 0.4954502 前後、許す差 1e-6)
- [ ] **W3**: [2.0, −1.0, 0.5] を下げた後の比が、元の比と 1e-6 以内で同じ。 [0.5, −2.0] でも 61。 左 1.5・右 −0.5 は、ステレオなら下げ (36)、平均した後 (0.5) なら下げない
- [ ] **W4**: 16 bit は −1.0 → −32768、32767/32768 → 32767、0.0 → 0、0.5 → 16384、−0.0 → 0、+1.0 → 32767。 24 bit は −1.0 → −8388608、8388607/8388608 → 8388607、0.5 → 4194304、+1.0 → 8388607。 ディザのオンとオフで同じ
- [ ] **W5**: ちょうど表せる値と、整数の間の値を混ぜた 10,000 フレームで、ディザがオンのとき、前者は 1 つも変わらず、後者はディザなしと違う結果を含む。 無音は全部 0。 32766.5/32768、−32767.5/32768 と、乱数を足すと範囲を超えることのある 32767.5/32768、−32767.75/32768 を 10,000 回ずつ変換しても、−32768〜32767 に収まる。 ディザがオフのとき、2.5 → 2、3.5 → 4、−2.5 → −2 (整数 1 つ分を単位とした値)
- [ ] **W6**: 同じ 10,007 フレームを、一度に、1 フレームずつ、7 フレームずつ渡した結果が同じ。 左右に同じ値 0.3/32768 を渡すと、左右の結果が違うフレームがある。 200,000 フレームで、足した乱数の平均が ±0.01 以内、すべて −1 より大きく 1 より小さい、分散が 1/6 ± 0.005、|乱数| < 0.5 の割合が 0.75 ± 0.01 (乱数の関数は非公開のまま、モジュールの中のテストで測る)
- [ ] **有限でない値と空の列** (Review Focus 1・5): NaN → 0、+∞ → 32767、−∞ → −32768。 `PeakMeter` は有限でない値を無視する。 空の列で落ちない
- [ ] `gap.rs` の今のテストは、期待値を変えずに通る
- [ ] コミット: `feat: 書き出しの音量・整数化・ディザの計算を作る (#275)`

### Task 2: WAV の形式と安全な書き込み (vox-io)

**Files:** Create `crates/vox-io/src/wav_write.rs` (形式と大きさ)、`crates/vox-io/src/wav_export.rs` (一時ファイルと置き換え)、それぞれのテスト、`crates/vox-io/tests/ffmpeg_wav_output.rs`。 Modify `crates/vox-io/src/lib.rs`

**Interfaces (Produces。 `lib.rs` で再公開):**

```rust
pub enum WavFormat { Int16, Int24, Float32 }
pub struct WavSpec { pub sample_rate: u32, pub channels: u16, pub format: WavFormat, pub frames: u64 }
impl WavSpec {
    /// ファイル全体の大きさ。 上限を超えるときは None。
    pub fn file_size(&self) -> Option<u64>;
}
pub const WAV_MAX_FILE_SIZE: u64 = 4_294_967_295;

/// 交互に並べたサンプル。 Int の値は、形式の範囲の整数。
pub enum WavSamples<'a> { Int(&'a [i32]), Float(&'a [f32]) }

pub struct WavWriter<'a> { /* 非公開 */ }
impl WavWriter<'_> {
    pub fn write(&mut self, samples: WavSamples<'_>) -> Result<(), WavWriteStopped>;
}

pub enum WavExportError<E> {
    /// 呼ぶ側がやめた。
    Stopped(E),
    /// 一時ファイルの作成・書き込み・同期の失敗。
    Write(io::Error),
    /// 置き換え (リネーム) の失敗。
    Replace(io::Error),
    /// 渡されたフレームの数が、先に受け取った数と違う。
    FrameCount { expected: u64, actual: u64 },
    /// 大きさが上限を超える。
    TooLarge,
}

pub fn export_wav<E>(
    fs: &dyn FileOps,
    dest: &Path,
    spec: &WavSpec,
    body: impl FnOnce(&mut WavWriter<'_>) -> Result<(), WavBodyError<E>>,
    before_replace: impl FnOnce() -> Result<(), E>,
    on_leftover: &dyn Fn(&Path, &io::Error),
) -> Result<(), WavExportError<E>>;
```

- `WavBodyError<E>` は「呼ぶ側がやめた (`Stopped(E)`)」と「書き込みが失敗した」の 2 つ。 `WavWriteStopped` から `?` で変換できる
- `WavWriter` は最初の失敗を覚え、`body` が成功を返しても、覚えた失敗を返す。 形式と合わない `WavSamples`、フレームの途中で切れた長さ、範囲の外の整数は、呼ぶ側の誤りとして panic する (`# Panics` に書く)
- 順は、大きさの検査 → 一時ファイルを作る → 見出し → `body` → フレームの数の検査 → 詰め物 → flush → 閉じる → 同期 → `before_replace` → リネーム。 大きさの検査で断るときは、ファイルを作らない
- 一時ファイルの後始末は `Drop` で行い、開いたファイルを閉じてから消す。 消せなければ `on_leftover` を呼ぶ。 リネームに成功したら消さない
- 書き込みは、まとめて (64 KiB ほど) `FileOps` の出力に渡す
- 32 bit float の `fmt ` は 18 バイト (拡張の大きさ 0) とし、`fact` にフレームの数を書く。 見出しは整数が 44 バイト、float が 58 バイト
- `docs.rs` 風の説明に、f146 が `on_leftover` でログに書くことを書く

**テスト (先に書き、失敗を確かめる):**

- [ ] **見出しのバイト列**: 16 bit・ステレオ・44100 Hz・1 フレームと、32 bit float・モノラル・48000 Hz・1 フレームの全バイトを literal と比べる
- [ ] **W7**: 3 つの形式 × 2 つのチャンネルで、1、2、3、5 フレームを書き、`DefaultDecoder` で読むと、レート・チャンネル・フレームの数・値 (`to_bits`) が合う。 整数は両端と 0 と途中の値、float は 1.5、−2.0、`f32::MIN_POSITIVE`、−0.0 を含める。 24 bit のモノラルの奇数フレームでは、最後に 0 の詰め物が 1 バイトある
- [ ] **W8**: 上の全部で `file_size` が実際の大きさと一致する。 literal でも確かめる (16 bit ステレオ 1 フレーム 48、24 bit モノラル 1 フレーム 48、float モノラル 1 フレーム 62)。 上限: 16 bit ステレオは 1,073,741,812 フレームが可、1 つ多いと `None`。 24 bit モノラルは詰め物を含めて 1,431,655,750 フレームが可、1 つ多いと `None`。 `u64::MAX` フレームでも落ちない。 上限を超える `export_wav` は `TooLarge` で、ファイルを作らない
- [ ] **W9**: 元のファイルがある・ないの両方で、書き終えると中身が新しいものになり、フォルダにほかのファイルが残らない。 `body` の途中と `before_replace` の時点で、元のファイルが変わっていない
- [ ] **W10**: 失敗を差し込む `FileOps` で、作成、最初の `write`、最後の `write`、flush、同期の失敗が `Write`、リネームの失敗が (`PermissionDenied`・`StorageFull` のどちらでも) `Replace` になる。 `body` の途中と `before_replace` でやめると `Stopped` に渡した値が入る。 `body` と `before_replace` の panic は呼ぶ側に伝わる。 どの場合も一時ファイルが残らず、元のファイルが変わらない
- [ ] **フレームの数**: 1 つ少ない、1 つ多いとき `FrameCount`。 一時ファイルは残らない
- [ ] **一時ファイルの名前**: 最初の候補が `AlreadyExists` なら別の名前で作り、すでにあるファイルは変わらない。 16 回とも `AlreadyExists` なら `Write`。 250 文字の日本語を含む名前の書き出し先でも書ける (Review Focus 2)
- [ ] **後始末の失敗**: 消すのに失敗すると、`on_leftover` が 1 回だけ、一時ファイルのパスで呼ばれる。 成功したときは呼ばれない
- [ ] **失敗を無視する `body`** (Review Focus 3): `write` の失敗を捨てて `Ok` を返しても `Write` になる
- [ ] **置き換えられない書き出し先** (Review Focus 4): 書き出し先がフォルダ、または共有なしで開かれたファイルのとき `Replace`
- [ ] **0 フレーム** (Review Focus 5): 見出しだけのファイルができ、`file_size` と合う
- [ ] **W11** (`#[ignore = "ffmpeg が必要"]`): 6 つの組の書いたファイルを ffmpeg で 32 bit float の生の列に直し、値が合う
- [ ] コミット: `feat: WAV ファイルを一時ファイルから安全に書き込む (#275)`

### Task 3: 往復のテストと文書

**Files:** Create `crates/vox-core/tests/wav_export_roundtrip.rs`、`docs/adr/0048-export-mix-dither-wav.md`。 Modify `docs/tech-spec.md`、`docs/tech-stack.md`、`docs/glossary.md`

- [ ] **W4 の往復**: 16 bit の全 65,536 個の値と、24 bit の両端・0・その隣・4,099 おきの値を、`整数 ÷ 2^(N−1)` の f32 から `Quantizer` (ディザのオンとオフ) と `export_wav` に通し、`DefaultDecoder` で読むと、f32 のビットが元と同じ。 vox-core の `[dev-dependencies]` を増やす必要があるかは、今の依存を見て決める
- [ ] **ADR 0048**: `docs/adr/README.md` のテンプレートで書く。 書き出しの構成 (再生と同じ実装を使い、作れない所があれば失敗にする)、ディザの規則 (サンプルごとに、ちょうど表せるものには足さない。 乱数は番号から決める)、WAV の自作 (hound を採らない理由)、一時ファイルと上限。 対象クレートは「なし」。 書き出しの構成は f144・f146 が作ることを明記する
- [ ] **W12**: `docs/tech-spec.md` のクレートの責務の表 (整数化とディザは vox-dsp、WAV の書き込みは vox-io) と `## レンダリングとキャッシュ` の 9 の順 (モノラルの平均 → 最大を測る → 下げる → ディザを足して丸める → 範囲に収める)。 `docs/tech-stack.md` の WAV 書き出しを自作に改める。 `docs/glossary.md` に「ディザ」「下げる量」「ちょうど表せる」を加える。 まだ書き出しの画面とジョブがないことが分かるように書く
- [ ] コミット: `docs: 書き出しの構成とディザの規則を記録する (#275)` (テストは別のコミットにしてよい)
