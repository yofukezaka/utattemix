# 分離の動作確認と ADR 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rust の ort と WebGPU で 2 つの分離モデルが動き、配れることを確かめ、ADR と `docs/tech-stack.md` に書く (Issue #511)。

**Architecture:** 確認は作業ツリーの外の試作で行い、リポジトリには結果の文書だけを入れる。 確認 (Task 1〜3) がすべて済み、合否が決まってから、文書 (Task 4) を書く。

**Tech Stack:** ort 2.0.0-rc.15、ONNX Runtime 1.31.1 (自前ビルド)、Python の onnxruntime-webgpu 1.27.0 (比べる相手)

**Spec:** `docs/superpowers/specs/2026-12-30-f247-separator-feasibility.md`、`docs/superpowers/specs/2026-12-28-vocal-separation-design.md`

## Global Constraints

- main に入る変更は `docs/` だけとする。 音源、曲名、モデル、DLL、確認に使ったコード、手元のパスを入れない。 曲は番号で呼ぶ
- 確認 4 と 6 を満たすために、配布物の検査をゆるめたり、Visual C++ のランタイムを配ったりしない
- 1 つでも不合格なら、ADR と `docs/tech-stack.md` の変更をマージせず、記録を `docs/thoughts/` に残して設計ステージに戻す
- 素材の用意、基準を満たさない組の合否、Windows の片方を確かめられないときに進めるかは、ユーザーが決める

## 着手前の調査で分かったこと

- 公開されている WebGPU 入りの ONNX Runtime は、調べた範囲ではどれも Visual C++ のランタイム (`MSVCP140.dll`、`VCRUNTIME140.dll` など) を読み込む。 調べたのは、公式の ZIP 1.32.0 と WebGPU の NuGet 0.6.0、npm の onnxruntime-node 1.31.1、PyPI の onnxruntime-webgpu 1.27.0、ort が既定で取得する pyke の 1.31.0 である。 そのままでは確認 4 を満たさない
- ONNX Runtime のビルドには、C ランタイムを静的に入れる `--enable_msvc_static_runtime` と、使用状況の送信を外す `--no_telemetry` がある。 このため、自前でビルドした DLL を確かめる対象とする
- 1.31.1 の WebGPU の設定には、GPU を番号で指定する `adapterIndex` がある

## 「実装計画で決めること」への答え

- 確認に使うコードの置き場所と引き継ぎ: リポジトリの隣の `202612_rust_mixhelper-f247` フォルダに置く。 f224 がマージされるまで消さない。 中身と使い方をそのフォルダの `README.md` に書き、計算と GPU の指定で分かったことは ADR に書いて f224 に引き継ぐ
- 使う曲: 曲はどれでもよい (見直しの設計の素材の表)。 ユーザーの曲を 1 曲使う。 用意を待つ間は、CC BY の公開曲で先に測り、手順が正しいことを確かめる
- Python 版の結果の作り直し方: 試用と同じ onnxruntime-webgpu 1.27.0 を使い、f224 の `### 音の計算` の手順を numpy で書く。 Rust の試作とコードを共有しない
- 差を測る前にそろえるもの: 入力は同じ 44.1 kHz ステレオの 32 bit float の WAV とし、レートの変換を含めない。 出力も 32 bit float の WAV とし、16 bit に丸めない。 進みは 区間の長さ ÷ 1.1 の切り捨て (蒸留版 440,599、本家版 320,727)、重みを掛ける幅は 区間の長さ ÷ 10 の切り捨て (48,465、35,280) とする。 出力は入力と同じフレーム数にそろえ、位置をずらさずに全体の RMS を比べる
- Visual C++ のランタイムがないことを確かめる方法: 始める前に、System32 と PATH の全フォルダで `vcruntime140*.dll` と `msvcp140*.dll` を探し、レジストリの `HKLM\SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes` も見て、結果を残す。 動かした後に、プロセスが読み込んだモジュールの一覧でも確かめる
- ADR の分け方: 1 つにまとめる (0058。 先に使われたら次の番号)。 実行の方式、版、DLL の条件は互いに支え合う 1 つの決定だからである

## Review Focus

- モデルの出力の全体が 0 や非有限なのに、差の計算だけが合格になる → 比べる前に、両方の RMS が 0 でなく有限であることを確かめる (Task 1)
- 位置が 1 サンプルずれているのに気付かない → 恒等のマスクで入力に戻ることを確かめる (Task 1)
- GPU を指定したのに、CPU や別の GPU で動いていて気付かない → プロセスの GPU メモリを GPU ごとに測る (Task 2)
- 開発用の PC にだけある DLL に頼っている → 読み込んだモジュールの場所を一覧にする (Task 3)
- 文書に手元のパスや曲名が残る → コミットの前に差分を検索する (Task 4)

### Task 1: 試作と Python 版で、数値の差を測る

**Files:** リポジトリの変更なし (作業ツリーの外だけ)

- [ ] **Step 1:** Python 版 `ref/separate.py --model <distilled|full> --device <cpu|gpu> <入力 WAV> <出力 WAV>` を作る
- [ ] **Step 2:** Rust の試作 `proto` を作る。 コマンドは `separate --model --device --adapter-index --ort-dll --model-dir <入力> <出力>`、`adapters`、`identity <入力> <出力>`。 ort は `default-features = false`、`load-dynamic` と `api-31` を使う
- [ ] **Step 3:** テストを書いて通す。 恒等の計算で、入力との差が全サンプルで 1e-4 以下。 1 区間より短い曲と、区間の継ぎ目を含む曲の両方で確かめる
- [ ] **Step 4:** 比べる `ref/compare.py` を作る。 出すのは `20*log10(rms(python)/rms(rust-python))` で、40.0 以上なら合格とする。 RMS が 0 か非有限、またはフレーム数が違えば失敗とする
- [ ] **Step 5:** 蒸留版の CPU どうし、蒸留版の GPU どうし、本家版の GPU どうしを測る。 時間と GPU のメモリも残す

### Task 2: GPU の名指しと、CPU への切り替わりの検出

**Files:** リポジトリの変更なし

- [ ] **Step 1:** DXGI の GPU の一覧 (名前、LUID、専用メモリ、ソフトウェアか) と、`adapterIndex` の番号の対応を調べる
- [ ] **Step 2:** 番号を変えて動かし、`IDXGIAdapter3::QueryVideoMemoryInfo` の使用量が、指定した GPU でだけ増えることを確かめる。 GPU が 1 つの PC では、ソフトウェアの GPU (WARP) を 2 つ目として使えるかも試す
- [ ] **Step 3:** 範囲外の番号、GPU の部品がない DLL、`session.disable_cpu_ep_fallback` の 3 つで、CPU に替わる前に失敗として分かることを確かめる。 正常なときに誤って失敗にならないことも確かめる

### Task 3: DLL の依存、再配布、パスの埋め込み

**Files:** リポジトリの変更なし

- [ ] **Step 1:** 配る DLL の読み込みの表に、Visual C++ のランタイムがないことを確かめる
- [ ] **Step 2:** `<ドライブ>:\Users\` の形のパスを、配布物の検査と同じ式で、ASCII と UTF-16 の両方について探す
- [ ] **Step 3:** DLL ごとに、許諾文の実物、再配布の条件、出典を集める。 静的に入る部品 (Dawn など) の許諾文も含める
- [ ] **Step 4:** Visual C++ のランタイムのない Windows で動かす道具一式を作り、環境の確かめの結果と合わせて残す。 環境はユーザーに用意を頼む

### Task 4: ADR と技術スタックを書く

確認 1〜6 の合否が決まってから行う。 文書だけの変更で自動テストの対象がないため、検索と検査のコマンドで確かめる。

**Files:**
- Create: `docs/adr/0058-onnxruntime-webgpu.md`
- Modify: `docs/tech-stack.md` (主要ライブラリの表の ort の行、独自の条件の DLL があれば `## ライセンス`)

- [ ] **Step 1:** ADR の書き方の 6 項目に加え、f247 の `### ADR` の 5 項目を書く。 確かめていないことも書く
- [ ] **Step 2:** `docs/tech-stack.md` の「GPUは DirectML を第一候補とする」を、WebGPU を使う形に直す。 `## ライセンス` に、独自の条件の DLL の例外を足す
- [ ] **Step 3:** `git diff origin/main --stat` で `docs/` だけであること、`pwsh scripts/check-adr.ps1` が `True` で終わること、差分に手元のパスと曲名がないことを確かめる
- [ ] **Step 4:** `docs: 分離の実行方式の ADR を追加する (#511)` でコミットする
