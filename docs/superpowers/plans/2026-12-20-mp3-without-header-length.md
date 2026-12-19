# 総フレーム数のヘッダーがない MP3 を末尾まで読み込む 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 総フレーム数のヘッダーがない MP3 を、symphonia の見積もりで末尾を切らずにすべて読み込む。 切れたまま保存された `.pcm` を使い続けないよう `.pcm` の版の印を上げ、延びた音源のプロジェクトが今までどおり開けることを確かめる。

**Architecture:** #189 (f092) が作った `crates/vox-io/src/mp3_header.rs` の判定 (`FrameCountHeader::{Present, Absent, Undeterminable}`・`HeaderFrames::agrees_with`) をそのまま使う (同じ役目の処理を作らない)。 末尾のトリムを外すかを決める純粋な関数 `drops_trim_end` を `mp3_header.rs` に足し、`decode_symphonia` は MP3 で真のとき、`next_packet` が返した `Packet` の `trim_end` (公開の欄) を 0 にしてからデコーダーに渡す。 `.pcm` の印は `VOXPCM02` にし、読み込みの既存の `.pcm` の確かめに「古い版」(`Existing::Outdated`) を足して、消さずにデコードし直し、リネームで置き換える (置き換えられなければ一時ファイルのマップを使う今の回復)。 延びた音源のプロジェクトは、今のコードで P1〜P5 が満たせるかをテストで確かめ、満たせない処理だけを直す。

**Tech Stack:** Rust (vox-io、vox-core、vox-app)、symphonia 0.6.1 (既存)。 新しい依存なし。

**Spec:** `docs/superpowers/specs/2026-12-19-f093-mp3-without-header-length.md` (feature doc)、`docs/superpowers/specs/2026-12-19-mp3-without-header-length-design.md` (design doc)。 Issue #190。 判定の作り方は `docs/thoughts/2026-12-20-f092-first-frame-header-check.md`。

## Global Constraints

- 判定の条件と 3 つの結果の定義は #189 の `mp3_header.rs` のとおりで、変えない。 判定は MP3 (`FORMAT_ID_MP3`) のときだけ。 #189 の結果 (長さを比べるかどうか) を変えない
- 判定が「ない」のとき、または「ある」で食い違いの確かめが通らないとき、パケットの `trim_end` を 0 にしてからデコーダーに渡す。 「ある」で食い違いの確かめが通るときと「判定できない」のときは、パケットを変えない。 `trim_start` と `AudioDecoderOptions::gapless(true)` は変えない
- FLAC・Ogg Vorbis・WAV とヘッダーのある MP3 の読み込みの結果は、今とビット単位で同じ。 f003・f011・f092 のエラーの優先順位、進捗、キャンセル (f025 の C9: MP3 では `check_cancel` を呼ばない)、`FlacCheck`、Ogg の走査は変えない
- 変えないもの: `wav.rs`、`error.rs` (`DecodeError`・`LoadError` の列挙子)、vox-app のエラーの文、`cache_cleanup.rs` (掃除)
- `.pcm` の印を `VOXPCM01` から `VOXPCM02` にする。 位置 8 以降の並びとファイル名 (`<ハッシュ>.pcm`、一時ファイルの名前) は変えない。 `PcmMap::open`・`PcmHeader::parse` は `VOXPCM02` だけを正しいとする
- 同じハッシュの `.pcm` の先頭 8 バイトが `VOXPCM01` なら、ほかの欄や長さによらず古い版として扱い、使わずにデコードし、リネームで新しい版に置き換える。 古い版のファイルを消せない・置き換えられないことを理由に読み込みを失敗させない (一時ファイルのマップを使う今の回復 `Recovered::TmpOnly`)。 リネームの失敗の回復で行き先が古い版だったときも同じ
- 古い版でも新しい版でもない印、印が `VOXPCM02` でほかの欄や長さの合わないもの、開けないものの扱い (`Existing::Broken`・`Existing::Unavailable`) は今と同じ
- 既存のテストの期待値 (literal) を変えない。 例外は `.pcm` の印の literal (feature doc の `### キャッシュの版` が挙げるもの) だけで、`VOXPCM01` を新しい印に、壊れた内容として `VOXPCM02` を使っているものは古い版でも新しい版でもない印 `VOXPCM00` に替える (テストの意味を保つ)
- 延びた音源: 開く処理は保存したフレーム数と読み込んだフレーム数を比べない。 延びた部分は解析していない区間として扱う。 直すのは P1〜P5 が今のコードで満たせない処理だけで、ユーザーに見える文言と保存データの形式を変えない。 自動の解析し直しと知らせは足さない
- D1〜D7、D9、D10 はテストのコードで組み立てた MP3 を使い、`#[ignore]` なしで ffmpeg なしの `cargo test` で走る。 X1〜X3 は `crates/vox-io/tests/ffmpeg_inputs.rs` に `#[ignore = "ffmpeg が必要"]` で足す
- リポジトリに音声ファイル (`*.wav`、`*.flac`、`*.mp3`、`*.ogg`) を加えない。 依存に MP3 のエンコーダーを加えない (N1)。 新しい依存を加えない

## Review Focus

1. **タグの欄が収まらない MP3 の長さ**: flags に総フレーム数の印があっても欄がフレームに収まらない Xing は、symphonia がタグのフレームもデコードの対象にする。 その長さが「タグのフレームを含む全フレームの数 × 1 フレームのサンプル数」になること (D9)
2. **古い版の `.pcm` を別のアプリが開いている**: リネームで置き換えられないときに `CacheWriteFailed` にならず、一時ファイルのマップで読み込みを終える (C3)。 回復の経路でも同じ
3. **印が `VOXPCM01` で長さが合わないもの**: 壊れたものではなく古い版として扱い、消そうとして失敗しても読み込みを失敗させない (C2)
4. **延びた部分をまたぐレンダリング**: 解析のフレームが覆う範囲の後ろを、範囲外の添字で読まない (P2)。 ボーカルエディタの描画とポインタの移動で、解析のない区間を参照して panic しない (P5)
5. **ヘッダーのある MP3 を変えてしまう**: 判定が「ある」で食い違わないものは `trim_end` を変えない。 #189 の M1〜M10 と既存の ffmpeg のテストが期待値を変えずに通る (D5・D8)

---

### Task 1: ヘッダーがない MP3 の末尾のトリムを外す (vox-io のデコード)

**Files:**
- Modify: `crates/vox-io/src/mp3_header.rs` (`drops_trim_end`)
- Modify: `crates/vox-io/src/symphonia_decoder.rs`
- Modify: `crates/vox-io/src/test_mp3.rs` (フレームごとにビットレートを変えられるようにする)
- Create: `crates/vox-io/src/mp3_trim_tests.rs` (`#[cfg(test)]`)
- Modify: `crates/vox-io/src/lib.rs`
- Modify: `crates/vox-io/tests/ffmpeg_inputs.rs` (X1〜X3)

**Interfaces:**
- Consumes: `read_frame_count_header`、`FrameCountHeader`、`HeaderFrames::agrees_with`、`expected_length` (#189)
- Produces: `pub(crate) fn drops_trim_end(header: &FrameCountHeader, num_frames: Option<u64>, delay: Option<u32>, padding: Option<u32>) -> bool` (`mp3_header.rs`)。 `Absent` → 真、`Present(h)` で `h.agrees_with(..)` が偽 → 真、`Present(h)` で真 → 偽、`Undeterminable` → 偽

- [ ] **Step 1: 合成 MP3 の組み立てを広げる** (`test_mp3.rs`): 音声のフレームの列を、フレームごとの種類 (ビットレート) の並びで指定できるようにする (例 `Mp3Spec` に `frames: Vec<FrameKind>` か、先頭の n フレームと残りの種類)。 同じ MPEG の版・サンプルレート・チャンネルの形式のまま、ビットレートだけを変える。 MPEG-1 44100 Hz モノラルの 320 kbps (1044 バイト) と 32 kbps (104 バイト)、MPEG-2 22050 Hz モノラルの 160 kbps と 8 kbps、MPEG-1 48000 Hz モノラルの 320 kbps (960 バイト) と 32 kbps (96 バイト) を足す。 symphonia の `read_mpeg_frame_strict` の「次のフレームのヘッダーが似ている」確かめがビットレートの違いを許すことを、ソースで確かめて報告に書く
- [ ] **Step 2: 失敗するテストを書く** (`mp3_trim_tests.rs`。 #189 の `mp3_corrupt_tests.rs` と同じ補助の形で既定のデコーダーを使う。 期待値は literal。 見積もりは symphonia の `estimate_num_mpeg_frames` (`demuxer.rs` 683-733 行: 最初の 17 フレームの平均の長さでファイルの残りの長さを割る))
  - D1 `d1_untagged_mp3_with_a_short_estimate_reads_every_frame`: タグなし、先頭の 17 フレームが 320 kbps、続く 43 フレームが 32 kbps (MPEG-1 44100 Hz モノラル、計 60 フレーム)。 前提として symphonia を直接開いた `Track::num_frames` が実際の 69120 より小さいことを assert し (値は RED の実行で確かめて literal にする)、読み込まれた長さが 60 × 1152 = 69120
  - D2 `d2_a_leading_id3v2_tag_does_not_change_d1`: D1 の前に ID3v2 の形のバイト列 (本体 100 バイト) → 69120
  - D3 `d3_untagged_mp3_with_an_estimate_not_below_actual_is_unchanged`: タグなし、全 20 フレームが 128 kbps → 23040 (今と同じ)
  - D4 `d4_info_without_a_frame_count_keeps_trimming_the_start`: 総フレーム数の印のない Info に LAME 拡張 (遅延の欄 0 → 遅延 529、パディングの欄 829 → パディング 300)、タグの後に 20 フレーム → 20 × 1152 − 529 = 22511
  - D5 `d5_headers_with_a_frame_count_keep_the_end_trim`: 印のある Info + LAME (遅延 529、パディング 300、20 フレーム)、Xing (20)、VBRI (20) の長さが、symphonia を直接開いた `Track::num_frames` (それぞれ 22211、23040、23040) と一致する。 タグのフレーム数を 18 にした Info (実際は 20 フレーム) も `Track::num_frames` (18 × 1152 = 20736) と一致する (タグの値で末尾を切る今の挙動のまま)
  - D6 `d6_mpeg2_follows_the_same_rule`: MPEG-2 22050 Hz、タグなしで先頭の 17 フレームが 160 kbps・続く 43 フレームが 8 kbps → 60 × 576 = 34560 (前提として `Track::num_frames` < 34560 を assert)。 印のある Info (20) → `Track::num_frames` = 11520 と一致
  - D9 `d9_a_tag_whose_fields_do_not_fit_reads_the_tag_frame_too`: MPEG-1 48000 Hz モノラル。 最初のフレームが 32 kbps (96 バイト) の Xing で flags に総フレーム数・バイト数・TOC の印 (欄の終わり 137 バイトがフレームに収まらない)、続く 16 フレームが 320 kbps (960 バイト)、その後 43 フレームが 32 kbps。 前提として `Track::num_frames` < 60 × 1152 を assert し、読み込まれた長さが「タグのフレームを含む 60 フレーム × 1152」= 69120。 同じ並びで欄が収まるもの (総フレーム数の印だけ、フレーム数 59) は `Track::num_frames` と一致する
  - D7・D10 `drops_trim_end_follows_the_header_and_the_track` (純粋な関数の単体テスト): `Absent` → 真。 `Undeterminable` → 偽。 `Present { Info, 20, 1152 }` で `num_frames` `Some(23040 − 529 − 300)`・遅延 `Some(529)`・パディング `Some(300)` → 偽 (食い違わない)、`Some(24 × 1152)` → 真 (食い違う)、`None` → 真。 `Present { Vbri, 20, 1152 }` で `Some(23040)`・遅延 `Some(529)` → 偽
- [ ] **Step 3: RED を確かめる**: 実装の前に失敗するのは D1、D2、D6 のタグなしの側、D9 の収まらない側 (短く読まれる) と、D7・D10 (関数がない)。 実装の前から成功するもの (D3、D4、D5、D6 のタグありの側、D9 の収まる側) は成功したことを記録し、Step 5 の後に「`Present` でも `trim_end` を 0 にする」(D5 が落ちる)、「`trim_start` も 0 にする」(D4 が落ちる) の変異で落ちることを確かめる
- [ ] **Step 4: 実装する** (`symphonia_decoder.rs`): MP3 のとき `drops_trim_end(&frame_count_header, track.num_frames, track.delay, track.padding)` を 1 回求め、真なら `next_packet` が返したパケットの `trim_end` を 0 にしてから `decoder.decode` に渡す。 #189 の長さの比較 (`expected_length`) はそのまま
- [ ] **Step 5: 通ることを確かめる**: `cargo test -p vox-io` がすべて成功する (#189 の M1〜M10・H 系、f003・f011 の既存のテストを含む。 D8)
- [ ] **Step 6: X1〜X3 を足す** (`ffmpeg_inputs.rs`、`#[ignore = "ffmpeg が必要"]`)
  - 入力の信号: 48 kHz ステレオで、先頭 2 秒が大きな音 (振幅 0.9 の 1 kHz)、続く 28 秒が小さな音 (振幅 0.01) の 30 秒の WAV をテストの中で作る
  - X1: その信号を `-c:a libmp3lame -q:a 0` で、Xing のタグあり (既定) と、`-write_xing 0` (ID3v2 あり `-id3v2_version 3`、なし `-id3v2_version 0`) で作る。 タグありの LAME 拡張の遅延は、タグありのファイルを symphonia で開いた `Track::delay`。 タグなしの読み込まれた長さ ≥ タグありの長さ + 遅延、かつ、タグなしの出力の [遅延, 遅延 + タグありの長さ) がタグありの出力とビット単位で一致する
  - X2: 44.1 kHz モノラルの 10 秒の正弦波を、`-c:a libmp3lame -b:a 96k`・`160k`・`192k`、`-write_xing 0` で作る。 読み込まれた長さ ≥ 元の長さ (441000) + 遅延 (同じ設定でタグありで作ったものの `Track::delay`)
  - X3: X1 のタグありの VBR と、X2 と同じ入力で `-b:a 128k` のタグありの CBR の読み込まれた長さが、元の長さ (1440000、441000) と一致する
  - X1・X2 は前提として、タグなしのファイルを symphonia で直接開いた `Track::num_frames` が、実際にデコードしたフレーム数 (修正の後の長さ) より小さいことを assert する (X2 は 3 つのビットレートのそれぞれで)。 ffmpeg の版によって見積もりがたまたま足りて、修正の前でも通ってしまうのを防ぐ
  - ffmpeg を PATH に置いた環境で `cargo test -p vox-io --test ffmpeg_inputs -- --ignored` が全件成功する (既存の ignored のテストを含む)。 #189 の X6 のタグなしの長さの範囲 (`88200..=88200 + 3 × 1152`) など既存のテストの期待値を外れたら、範囲を広げずに止めて報告する (D8)
- [ ] **Step 7: 確かめる**: fmt・clippy (`-D warnings`)・`cargo test --workspace`
- [ ] **Step 8: コミット**: `fix: 総フレーム数のヘッダーがない MP3 の末尾を見積もりで切らない`

---

### Task 2: `.pcm` の版の印を上げ、古い版をデコードし直す (vox-io のキャッシュ)

**Files:**
- Modify: `crates/vox-io/src/cache.rs` (印、先頭の説明)
- Modify: `crates/vox-io/src/load.rs` (`Existing::Outdated`、読み込みとリネームの失敗の回復)
- Modify: `crates/vox-io/src/test_support.rs`、`crates/vox-io/src/load_tests.rs`、`crates/vox-core/src/test_support.rs`、`crates/vox-core/src/session_tests.rs` (印の literal だけ)
- Modify: `docs/tech-spec.md` (`.pcm` の形式の記述に版の印 `VOXPCM02` と、古い版を作り直すことを 1〜2 文)
- Test: `crates/vox-io/src/load_tests.rs`、`crates/vox-io/src/cache.rs` のテスト、`crates/vox-io/src/cache_cleanup_tests.rs` (足す)

**Interfaces:**
- Produces: `.pcm` の先頭 8 バイトは `VOXPCM02`。 `Existing` に `Outdated` (印が `VOXPCM01`) を足す

- [ ] **Step 0: `.pcm` を読むすべての経路を洗い出す**: `PcmMap::open`、`PcmHeader::parse`、`fs.map(` の呼び出し元をすべて挙げ、それぞれで古い版 (`VOXPCM01`) のファイルがどう扱われるかを報告に書く (自動保存の復旧、再リンク、プロジェクトを開く経路、解析やピークの作成など)。 `check_existing` を通らずに既存の `.pcm` を直接マップして失敗する経路があれば、Task 2 の範囲で同じ扱い (古い版ならデコードし直す) にする。 あわせて、本物の `FileOps::rename` と `FakeFs` の `rename` が、行き先にファイルがあるとき上書きするか失敗するかを確かめ、C2 がどちらの経路 (直接の置き換えか、回復の経路か) を通ったかを報告に書く
- [ ] **Step 1: 印の literal を替える** (Global Constraints の例外のとおり): `VOXPCM01` を `VOXPCM02` に、壊れた内容として使っている `VOXPCM02` を `VOXPCM00` に。 対象は feature doc の `### キャッシュの版` が挙げる箇所 (`crates/vox-io/src/test_support.rs` 39 行、`crates/vox-core/src/test_support.rs` 119 行・219 行付近、`crates/vox-io/src/load_tests.rs` 506 行・516〜521 行、`crates/vox-io/src/cache.rs` 193 行・222〜223 行・333 行、`crates/vox-core/src/session_tests.rs` 92〜95 行)。 ほかの期待値は変えない
- [ ] **Step 2: 失敗するテストを書く** (期待値は literal)
  - C1 `c1_the_pcm_header_starts_with_voxpcm02`: 読み込みが書く `.pcm` の先頭 8 バイトが `VOXPCM02` で、位置 8 以降が今の並び (サンプルレート、チャンネル数、予約、フレーム数、予約、サンプル)。 `PcmMap::open` は `VOXPCM02` を受け付け、ほかの欄が正しい `VOXPCM01` を `InvalidData` にする
  - C2 `c2_an_outdated_pcm_is_decoded_again_and_replaced`: 同じハッシュの `VOXPCM01` の `.pcm` (ほかの欄が正しいものと、長さが合わないもの) があるとき、読み込みが成功し、`decoded` が真、`pcm_created` が真、同じパスの `.pcm` の先頭 8 バイトが `VOXPCM02`。 プロジェクトを開く経路 (`load_source_expecting`) でも同じ
  - C3 `c3_an_outdated_pcm_that_cannot_be_replaced_falls_back_to_the_tmp_map`: 既存の `FakeFs` などの失敗を起こせる補助で、古い版の `.pcm` を消せない・リネームが失敗するとき、読み込みが `CacheWriteFailed` にならず成功し、一時ファイルのマップを使う (読み込まれたサンプルが正しい)。 リネームの失敗の回復の経路 (`recover_from_rename_failure`) で行き先が古い版のときも同じ
  - C4 `c4_other_bad_headers_are_still_broken`: 印が `VOXPCM00` のものと、`VOXPCM02` で長さの合わないものは、今と同じく壊れたものとして消され、デコードし直される (今の `Broken` の扱いのテストと同じ期待値)
  - C5 `c5_cleanup_removes_outdated_pcm_files_like_current_ones` (`cache_cleanup_tests.rs`): 使用量が上限を超えているとき、`VOXPCM01` の `<ハッシュ>.pcm` が、新しい版と同じ規則 (更新時刻の古いものから、保護されていないもの) で消える
- [ ] **Step 3: RED を確かめる**: 実装の前に失敗するのは C1〜C3。 C4・C5 は実装の前から成功しうるので、成功したことを記録し、Step 5 の後に「`Outdated` を `Broken` と同じに扱う (消せないと失敗)」の変異で C3 が、「`VOXPCM00` も `Outdated` にする」の変異で C4 が落ちることを確かめる
- [ ] **Step 4: 実装する**
  - `cache.rs`: 印を `VOXPCM02` にする。 先頭の説明 (3 行目付近) に版の印と、`VOXPCM01` は古い版として作り直すことを書く
  - `load.rs`: `check_existing` は、先頭 8 バイトが `VOXPCM01` なら、ほかの欄や長さによらず `Existing::Outdated` を返す。 読み込みでは `Outdated` を消さずにデコードし、書き終えた一時ファイルのリネームで置き換える。 `recover_from_rename_failure` で行き先が `Outdated` なら、消そうとし (失敗しても読み込みは失敗させない)、リネームを 1 回だけやり直し、やり直しも失敗したら `use_tmp_only` にする
  - `docs/tech-spec.md` の更新
- [ ] **Step 5: 通ることを確かめる**: `cargo test --workspace` (vox-core の印の literal を替えたテストを含む)、clippy
- [ ] **Step 6: コミット**: `fix: .pcm の版の印を上げて古い版をデコードし直す`

---

### Task 3: 延びた音源の保存済みのプロジェクトを開ける (vox-core・vox-app)

**Files:**
- Test: vox-core のプロジェクトのテスト (`crates/vox-core/src/` の既存のプロジェクトを開く・保存するテストの置き場所に足す)、vox-app のボーカルエディタのテスト (P5)
- Modify: P1〜P5 のどれかが今のコードで満たせないときだけ、その処理 (vox-core・vox-app・vox-render)

**Interfaces:**
- Consumes: なし (Task 1・2 とは独立。 延びた音源は、保存したフレーム数を小さく書き換えた `project.json` で作る)

- [ ] **Step 1: 失敗しうるテストを書く** (期待値は literal)。 延びたプロジェクトの作り方 (本当の版の上げ下げと同じ流れにする。 `project.json` のフレーム数だけを書き換えると解析が元の長さ全体を覆ったままになり、延びた部分が生まれないため):
  1. 元の WAV (例 96000 フレーム) の内容のハッシュの名前で、先頭 N フレーム (例 48000) だけの正しい `.pcm` を、キャッシュの書き出しの関数 (cache.rs のヘッダーの組み立て) で先に置く。 版の印をハードコードしない
  2. その状態で歌ってみたボーカルとして開き (`.pcm` が使われるので音源は N フレーム)、解析し、音符を置き、最後の音符を補正して保存する。 保存されるフレーム数は N で、解析のフレームは N までしか覆わない
  3. その `.pcm` を消して開き直す。 WAV からデコードし直されるので、音源は 96000 フレームになる
  - 各テストの前提として、「保存したフレーム数 < 読み込んだ長さ」と「解析のフレームの数 × hop + 4 × hop < 読み込んだ長さ」を assert する
  - P1 `p1_a_project_with_a_shorter_saved_source_opens`: 開くのに成功し、音符と解析の結果 (解析のハッシュ、フレームの列) が保存したとおりで、登録簿の音源のフレーム数とタイムラインのトラックの長さが読み込んだ値になる。 保存したフレーム数と読み込んだ長さが等しいプロジェクト (書き換えないもの) も今どおり開ける
  - P2 `p2_rendering_across_the_saved_length_keeps_the_original_after_the_analysis`: P1 のプロジェクトで、最後の音符を編集したトラックを、再生と同じ経路 (区間の計画からレンダリングまで) で、保存したフレーム数をまたいで音源の終わりまでの範囲でレンダリングする。 失敗・panic せず、解析のフレームが覆う範囲 (フレームの数 × hop) より後ろの出力が元の音源のサンプルとビット単位で一致する
  - P3 `p3_saving_updates_the_source_length_and_keeps_the_analysis_file`: P1 のプロジェクトを開いて保存すると、`project.json` の音源のフレーム数が読み込んだ値になり、解析の結果のファイルの名前と中身が変わらない
  - P4 `p4_reanalysis_covers_the_extended_length`: P1 のプロジェクトのトラックを「解析し直す」と、解析のフレームの列が読み込んだ長さを覆う (フレームの数 × hop ≥ 読み込んだ長さ)
  - P5 (vox-app) `p5_the_vocal_editor_handles_the_unanalysed_tail`: P1 のプロジェクトで、最後の音符を編集した (補正のかかった) トラックのボーカルエディタを、延びた部分が見える位置まで動かして描画し、延びた部分の上でポインタを動かしても失敗・panic しない。 vox-app の既存のボーカルエディタのテストの形 (描画の関数を直接呼ぶか、既存の UI テストの補助) に合わせる
- [ ] **Step 2: 実行して結果を記録する**: P1〜P5 は今のコードで成功しうる (feature doc の `### 延びた音源のプロジェクト` の根拠)。 成功したものは、成功したことと、前提 (保存したフレーム数 < 読み込んだ長さ、延びた部分が解析のフレームが覆う範囲より後ろにあること) を assert で示したことを記録する。 失敗・panic したものだけ Step 3 で直す
- [ ] **Step 3: (失敗したものがあれば) 直す**: 延びた部分を解析していない区間として扱う形で直す。 ユーザーに見える文言と保存データの形式は変えない。 直した処理と理由を報告に書く
- [ ] **Step 4: 確かめる**: fmt・clippy・`cargo test --workspace`
- [ ] **Step 5: コミット**: `test: 延びた音源の保存済みのプロジェクトを開けることを確かめる` (直した処理があれば `fix:`)
