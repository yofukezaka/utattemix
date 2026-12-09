# Phase 1 の design doc / feature doc で決めた値と方針

- 日付: 2026-12-09
- 対象: [2026-12-09-phase1-foundation-design.md](../superpowers/specs/2026-12-09-phase1-foundation-design.md) と f002〜f007 の feature doc

## 状況

合意要件と spec.md / tech-spec.md だけでは決まらない値・方針が、design doc / feature doc の執筆中に出た。

## ユーザーに確認して採用したもの (spec.md にないユーザーから見える挙動)

オーディオ設定の保存 (`%LOCALAPPDATA%\Utattemix\settings.json`)、未保存の変更の確認ダイアログ、ショートカットを Ctrl+Z / Ctrl+Y / Ctrl+S に限ること、停止と一時停止の違い、役割を読み込み時に決めて後から変えないこと、非表示トラックも再生すること、日本語用のシステムフォントの読み込み、ステータス表示の未保存表示、コミットメッセージの規約。 ユーザーは 9 件すべてを採用した。

## tech-spec.md から変えたもの (各 feature で ADR を書く)

| 項目 | 選択肢 | 選んだもの | 理由 |
| --- | --- | --- | --- |
| リサンプルの置き場所 | vox-dsp を作る / vox-engine に置く | vox-engine | 合意要件 2 のクレート一覧に vox-dsp がなく、Phase 1 のリサンプルは再生時の 1 回だけのため |
| デコード済み PCM キャッシュ | プロジェクトの `cache/` / アプリ全体の `%LOCALAPPDATA%\Utattemix\cache\pcm\` | アプリ全体 | プロジェクトを保存する前に読み込んだ音源もキャッシュする必要があるため |
| 自動保存の置き場所 | プロジェクトの `autosave/` / `%LOCALAPPDATA%\Utattemix\autosave\<セッション>\` | アプリ全体 | 一度も保存していないプロジェクトも復旧の対象にするため |

## 執筆時に決めた値

- 自動保存の間隔は 60 秒
- 「10 分の音源でも重くならない」は、1 フレームで読むピークの数が表示幅で決まり音源の長さによらないことで検証する
- CI で確かめる読み込みは WAV だけ。 FLAC / MP3 / OGG は ffmpeg で合成信号から入力を作る `#[ignore]` テストで確かめる。 MIT 互換で MP3 を作れるエンコーダーのクレートが見当たらないため
- Phase 1 のセグメントはクリップ全体を 1 つとする
- 範囲選択のコード上の名前は `TimeSelection` とする (glossary の `selection` = 部分適用と区別するため)
- 数値の範囲 (拡大率、音量、パン、フェード、開始位置、各パネル幅、サンプルレート、チャンネル数) は各 feature doc に記載のとおり
