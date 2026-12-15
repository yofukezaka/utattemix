# f078: `needs_crossfade` は、補正前の列の有無ではなく `has_layer(Uncorrected)` で見る

- 日付: 2026-12-15
- 対象: Issue #170 (f078) の実装計画の「切り替えのフェード」と A4 の `TrackPlayback::needs_crossfade`

## 選択肢

1. 実装計画の文面どおり、`uncorrected` が `Some` かどうかが違うと真にする
2. `has_layer(StreamLayer::Uncorrected)` (出力の形が `Off` でなく、`uncorrected` が `Some`) が違うと真にする

## 選んだもの

2。 出力の形 (`compare`) が違う場合も真にする (計画どおり)。

## 理由

- ミキサーが補正前の流れを足すかどうかを決めるのは `has_layer` で、`Off` のトラックに `uncorrected` が残っていても足さない (テスト `a1_an_off_track_ignores_a_stray_uncorrected_list`)。 1 だと、聞こえ方が変わらないのに 10 ms の切り替えを始め、次のスナップショットの採用を待たせる
- vox-core は `Off` のとき `uncorrected` を載せないので、vox-core が作るスナップショットでは 1 と 2 の結果は同じ。 違いが出るのは、`Off` で列だけ残したトラックのような、vox-core が作らない形のみ
- 切り替えの判定を、聞こえ方 (ミキサーが鳴らす流れ) とそろえておくと、`mix_track` と `add_layer` の判定 (`has_layer` で流れの有無を見る) と食い違わない
