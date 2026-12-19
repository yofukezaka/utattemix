//! symphonia による FLAC・MP3・OGG Vorbis のデコード。
//!
//! 形式は内容で判定する (`Hint` に拡張子を与えない)。 デコーダーがエラーを返したパケットが 1 つでもあれば、
//! 壊れたパケットを飛ばさずに `Corrupt` で止める。 MP3 の LAME/Xing ヘッダーの遅延とパディングは、
//! `AudioDecoderOptions::gapless` (既定で true。 明示的に有効にする) でデコーダーが除く。
//! 使った API の確認先は `docs/adr/0003-decoder-symphonia.md` にある。

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use symphonia::core::codecs::audio::well_known::{CODEC_ID_FLAC, CODEC_ID_MP3, CODEC_ID_VORBIS};
use symphonia::core::codecs::audio::{AudioCodecId, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::well_known::{FORMAT_ID_FLAC, FORMAT_ID_MP3, FORMAT_ID_OGG};
use symphonia::core::formats::{FormatId, FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Duration;

use crate::decode::{AudioFormat, DecodeSink, ReadSeek};
use crate::error::DecodeError;
use crate::mp3_header::{
    FrameCountHeader, drops_trim_end, expected_length, read_frame_count_header,
};
use crate::ogg_scan::{OggVerdict, ScanError, scan_ogg_pages_checked};

/// 読み取りの状態。 `Source` と呼び出し側で共有する。
#[derive(Default)]
struct SharedState {
    /// 元ファイルの読み取り位置。 `Source` が `read` と `seek` のたびに更新する。
    position: AtomicU64,
    /// 元ファイルの読み取りと位置の移動で起きた、`Interrupted` 以外のエラーのうち最初のもの。
    io_error: Mutex<Option<io::Error>>,
}

impl SharedState {
    fn record_error(&self, e: &io::Error) {
        if e.kind() == io::ErrorKind::Interrupted {
            return;
        }
        if let Ok(mut slot) = self.io_error.lock()
            && slot.is_none()
        {
            *slot = Some(io::Error::new(e.kind(), e.to_string()));
        }
    }

    fn take_error(&self) -> Option<io::Error> {
        self.io_error.lock().ok().and_then(|mut slot| slot.take())
    }
}

/// `ReadSeek` を symphonia の `MediaSource` にする薄い包み。 読み取り位置とエラーを記録する。
struct Source<'a> {
    inner: &'a mut dyn ReadSeek,
    len: u64,
    state: Arc<SharedState>,
}

impl Read for Source<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.inner.read(buf) {
            Ok(n) => {
                self.state.position.fetch_add(n as u64, Ordering::Relaxed);
                Ok(n)
            }
            Err(e) => {
                self.state.record_error(&e);
                Err(e)
            }
        }
    }
}

impl Seek for Source<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match self.inner.seek(pos) {
            Ok(p) => {
                self.state.position.store(p, Ordering::Relaxed);
                Ok(p)
            }
            Err(e) => {
                self.state.record_error(&e);
                Err(e)
            }
        }
    }
}

impl MediaSource for Source<'_> {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

/// 受け付けるコンテナとコーデックの組。 OGG Vorbis、MP3、FLAC (ネイティブ) だけを読む。
/// Ogg コンテナの FLAC や Opus など、symphonia が読めてもこの組にないものは対応しない形式とする。
fn is_supported_pair(container: FormatId, codec: AudioCodecId) -> bool {
    (container == FORMAT_ID_OGG && codec == CODEC_ID_VORBIS)
        || (container == FORMAT_ID_MP3 && codec == CODEC_ID_MP3)
        || (container == FORMAT_ID_FLAC && codec == CODEC_ID_FLAC)
}

/// 形式を判定する段階 (probe とデコーダーの作成) のエラーを `DecodeError` にする。
/// 元ファイルの読み取りのエラーがあればそれを優先する。 内容が壊れていれば `Corrupt`、
/// ほかは (ファイルの終わりに達したものを含め) 対応しない形式として `Unsupported`。
fn map_probe_error(e: &Error, state: &SharedState) -> DecodeError {
    if let Some(io_error) = state.take_error() {
        return DecodeError::Io(io_error);
    }
    match e {
        Error::DecodeError(_) => DecodeError::Corrupt,
        _ => DecodeError::Unsupported,
    }
}

/// デコードの途中のエラーを `DecodeError` にする。 元ファイルの読み取りのエラーは `Io`、それ以外はすべて `Corrupt`。
fn map_decode_error(state: &SharedState) -> DecodeError {
    match state.take_error() {
        Some(io_error) => DecodeError::Io(io_error),
        None => DecodeError::Corrupt,
    }
}

/// MP3 の、ヘッダーの長さより読み込まれた長さが短くてもよい上限 (サンプル数)。
/// 差がこれを超えると `Corrupt`。 1152 は MPEG のバージョン (1 フレームのサンプル数) によらず固定する。
const MAX_MP3_SHORTFALL_FRAMES: u64 = 1152;

/// FLAC のデコードの途中と終わりの判定。 パケットの時刻の連続性と、デコードした総フレーム数を確かめる。
///
/// 欠けたフレームは時刻の飛びとして、末尾の切れは総フレーム数の不足として見える。
/// STREAMINFO の総サンプル数が 0 (`Track::num_frames` が `None`) のときは総フレーム数を比べない。
/// 使った API の確認先は `docs/superpowers/specs/2026-12-10-f011-corrupt-flac-ogg-detection.md` の
/// `### symphonia の挙動の確認` にある。
struct FlacCheck {
    /// STREAMINFO の総サンプル数。
    expected_frames: Option<u64>,
    /// 次のパケットの始まりの時刻。 先頭のパケットは 0 から始まることを確かめる。
    next_pts: i64,
    /// デコードした総フレーム数。
    decoded_frames: u64,
}

impl FlacCheck {
    fn new(expected_frames: Option<u64>) -> FlacCheck {
        FlacCheck {
            expected_frames,
            next_pts: 0,
            decoded_frames: 0,
        }
    }

    /// パケットの始まりが、前のパケットの終わり (先頭は 0) と一致することを確かめる。
    fn check_packet(&mut self, pts: i64, dur: u64) -> Result<(), DecodeError> {
        if pts != self.next_pts {
            return Err(DecodeError::Corrupt);
        }
        self.next_pts = i64::try_from(dur)
            .ok()
            .and_then(|dur| pts.checked_add(dur))
            .ok_or(DecodeError::Corrupt)?;
        Ok(())
    }

    /// デコードしたサンプル数 (全チャンネルの合計) をフレーム数にして足す。
    fn add_decoded(&mut self, interleaved_samples: usize, channels: usize) {
        self.decoded_frames += (interleaved_samples / channels) as u64;
    }

    /// パケットを返し終えた後に、総フレーム数がヘッダーと一致することを確かめる。
    fn finish(&self) -> Result<(), DecodeError> {
        match self.expected_frames {
            Some(expected) if expected != self.decoded_frames => Err(DecodeError::Corrupt),
            _ => Ok(()),
        }
    }
}

/// `start` から形式を判定する (probe)。 読み取りの状態は新しく作って返す。
/// 失敗しても `src` の借用は返ってくる (symphonia が入力を手放すため)。
fn open_format<'a>(
    src: &'a mut dyn ReadSeek,
    len: u64,
    start: u64,
) -> (Result<Box<dyn FormatReader + 'a>, Error>, Arc<SharedState>) {
    let state = Arc::new(SharedState::default());
    state.position.store(start, Ordering::Relaxed);
    let source = Source {
        inner: src,
        len,
        state: Arc::clone(&state),
    };
    let stream = MediaSourceStream::new(Box::new(source), Default::default());

    // 拡張子のヒントは与えない。 内容で判定する
    let hint = Hint::new();
    let probed = symphonia::default::get_probe().probe(
        &hint,
        stream,
        FormatOptions::default(),
        MetadataOptions::default(),
    );
    (probed, state)
}

/// 位置 0 から Ogg のページを走査する。 読み取りのエラーは `DecodeError::Io`。
/// 走査は進捗に数えない。 元ファイルを読む操作の前ごとに `sink.check_cancel` を呼び、キャンセルなら
/// `DecodeError::Sink(SinkError::Cancelled)` を返す。 走査の後の読み位置は呼び出し側が戻す。
fn scan_verdict(
    src: &mut dyn ReadSeek,
    sink: &mut dyn DecodeSink,
) -> Result<OggVerdict, DecodeError> {
    src.seek(SeekFrom::Start(0))?;
    scan_ogg_pages_checked(src, &mut || sink.check_cancel()).map_err(|error| match error {
        ScanError::Io(error) => DecodeError::Io(error),
        ScanError::Sink(error) => DecodeError::Sink(error),
    })
}

/// 先頭に置いた `src` からデコードする。 WAV 以外 (FLAC・MP3・OGG Vorbis) のための入口。
///
/// probe がコンテナを Ogg と判定したときと、probe が失敗したときは、デコードの前に Ogg のページを走査する。
/// 壊れていれば `Corrupt` を返す (コンテナとコーデックの組の確かめと `sink.format` より前)。
/// 走査の途中でキャンセルが要求されたら (`sink.check_cancel` が `Err`)、`DecodeError::Sink` で返す。
/// probe が Ogg 以外 (FLAC・MP3) と判定したときは走査しない。
///
/// probe がコンテナを MP3 と判定したときは、デコードの前に最初のフレームの総フレーム数のヘッダー (Xing/Info・VBRI) を
/// 元ファイルから判定し、読み位置を戻して probe をやり直す。 ヘッダーがあり、`Track::num_frames` と食い違わないときだけ、
/// パケットを返し終えた時点で、読み込まれた長さがヘッダーの長さより 1152 サンプルを超えて短ければ `Corrupt` を返す。
/// この判定では `sink.check_cancel` を呼ばない (f025 の C9: MP3 では `check_cancel` を呼ばない)。
/// 判定が「ない」のとき、または「ある」で `Track::num_frames` と食い違うときは、パケットの末尾のトリム (`trim_end`) を 0 にして、
/// symphonia の見積もりの長さで末尾を切らずに最後のフレームまで読む (f093。 `drops_trim_end`)。 先頭のトリムは変えない。
/// 対応しない形式、対応しないコーデック、チャンネル数 0 は、`sink.format` を呼ぶ前に `Unsupported` を返す。
pub(crate) fn decode_symphonia(
    src: &mut dyn ReadSeek,
    len: u64,
    sink: &mut dyn DecodeSink,
) -> Result<AudioFormat, DecodeError> {
    let start = src.stream_position()?;
    let (probed, mut state) = open_format(&mut *src, len, start);
    // 入力を走査に使う経路では、その前に `format` を `drop` して借用を手放す
    let probe_error = probed.as_ref().err().map(|e| map_probe_error(e, &state));
    let format = probed.ok();
    let is_ogg = format
        .as_ref()
        .is_some_and(|f| f.format_info().format == FORMAT_ID_OGG);
    if let Some(mapped) = probe_error {
        // probe の失敗。 読み取りのエラーはそのまま返し、ほかは走査で壊れていれば `Corrupt` にする
        drop(format);
        if matches!(mapped, DecodeError::Io(_)) {
            return Err(mapped);
        }
        return match scan_verdict(src, sink)? {
            OggVerdict::Corrupt => Err(DecodeError::Corrupt),
            OggVerdict::Intact => Err(mapped),
        };
    }
    let is_mp3 = format
        .as_ref()
        .is_some_and(|f| f.format_info().format == FORMAT_ID_MP3);
    let mut frame_count_header = FrameCountHeader::Undeterminable;
    let mut format = if is_ogg || is_mp3 {
        // 走査と判定のために入力の借用を手放し、壊れていなければ新しい読み取りの状態で probe をやり直す
        drop(format);
        if is_ogg && scan_verdict(src, sink)? == OggVerdict::Corrupt {
            return Err(DecodeError::Corrupt);
        }
        if is_mp3 {
            // f025 の C9: probe が MP3 と判定する入力では `check_cancel` を呼ばない。 判定で読む範囲は、symphonia の
            // probe と MP3 のリーダーが開くときに読む範囲と同じで、symphonia もその間 `check_cancel` を呼ばないため、
            // 何もしない確かめを渡す
            frame_count_header = read_frame_count_header(src, start, &mut || Ok(()))?;
        }
        src.seek(SeekFrom::Start(start))?;
        let (reprobed, new_state) = open_format(&mut *src, len, start);
        state = new_state;
        reprobed.map_err(|e| map_probe_error(&e, &state))?
    } else {
        // probe が成功していれば `format` は `Some`。 `None` は上の `probe_error` で返し済み
        format.ok_or(DecodeError::Unsupported)?
    };

    let container = format.format_info().format;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(DecodeError::Unsupported)?;
    let track_id = track.id;
    let expected_frames = track.num_frames;
    // MP3 は、総フレーム数のヘッダーがあり `Track::num_frames` と食い違わないときだけ、長さを比べる
    let mp3_expected_frames = if container == FORMAT_ID_MP3 {
        expected_length(
            &frame_count_header,
            track.num_frames,
            track.delay,
            track.padding,
        )
    } else {
        None
    };
    // MP3 で、総フレーム数のヘッダーがない、またはヘッダーと `Track::num_frames` が食い違うときは、symphonia が
    // `Track::num_frames` から求めるパケットの末尾のトリム (`Packet::trim_end`) を外す。 見積もりが実際より短いと
    // 末尾を切ってしまうため。 先頭のトリム (`trim_start`) は外さない
    let drop_trim_end = container == FORMAT_ID_MP3
        && drops_trim_end(
            &frame_count_header,
            track.num_frames,
            track.delay,
            track.padding,
        );
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or(DecodeError::Unsupported)?;
    // コンテナとコーデックの組の検査。 format を呼ぶ前、デコーダーを作る前に行う
    if !is_supported_pair(container, params.codec) {
        return Err(DecodeError::Unsupported);
    }
    let sample_rate = params.sample_rate.ok_or(DecodeError::Unsupported)?;
    let channel_count = params
        .channels
        .as_ref()
        .map(|c| c.count())
        .ok_or(DecodeError::Unsupported)?;
    // チャンネル数 0 は format の前に弾く。 u16 に収まらない数は 3 以上として扱う (検査は sink が行う)
    if channel_count == 0 {
        return Err(DecodeError::Unsupported);
    }
    let audio_format = AudioFormat {
        sample_rate,
        channels: u16::try_from(channel_count).unwrap_or(u16::MAX),
    };

    // gapless: LAME/Xing ヘッダーのエンコーダーの遅延とパディングを除く
    let decoder_options = AudioDecoderOptions::default().gapless(true);
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &decoder_options)
        .map_err(|e| map_probe_error(&e, &state))?;

    sink.format(audio_format)?;

    // FLAC のときだけ、時刻の連続性と総フレーム数を確かめる
    let mut flac_check = (container == FORMAT_ID_FLAC).then(|| FlacCheck::new(expected_frames));
    // gapless のトリムの後にデコーダーが出したフレーム数 (MP3 の長さの比較に使う)
    let mut decoded_frames: u64 = 0;
    let mut interleaved: Vec<f32> = Vec::new();
    let mut reported: u64 = 0;
    loop {
        let mut packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(_) => return Err(map_decode_error(&state)),
        };
        if packet.track_id != track_id {
            continue;
        }
        if drop_trim_end {
            packet.trim_end = Duration::ZERO;
        }
        if let Some(check) = flac_check.as_mut() {
            check.check_packet(packet.pts.get(), packet.dur.get())?;
        }
        let decoded = decoder
            .decode(&packet)
            .map_err(|_| map_decode_error(&state))?;
        // 途中でサンプルレートやチャンネル数が変わるファイルは扱わない
        if decoded.spec().rate() != sample_rate
            || decoded.spec().channels().count() != channel_count
        {
            return Err(DecodeError::Corrupt);
        }
        let sample_count = decoded.samples_interleaved();
        if let Some(check) = flac_check.as_mut() {
            check.add_decoded(sample_count, channel_count);
        }
        decoded_frames += (sample_count / channel_count) as u64;
        if sample_count == 0 {
            continue;
        }
        interleaved.resize(sample_count, 0.0);
        decoded.copy_to_slice_interleaved(&mut interleaved[..]);
        // 元ファイルの読み取り位置。 減らさず、ファイルの長さを超えない
        reported = reported.max(state.position.load(Ordering::Relaxed).min(len));
        sink.samples(&interleaved, reported)?;
    }
    if let Some(check) = &flac_check {
        check.finish()?;
    }
    if let Some(expected) = mp3_expected_frames
        && expected.saturating_sub(decoded_frames) > MAX_MP3_SHORTFALL_FRAMES
    {
        return Err(DecodeError::Corrupt);
    }
    Ok(audio_format)
}
