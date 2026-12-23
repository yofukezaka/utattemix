# f166: クレートの構成図の訂正 (feature doc)

- 日付: 2026-12-23
- design doc: [2026-12-23-resampler-limit-and-crate-diagram-design.md](2026-12-23-resampler-limit-and-crate-diagram-design.md)
- 対象: `docs/tech-spec.md` の `## 全体構成` だけ
- 依存: なし
- Issue: #317

## 目的

構成図を実際のクレートの依存に合わせ、図を見た設計の判断を誤らせないようにする。

## 割り当てた合意要件

合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 1. 構成図を実際の依存に合わせる | `### 図`、`### 変えないもの` | 対象外 (文書だけ) | D1〜D3 |

## 実装範囲

### 図

図を次の内容に直す。 各 `Cargo.toml` の `[dependencies]` で確かめた依存である。

```text
vox-app（GUI）
  └─ vox-core（編集セッション・Undo/Redo・ジョブ管理・GUI向けAPI） ── vox-separator（未作成。別プロセス）
       ├─ vox-analysis → vox-dsp、vox-model
       ├─ vox-render   → vox-dsp、vox-model
       ├─ vox-engine   → vox-dsp、vox-model
       ├─ vox-io       → vox-model
       └─ vox-model
```

図の読み方として、「→」の右は、そのクレートが `[dependencies]` に持つワークスペースのクレートであること、枝の下も、上のクレートが `[dependencies]` に持つクレートであること (未作成の vox-separator を除く) を、1 行で添える。

vox-core の vox-dsp と、vox-app の vox-render は、`[dev-dependencies]` だけの依存なので描かない。 vox-testkit は、今の説明のとおり描かない。

### 変えないもの

- `## クレート構成` の表と、その下の項目 (`StreamResampler` の項目は f165 が直す)。 表の vox-core の「上記すべて」は、依存してよい範囲を示し、図は実際の依存を示すので、vox-core の行に vox-dsp がなくても食い違いではない
- コードと `Cargo.toml`

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| D1 | 図に、vox-io から vox-dsp への依存が描かれていない | なし | 1 |
| D2 | 図の依存が、各 `Cargo.toml` の `[dependencies]` にあるワークスペースのクレートと、過不足なく合っている (未作成の vox-separator を除く) | なし | 1 |
| D3 | 図の依存が、`## クレート構成` の表の「依存してよいもの」の範囲に収まる。 変更が `docs/tech-spec.md` の `## 全体構成` だけである | なし | 1 |

## 受け入れ条件

1. `## 検証項目` の D1〜D3 をすべて満たす

## 実装計画で決めること

なし

## 範囲外

- クレートの依存の変更
- `docs/tech-spec.md` のほかの節の変更
