//! ミキサー。全トラックのセグメントを足し合わせる。

use crate::resample::ResamplerBank;
use crate::snapshot::{
    CompareRoute, StreamLayer, TrackInput, TrackMix, TrackPlayback, uncorrected_is_silent,
};
use vox_dsp::ResampleError;

/// 再生中の切り替え (クロスフェード) の間に、ミキサーとリサンプラーの置き場へ渡す古いスナップショットの見え方。
#[derive(Clone, Copy)]
pub(crate) struct SwitchView<'a> {
    /// 古いスナップショットのトラック。
    pub(crate) previous: &'a [TrackPlayback],
    /// 切り替えの始まりから混ぜた出力のフレーム数。
    pub(crate) elapsed: u64,
    /// 切り替えの長さ (出力のフレーム数)。
    pub(crate) length: u64,
}

/// 1 つの流れの出力への足し方。 リサンプルの後 (出力のサンプルレート) の左右の値を、どのチャンネルへ足すか。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LayerRoute {
    /// 左右をそのまま、それぞれのチャンネルへ。 (`Off` と `Overlay` のトラック。)
    Stereo,
    /// 左右を平均して (`(左 + 右) × 0.5`)、左のチャンネルだけへ。 (`Split` の補正前の流れ。)
    Left,
    /// 左右を平均して (`(左 + 右) × 0.5`)、右のチャンネルだけへ。 (`Split` の補正後の流れ。)
    Right,
}

impl LayerRoute {
    /// トラック `track` の流れ `layer` の足し方。
    pub(crate) fn of(track: &TrackPlayback, layer: StreamLayer) -> Self {
        match (track.compare, layer) {
            (CompareRoute::Split, StreamLayer::Uncorrected) => LayerRoute::Left,
            (CompareRoute::Split, StreamLayer::Corrected) => LayerRoute::Right,
            _ => LayerRoute::Stereo,
        }
    }

    /// 係数を掛ける前の (左, 右) の値を、係数 `gains` (左, 右) を掛けて、出力の 1 フレーム `frame` に足す。
    /// `Stereo` は今までと同じ足し算 (ほかの足し方の項を混ぜない)。 メモリの確保はしない。
    #[inline]
    pub(crate) fn add(self, frame: &mut [f32; 2], values: (f32, f32), gains: (f32, f32)) {
        match self {
            LayerRoute::Stereo => {
                frame[0] += values.0 * gains.0;
                frame[1] += values.1 * gains.1;
            }
            LayerRoute::Left => frame[0] += (values.0 + values.1) * 0.5 * gains.0,
            LayerRoute::Right => frame[1] += (values.0 + values.1) * 0.5 * gains.1,
        }
    }
}

/// 切り替えの間の、1 つの流れの片側 (古い方か新しい方) の足し方。 足し方と、その側の係数 (左, 右)。
#[derive(Clone, Copy)]
pub(crate) struct Side {
    pub(crate) route: LayerRoute,
    pub(crate) gains: (f32, f32),
}

impl Side {
    /// トラック `track` の流れ `layer` の足し方と係数。
    pub(crate) fn of(track: &TrackPlayback, layer: StreamLayer) -> Self {
        Self {
            route: LayerRoute::of(track, layer),
            gains: (track.mix.left_gain, track.mix.right_gain),
        }
    }
}

/// 切り替えの間の、トラックと組になる古いトラック (切り替えを始めた時点の古いスナップショットのもの)。
/// 切り替えがなければ、組になるトラックがなければ `None`。
pub(crate) fn paired_previous<'a>(
    track: &TrackPlayback,
    switch: Option<SwitchView<'a>>,
) -> Option<(SwitchView<'a>, &'a TrackPlayback)> {
    let switch = switch?;
    switch
        .previous
        .iter()
        .find(|old| track.pairs_with(old))
        .map(|old| (switch, old))
}

/// 流れの出力の形か、流れの有無が変わる切り替えの、1 フレーム分を `frame` に足す。 古い側 `old` と新しい側 `new` は
/// (足し方と係数, その側の (左, 右) の値)。 古い側は古い形と古い係数で足して `1 − r` 倍、新しい側は新しい形と
/// 新しい係数で足して `r` 倍 (r = `passed` ÷ `length`)。 `passed` が 0 のフレームは古い側そのもの、`length` 以上は
/// 新しい側そのもの (端の値を線形の式に任せない)。 側がなければ (流れが現れる・消える) その側は足さない。
/// メモリの確保はしない。
#[inline]
pub(crate) fn add_route_switched(
    frame: &mut [f32; 2],
    old: Option<(Side, (f32, f32))>,
    new: Option<(Side, (f32, f32))>,
    passed: u64,
    length: u64,
) {
    if passed == 0 {
        if let Some((side, values)) = old {
            side.route.add(frame, values, side.gains);
        }
        return;
    }
    if passed >= length {
        if let Some((side, values)) = new {
            side.route.add(frame, values, side.gains);
        }
        return;
    }
    let ratio = passed as f32 / length as f32;
    let keep = 1.0 - ratio;
    for (part, weight) in [(old, keep), (new, ratio)] {
        if let Some((side, values)) = part {
            side.route.add(
                frame,
                values,
                (side.gains.0 * weight, side.gains.1 * weight),
            );
        }
    }
}

/// 全トラックを足し合わせる。出力は 2 チャンネルのインターリーブ。
///
/// 各トラックには、開始位置補正とフェード (リサンプルの前。 トラックのサンプルレートのサンプルに当てる)
/// と、音量・パン・ミュート・ソロの係数 (リサンプルの後。 出力のサンプルレート) を当てる。
/// トラックのサンプルレートが出力と同じトラックは、セグメントの列のサンプルを足す。レートが違う
/// トラックは、`ResamplerBank` のリサンプラーを通した値を足す。既定の係数 (`TrackMix::UNITY`) では、
/// 設定を持たないときと同じ出力になる。
pub struct Mixer {
    output_rate: u32,
}

impl Mixer {
    pub fn new(output_rate: u32) -> Self {
        Self { output_rate }
    }

    /// 出力のフレーム番号 `from` から `out.len() / 2` フレームを `out` に書く。
    /// リサンプラーに必要な入力が入力のバッファに収まらなければ `Err` (`out` の内容は使えない)。
    pub(crate) fn mix(
        &mut self,
        bank: &mut ResamplerBank,
        tracks: &[TrackPlayback],
        switch: Option<SwitchView<'_>>,
        from: u64,
        out: &mut [f32],
    ) -> Result<(), ResampleError> {
        // 足し合わせの初期値は -0.0。-0.0 + x は x とビット単位で一致する。
        out.fill(-0.0);
        for track in tracks {
            self.add_track(bank, track, switch, from, out)?;
        }
        Ok(())
    }

    /// 1 トラック分を足す。切り詰めない。 補正後の流れを今までと同じ経路で足し、出力の形が `Off` でなければ、
    /// 続けて補正前の流れを足す (`Off` のトラックは、補正前の流れの経路に入らない)。 古い形が補正前の流れを
    /// 鳴らしていた切り替えの間は、新しい形が `Off` でも、消えていく補正前の流れを足す。
    fn add_track(
        &mut self,
        bank: &mut ResamplerBank,
        track: &TrackPlayback,
        switch: Option<SwitchView<'_>>,
        from: u64,
        out: &mut [f32],
    ) -> Result<(), ResampleError> {
        self.add_layer(bank, track, StreamLayer::Corrected, switch, from, out)?;
        let fading_out = paired_previous(track, switch).is_some_and(|(switch, old)| {
            switch.elapsed < switch.length && old.has_layer(StreamLayer::Uncorrected)
        });
        if track.has_layer(StreamLayer::Uncorrected) || fading_out {
            self.add_layer(bank, track, StreamLayer::Uncorrected, switch, from, out)?;
        }
        Ok(())
    }

    /// トラックの流れ `layer` を足す。 係数と開始位置補正とフェードは、どちらの流れもトラックのもの。
    fn add_layer(
        &mut self,
        bank: &mut ResamplerBank,
        track: &TrackPlayback,
        layer: StreamLayer,
        switch: Option<SwitchView<'_>>,
        from: u64,
        out: &mut [f32],
    ) -> Result<(), ResampleError> {
        // リサンプルが要るトラック (レートが違うトラック) は、リサンプラーを通す。
        if track.sample_rate() != self.output_rate {
            return bank.mix_track(track, layer, switch, from, out);
        }
        // 新しいトラックがこの流れを鳴らさないとき (補正前の流れが消えていく切り替え) は、新しい側の入力がない。
        let new_has = track.has_layer(layer);
        let input = if new_has {
            let Some(input) = track.layer_input(layer) else {
                return Ok(());
            };
            Some(input)
        } else {
            None
        };
        // 出力のレートとトラックのレートが同じなので、出力のフレームがそのまま出力時刻のフレーム。
        let end = track.end_frame(self.output_rate);
        if from >= end {
            return Ok(());
        }
        let frames = ((out.len() / 2) as u64).min(end - from) as usize;
        // 切り替えの間 (混ぜる長さの途中) で、組になる古いトラックと、それが同じ流れを持つか。
        let live =
            paired_previous(track, switch).filter(|(switch, _)| switch.elapsed < switch.length);
        let old_layer = live.filter(|(_, old)| old.has_layer(layer));
        if input.is_none() && old_layer.is_none() {
            return Ok(());
        }
        // 聞こえない補正前の流れは足さない。
        if layer == StreamLayer::Uncorrected
            && uncorrected_is_silent(new_has.then_some(track), old_layer.map(|(_, old)| old))
        {
            return Ok(());
        }
        let route = LayerRoute::of(track, layer);
        // 流れの足し方か、流れの有無が変わる切り替えか。 そうなら、古い側と新しい側を別々に足して混ぜる。
        let routes_change = live.is_some()
            && (new_has != old_layer.is_some()
                || old_layer.is_some_and(|(_, old)| LayerRoute::of(old, layer) != route));
        let mut crossfaded = 0;
        if let Some((switch, previous)) = live {
            let progress = (switch.elapsed, switch.length);
            let count = (switch.length - switch.elapsed).min(frames as u64) as usize;
            if routes_change {
                let old_side = old_layer
                    .and_then(|_| previous.layer_input(layer))
                    .map(|old_input| (old_input, Side::of(previous, layer)));
                let new_side = input.as_ref().map(|input| (input, Side::of(track, layer)));
                add_route_switched_frames(
                    old_side.as_ref().map(|(input, side)| (input, *side)),
                    new_side,
                    progress,
                    from,
                    &mut out[..count * 2],
                );
                crossfaded = count;
            } else if old_layer.is_some()
                && let Some(input) = input.as_ref()
                && let Some(old_input) = previous.layer_input(layer)
            {
                // 同じ足し方の流れは、新旧の値を混ぜてから、新しい足し方で 1 回足す。
                crossfaded = count;
                add_crossfaded(
                    input,
                    &old_input,
                    (track.mix, previous.mix),
                    progress,
                    route,
                    from,
                    &mut out[..crossfaded * 2],
                );
            }
        }
        // 切り替えのないフレーム (切り替えの後ろのフレームを含む) は、新しいものだけを足す。
        let Some(input) = input else {
            return Ok(());
        };
        let gains = (track.mix.left_gain, track.mix.right_gain);
        for (index, frame) in out
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .take(frames)
            .enumerate()
            .skip(crossfaded)
        {
            // 開始位置補正の前と、トラックの終端の後ろは足さない。
            let Some(sample) = input.index_at(from + index as u64) else {
                continue;
            };
            route.add(frame, input.frame_at(sample), gains);
        }
        Ok(())
    }
}

/// 足し方か流れの有無が変わる切り替えの間のフレームを、古い側と新しい側に分けて足す。 `out` の長さ ÷ 2 フレーム分で、
/// 出力のフレーム `from` から始まる。 `progress` は (切り替えの始まりから混ぜたフレーム数, 切り替えの長さ)。
/// 側は (入力, 足し方と係数)。 流れが現れる (消える) ときは、古い (新しい) 側がない。
fn add_route_switched_frames(
    old: Option<(&TrackInput<'_>, Side)>,
    new: Option<(&TrackInput<'_>, Side)>,
    progress: (u64, u64),
    from: u64,
    out: &mut [f32],
) {
    let (elapsed, length) = progress;
    for (k, frame) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let time = from + k as u64;
        // 開始位置補正の前と、トラックの終端の後ろは、その側を足さない。
        let read = |part: Option<(&TrackInput<'_>, Side)>| {
            part.and_then(|(input, side)| input.index_at(time).map(|at| (side, input.frame_at(at))))
        };
        add_route_switched(frame, read(old), read(new), elapsed + k as u64, length);
    }
}

/// 切り替えの間のフレームを、新旧で混ぜて足す。 `out` の長さ ÷ 2 フレーム分で、出力のフレーム `from` から始まる。
/// `mixes` は (新しい係数, 古い係数)、`progress` は (切り替えの始まりから混ぜたフレーム数, 切り替えの長さ)。
/// 混ぜた左右の値は、`route` の足し方で `out` に足す。
///
/// 経過 0 のフレームは旧のサンプルと旧の係数そのもの。 それ以外は、同じ中身のサンプルは新しいサンプル
/// そのもの、違う中身のサンプルは旧から新へ、係数も同じでなければ旧から新へ、線形に切り替える
/// (端の値を線形の式に任せない)。 経過が長さ以上のフレームは呼び出し側が新しいものだけで足す。
fn add_crossfaded(
    input: &TrackInput<'_>,
    old_input: &TrackInput<'_>,
    mixes: (TrackMix, TrackMix),
    progress: (u64, u64),
    route: LayerRoute,
    from: u64,
    out: &mut [f32],
) {
    let (mix, old_mix) = mixes;
    let (elapsed, length) = progress;
    for (k, frame) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let time = from + k as u64;
        let index = input.index_at(time);
        let old_index = old_input.index_at(time);
        // 新旧のどちらにもサンプルがないフレームは足さない (新しいものだけの経路と同じ)。
        let Some(covered) = index.or(old_index) else {
            continue;
        };
        let (left, right) = index.map_or((0.0, 0.0), |at| input.frame_at(at));
        let (old_left, old_right) = old_index.map_or((0.0, 0.0), |at| old_input.frame_at(at));
        let passed = elapsed + k as u64;
        if passed == 0 {
            route.add(
                frame,
                (old_left, old_right),
                (old_mix.left_gain, old_mix.right_gain),
            );
            continue;
        }
        let ratio = passed as f32 / length as f32;
        let keep = 1.0 - ratio;
        let (left, right) = if input.same_content_at(old_input, covered) {
            (left, right)
        } else {
            (
                old_left * keep + left * ratio,
                old_right * keep + right * ratio,
            )
        };
        route.add(frame, (left, right), gains_at(old_mix, mix, passed, length));
    }
}

/// 切り替えの始まりから `passed` フレーム目 (長さ `length`) の (左, 右) の係数。 経過 0 は旧の係数そのもの、経過が長さ以上は
/// 新しい係数そのもの。 その間は、ビット単位で同じ係数なら新しい係数、違えば旧から新へ線形に切り替えた値
/// (端の値を線形の式に任せない)。
pub(crate) fn gains_at(old: TrackMix, new: TrackMix, passed: u64, length: u64) -> (f32, f32) {
    if passed == 0 {
        return (old.left_gain, old.right_gain);
    }
    if passed >= length {
        return (new.left_gain, new.right_gain);
    }
    let ratio = passed as f32 / length as f32;
    let keep = 1.0 - ratio;
    (
        blend_gain(old.left_gain, new.left_gain, keep, ratio),
        blend_gain(old.right_gain, new.right_gain, keep, ratio),
    )
}

/// 係数が同じ (ビット単位) なら新しい係数、違えば旧から新へ線形に切り替えた値。
fn blend_gain(old: f32, new: f32, keep: f32, ratio: f32) -> f32 {
    if old.to_bits() == new.to_bits() {
        new
    } else {
        old * keep + new * ratio
    }
}
