//! A video attachment, decoded a frame at a time.
//!
//! Pulled by index rather than pushed: the timeline asks for the frame it is
//! about to draw, so what is held is the *compressed* samples plus one
//! decoded picture, and an unplayed video in a scrolled-past bubble costs
//! what its file costs. A whole decode up front is the same video as tens of
//! megabytes of YUV, per attachment, in a window that has no idea which of
//! them anybody will watch.
//!
//! The container above it is [`super::demux`], which is the same reader the
//! browser's decoder uses: only the decode differs, so only the decode is
//! here.
//!
//! Decode is openh264 and the YUV→RGBA conversion is `YUVSource::write_rgba8`
//! (SIMD where available), which is the pipeline Zed's livekit_client uses on
//! Linux and for the same reason: upstream GPUI has no YUV surface there, so
//! the macOS `CVPixelBuffer` route has no counterpart and the convert happens
//! on the CPU.
//!
//! The decode runs on a thread of its own. One 1080p picture costs a good part
//! of a frame and a seek replays up to a whole group of them, so done where
//! the window is drawn a drag along the seek bar stops the window. The player
//! asks for a position and reads the picture on a later poll, which is what it
//! already does with the browser's decoder.
//!
//! Nothing here writes an INFO line. Opening an attachment parses a container
//! and reads a parameter set, and every one of those numbers is derived from
//! a file somebody sent: worth having when a video will not play, and not
//! worth a dozen lines in the journal every time one is opened.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use openh264::OpenH264API;
use openh264::decoder::{DecodeOptions, DecodedYUV, Decoder, DecoderConfig, Flush};
use openh264::formats::YUVSource;
use smallvec::SmallVec;

use super::audio::VideoAudio;
use super::demux::{StreamingFrame, Track, nal_types};
use super::geometry::{
    MAX_VIDEO_PIXELS, declares_more_than, declares_unreadably, frame_byte_len, write_bgra_rotated,
};

/// A video attachment and the thread that decodes it while it plays.
pub struct StreamingVideoDecoder {
    track: Arc<Track>,
    /// Taken out of the track once, by the player that owns the sound.
    audio: Option<VideoAudio>,
    /// Held by the decode thread for as long as it lives.
    decoder: Arc<Mutex<FrameDecoder>>,
    desk: Arc<Desk>,
    /// The first picture, kept so going back to the start costs no decode.
    first: Option<StreamingFrame>,
    current: Option<StreamingFrame>,
    /// The position last asked for. Asking again is free: a picture that
    /// would not decode the first time is not tried on every poll.
    asked: Option<usize>,
}

/// Where the player leaves its wish and the decode thread its picture.
#[derive(Default)]
struct Desk {
    order: Mutex<Order>,
    changed: Condvar,
    /// Raised whenever what is being decoded stops being wanted, so a long
    /// replay ends between two samples instead of at its target.
    epoch: AtomicUsize,
}

#[derive(Default)]
struct Order {
    wanted: Option<usize>,
    done: Option<StreamingFrame>,
    /// Which thread may work here, if any. A released one finds another
    /// number, or none, and ends.
    worker: Option<u64>,
    hired: u64,
}

/// Only plain values are kept under these locks, so a panic in the thread
/// leaves nothing half written.
fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Desk {
    /// Decode what is asked for until this thread is let go.
    fn work(&self, id: u64, decoder: &Mutex<FrameDecoder>) {
        let mut decoder = held(decoder);
        loop {
            let (rank, epoch) = {
                let mut order = held(&self.order);
                loop {
                    if order.worker != Some(id) {
                        decoder.release();
                        return;
                    }
                    if let Some(rank) = order.wanted.take() {
                        break (rank, self.epoch.load(Ordering::Acquire));
                    }
                    order = self
                        .changed
                        .wait(order)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            let wanted = || self.epoch.load(Ordering::Acquire) == epoch;
            decoder.seek_to_frame(rank, &wanted);
            let mut order = held(&self.order);
            if wanted() {
                order.done.clone_from(&decoder.current_frame);
            }
        }
    }

    /// Forget what was asked for, and with `leave` the thread as well.
    fn drop_order(&self, leave: bool) {
        let mut order = held(&self.order);
        self.epoch.fetch_add(1, Ordering::AcqRel);
        order.wanted = None;
        order.done = None;
        if leave {
            order.worker = None;
        }
        self.changed.notify_all();
    }
}

impl Drop for StreamingVideoDecoder {
    fn drop(&mut self) {
        self.desk.drop_order(true);
    }
}

impl StreamingVideoDecoder {
    /// Read the container and decode the first picture. Slow, so callers run
    /// it on the background executor.
    pub fn new(mp4_data: &[u8]) -> Result<Self> {
        let mut decoder = FrameDecoder::new(mp4_data)?;
        let audio = decoder.audio.take();
        decoder.seek_to_frame(0, &|| true);
        let first = decoder.current_frame.clone();
        Ok(Self {
            track: Arc::clone(&decoder.track),
            audio,
            decoder: Arc::new(Mutex::new(decoder)),
            desk: Arc::default(),
            asked: first.as_ref().map(|frame| frame.index),
            current: first.clone(),
            first,
        })
    }

    /// Get total number of frames
    pub fn frame_count(&self) -> usize {
        self.track.frame_count()
    }

    /// Get video duration
    pub fn duration(&self) -> Duration {
        self.track.duration
    }

    /// Ask for the picture shown at `time`.
    pub fn seek(&mut self, time: Duration) {
        self.seek_to_frame(self.track.index_at(time));
    }

    /// Ask for the picture at `target_rank`, a position in presentation order.
    ///
    /// Returns having asked: [`Self::current_frame`] sees the answer later.
    /// Several asks while one is being decoded leave only the last.
    pub fn seek_to_frame(&mut self, target_rank: usize) {
        self.collect();
        if target_rank >= self.track.samples.len() || self.asked == Some(target_rank) {
            return;
        }
        self.asked = Some(target_rank);
        let mut order = held(&self.desk.order);
        order.wanted = Some(target_rank);
        if order.worker.is_none() {
            order.hired += 1;
            let id = order.hired;
            let (desk, decoder) = (Arc::clone(&self.desk), Arc::clone(&self.decoder));
            let hired = std::thread::Builder::new()
                .name("video-decode".into())
                .spawn(move || desk.work(id, &decoder));
            match hired {
                Ok(_) => order.worker = Some(id),
                Err(error) => {
                    log::warn!("no thread to decode a video on: {error}");
                    self.asked = None;
                }
            }
        }
        self.desk.changed.notify_all();
    }

    fn collect(&mut self) {
        if let Some(frame) = held(&self.desk.order).done.take() {
            self.current = Some(frame);
        }
    }

    /// Whether the picture for `time` is the one in hand.
    pub fn shows(&self, time: Duration) -> bool {
        self.current
            .as_ref()
            .is_some_and(|frame| frame.index == self.track.index_at(time))
    }

    /// Why the decoder stopped, if it has.
    ///
    /// Never: this decoder reports a refused sample where it happens and
    /// carries no failure past it. The browser's is asynchronous and does,
    /// so the player asks both and only one ever answers.
    pub fn failure(&self) -> Option<String> {
        None
    }

    /// Get current decoded frame
    pub fn current_frame(&self) -> Option<&StreamingFrame> {
        self.current.as_ref()
    }

    /// Let the thread go, and with it the conversion scratch. The codec's
    /// reference chain and the pictures in hand stay, so playing on does not
    /// decode anything again.
    pub fn release(&mut self) {
        self.collect();
        self.desk.drop_order(true);
        self.asked = self.current.as_ref().map(|frame| frame.index);
    }

    /// Back to the first picture, which is still here.
    pub fn reset(&mut self) {
        self.desk.drop_order(false);
        self.current.clone_from(&self.first);
        self.asked = self.first.as_ref().map(|frame| frame.index);
    }

    /// Take the audio data (consumes it from the decoder)
    pub fn take_audio(&mut self) -> Option<VideoAudio> {
        self.audio.take()
    }
}

/// The codec and its place in the stream, used by one thread at a time.
struct FrameDecoder {
    /// The container's video track: its samples, its parameter sets and its
    /// timing, read by the demux both targets share.
    track: Arc<Track>,
    /// The sound beside it, until the player takes it.
    audio: Option<VideoAudio>,
    /// Current decoder state
    decoder: Decoder,
    /// Index of last decoded frame (-1 if none)
    last_decoded_index: i32,
    /// The ranks of the samples fed to the codec whose pictures it still
    /// holds. It hands pictures out in the order they are shown and does not
    /// say which one it is giving, so the next one is always the smallest.
    held_back: BTreeSet<usize>,
    /// Currently decoded frame (only 1 in memory)
    current_frame: Option<StreamingFrame>,
    /// Reusable RGBA scratch the decoder writes into, kept across frames: the
    /// buffer handed to `RenderImage` is a second one, because the channel
    /// swap and the rotation both read the source while writing elsewhere.
    ///
    /// Resized when a frame's own geometry says to; see [`frame_byte_len`].
    rgba_buffer: Vec<u8>,
    /// What the last frame was, so an unchanged one reuses the buffer.
    frame_size: (usize, usize),
}

impl FrameDecoder {
    /// Create a new streaming video decoder from MP4 data
    fn new(mp4_data: &[u8]) -> Result<Self> {
        // The declared frame is bounded before the container is walked; see
        // [`Track::read`].
        let mut track = Track::read(mp4_data)?;
        let audio = track.audio.take();

        // Calculate memory savings
        let compressed_size: usize = track.samples.iter().map(|s| s.data.len()).sum();
        let pixels = track.width as usize * track.height as usize;
        let yuv_frame_size = (pixels * 3) / 2; // YUV420 = 1.5 bytes/pixel
        let bgra_frame_size = pixels * 4;
        log::debug!(
            "FrameDecoder: H.264={} KB, YUV frame={} KB (vs {} KB BGRA, {:.0}% savings)",
            compressed_size / 1024,
            yuv_frame_size / 1024,
            bgra_frame_size / 1024,
            (1.0 - yuv_frame_size as f64 / bgra_frame_size as f64) * 100.0
        );

        // The container's declaration was bounded above; this is the number
        // the decoder would actually allocate from, read before it is handed
        // one.
        if let Some((coded_width, coded_height)) =
            declares_more_than(&track.sps_pps, MAX_VIDEO_PIXELS)
        {
            return Err(anyhow!(
                "Coded video dimensions out of range: {}x{}",
                coded_width,
                coded_height
            ));
        }
        if declares_unreadably(&track.sps_pps) {
            return Err(anyhow!("Coded video dimensions could not be read"));
        }

        // Create decoder
        let decoder = codec().context("Failed to create H.264 decoder")?;

        Ok(Self {
            track: Arc::new(track),
            audio,
            decoder,
            last_decoded_index: -1,
            held_back: BTreeSet::new(),
            current_frame: None,
            // Sized by the first frame that arrives, from its own geometry.
            rgba_buffer: Vec::new(),
            frame_size: (0, 0),
        })
    }

    /// Decode what the picture at `target_rank` needs, and keep that picture.
    ///
    /// `target_rank` is a position in presentation order — what the player
    /// and the scrubber count in — while the samples are walked in decode
    /// order. The two agree on a baseline stream and part company on one with
    /// B-frames, so the target is translated once here and the walk below is
    /// the only thing that counts in decode indices.
    ///
    /// `wanted` is asked before every sample: once it says no, the walk ends
    /// where it is and the next one goes on from there.
    fn seek_to_frame(&mut self, target_rank: usize, wanted: &dyn Fn() -> bool) {
        if target_rank >= self.track.samples.len() {
            return;
        }

        // If we're already at this frame, no need to decode
        if let Some(ref frame) = self.current_frame
            && frame.index == target_rank
        {
            return;
        }

        // The least the walk has to reach: by then every picture shown up to
        // this one has been fed. The codec may want to see a few more before
        // it is sure of the order and hands this one out.
        let target_index = self.track.decode_through(target_rank);

        // Determine where to start decoding from
        let next = (self.last_decoded_index + 1) as usize;
        let keyframe = self.track.keyframe_for(target_rank);
        // A picture coded behind the cursor is still ahead while the codec
        // holds it, which is every B-frame of ordinary forward playback.
        let ahead = self.held_back.contains(&target_rank)
            || self.track.decode_index_of(target_rank) >= next;
        let start_index = if ahead && keyframe <= next {
            // Moving forward - continue from where we are
            next
        } else {
            // Backwards, or so far ahead that a later keyframe lies between:
            // two minutes on, walking there would decode every picture of
            // those two minutes. The decoder's state is no use, so it is
            // rebuilt — but from the keyframe the target is coded against rather than from
            // the start of the file. Each sample already knows whether it is
            // one; nothing asked. Dragging into the middle of three minutes at
            // thirty frames a second re-decoded about 2700 frames.
            self.reset_decoder();
            keyframe
        };

        for idx in start_index..self.track.samples.len() {
            if !wanted() {
                return;
            }
            self.decode_frame(idx, target_rank);
            if idx >= target_index && !self.held_back.contains(&target_rank) {
                return;
            }
            if idx >= target_index + HELD_AT_MOST {
                break;
            }
        }
        self.drain_to(target_rank);
    }

    /// Have the codec hand out what it holds, up to the picture at `rank`.
    ///
    /// Only where no sample is left to push it out: openh264 never takes back
    /// the buffer of a picture handed out this way, and after a handful of
    /// them it has none left to decode into.
    fn drain_to(&mut self, rank: usize) {
        while self
            .held_back
            .first()
            .is_some_and(|&held_back| held_back <= rank)
        {
            let flush = DecodeOptions::new().flush_after_decode(Flush::Flush);
            match self.decoder.decode_with_options(&[], flush) {
                Ok(Some(yuv)) => {
                    if self.held_back.pop_first() == Some(rank)
                        && let Some(frame) = picture(
                            &self.track,
                            &yuv,
                            rank,
                            &mut self.rgba_buffer,
                            &mut self.frame_size,
                        )
                    {
                        self.current_frame = Some(frame);
                    }
                }
                // It holds nothing: a sample it took gave no picture.
                Ok(None) => self.held_back.clear(),
                Err(error) => {
                    log::debug!("a held picture was not handed out: {error}");
                    self.held_back.clear();
                }
            }
        }
    }

    /// Reset decoder state (needed when seeking backward)
    fn reset_decoder(&mut self) {
        // Create new decoder instance
        if let Ok(new_decoder) = codec() {
            self.decoder = new_decoder;
            self.held_back.clear();
            self.last_decoded_index = -1;

            // Feed SPS/PPS to initialize
            if !self.track.sps_pps.is_empty() {
                let _ = self.decoder.decode(&self.track.sps_pps);
            }
        }
    }

    /// Decode the sample at `index`, which is a decode index.
    ///
    /// The picture that comes out may be an earlier sample's. It is kept when
    /// it is the one shown at `target_rank`; the others are decoded only to
    /// reach that one and cost no conversion.
    fn decode_frame(&mut self, index: usize, target_rank: usize) {
        let Some(sample) = self.track.samples.get(index) else {
            return;
        };

        let is_keyframe = sample.is_keyframe;
        let sample_size = sample.data.len();

        // Log first frame decode attempt
        if index == 0 {
            log::debug!(
                "Decoding first frame: keyframe={}, size={} bytes, target={}",
                is_keyframe,
                sample_size,
                target_rank
            );
        }

        // A sample may declare a picture of its own, and it is read before
        // the decoder allocates from it. Not a gap to recover from: every
        // unit after this one references a picture that was never decoded,
        // so the stream stays refused until one that fits declares itself.
        if let Some((coded_width, coded_height)) =
            declares_more_than(&sample.data, MAX_VIDEO_PIXELS)
        {
            log::warn!("refusing a {coded_width}x{coded_height} video stream");
            self.last_decoded_index = index as i32;
            return;
        }
        if declares_unreadably(&sample.data) {
            log::warn!("refusing a video stream whose parameter set cannot be read");
            self.last_decoded_index = index as i32;
            return;
        }

        // For keyframes, feed SPS/PPS first
        if is_keyframe && !self.track.sps_pps.is_empty() {
            log::debug!("Feeding SPS/PPS before keyframe {}", index);
            let _ = self.decoder.decode(&self.track.sps_pps);
        }

        // Decode the sample
        self.last_decoded_index = index as i32;
        self.held_back.insert(self.track.rank_of(index));
        match self.decoder.decode(&self.track.samples[index].data) {
            Ok(Some(yuv)) => {
                if self.held_back.pop_first() == Some(target_rank)
                    && let Some(frame) = picture(
                        &self.track,
                        &yuv,
                        target_rank,
                        &mut self.rgba_buffer,
                        &mut self.frame_size,
                    )
                {
                    self.current_frame = Some(frame);
                }
            }
            // Held until it is known that nothing is shown before it.
            Ok(None) => {}
            Err(e) => {
                self.held_back.remove(&self.track.rank_of(index));

                // Get NAL types for debugging
                let nal_types = nal_types(&self.track.samples[index].data);
                let error_str = format!("{}", e);

                // Parse native error code and provide human-readable explanation
                let error_explanation = if error_str.contains("Native:") {
                    // Extract native code from error string like "Native:16"
                    let native_code = error_str
                        .split("Native:")
                        .nth(1)
                        .and_then(|s| s.split('.').next())
                        .and_then(|s| s.trim().parse::<i32>().ok())
                        .unwrap_or(-1);

                    match native_code {
                        1 => "dsFramePending - decoder needs more data, not enough NAL units",
                        2 => "dsRefLost - reference frame lost, may need to seek to keyframe",
                        3 => "dsBitstreamError - corrupted bitstream or invalid NAL",
                        4 => "dsDepLayerLost - dependency layer lost",
                        5 => "dsNoParamSets - missing SPS/PPS parameter sets",
                        6 => "dsDataErrorConcealed - error concealed, frame may be corrupted",
                        16 => {
                            "dsInvalidArgument - invalid data passed to decoder (possibly wrong NAL format or corrupted frame)"
                        }
                        32 => "dsInitialOptExpected - initialization option expected",
                        64 => "dsOutOfMemory - decoder ran out of memory",
                        _ => "unknown error code",
                    }
                } else {
                    "see error details above"
                };

                log::warn!(
                    "Failed to decode frame {} (keyframe={}, size={} bytes, NAL types={:?}): {} - {}",
                    index,
                    is_keyframe,
                    sample_size,
                    nal_types,
                    e,
                    error_explanation
                );

                // If this is after many consecutive failures, it might indicate a codec issue
                if index > 0 && index.is_multiple_of(100) {
                    log::warn!(
                        "Multiple decode failures - video may use unsupported H.264 features (B-frames, high profile, etc.)"
                    );
                }
            }
        }
    }

    /// Drop conversion scratch while cached, retaining the codec reference
    /// chain and poster so replay does not have to decode the first frame again.
    fn release(&mut self) {
        self.rgba_buffer = Vec::new();
        self.frame_size = (0, 0);
    }
}

/// How many pictures openh264 has room to put in order.
const HELD_AT_MOST: usize = 16;

/// A codec that is not made to hand a picture out after every sample: it would
/// give a later one while an earlier one is still to be decoded.
fn codec() -> Result<Decoder, openh264::Error> {
    Decoder::with_api_config(
        OpenH264API::from_source(),
        DecoderConfig::new().flush_after_decode(Flush::NoFlush),
    )
}

/// The decoded picture, turned the way the track says and labelled with where
/// it is *shown*, which on a stream with B-frames is not where it was decoded.
fn picture(
    track: &Track,
    yuv: &DecodedYUV<'_>,
    rank: usize,
    rgba: &mut Vec<u8>,
    size: &mut (usize, usize),
) -> Option<StreamingFrame> {
    let (width, height) = yuv.dimensions();
    let Some(byte_len) = frame_byte_len(width, height) else {
        log::warn!("refusing a {width}x{height} video frame");
        return None;
    };
    if *size != (width, height) {
        *rgba = vec![0u8; byte_len];
        *size = (width, height);
    }
    // openh264 writes RGBA directly (SIMD path `write_rgba8_f32x8` when the
    // host supports it, scalar fallback otherwise).
    yuv.write_rgba8(rgba);

    // `RenderImage` reads the buffer as BGRA.
    let mut owned = vec![0u8; byte_len];
    write_bgra_rotated(rgba, width, height, track.rotation, &mut owned);
    let (width, height) = if track.rotation.transposes() {
        (height, width)
    } else {
        (width, height)
    };
    let Some(image) = RgbaImage::from_raw(width as u32, height as u32, owned) else {
        log::warn!("the picture at {rank} is not the size it says");
        return None;
    };
    Some(StreamingFrame {
        image: Arc::new(RenderImage::new(SmallVec::from_elem(Frame::new(image), 1))),
        timestamp: track.timestamp_of(rank),
        index: rank,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::geometry::Rotation;
    use super::*;

    impl FrameDecoder {
        fn at(&mut self, rank: usize) -> &StreamingFrame {
            self.seek_to_frame(rank, &|| true);
            self.current_frame.as_ref().expect("decoded picture")
        }
    }

    /// Synthetic encoded samples, with no user media or external tools.
    pub(crate) fn synthetic_video() -> Vec<u8> {
        synthetic_clip(40)
    }

    /// The same eight pictures, each shown for `frame_ms`.
    pub(crate) fn synthetic_clip(frame_ms: u32) -> Vec<u8> {
        use mp4::{AvcConfig, Bytes, MediaConfig, Mp4Config, Mp4Sample, Mp4Writer, TrackConfig};
        use openh264::encoder::Encoder;
        use openh264::formats::{RgbSliceU8, YUVBuffer};
        use std::io::Cursor;
        let mut encoder = Encoder::with_api_config(
            openh264::OpenH264API::from_source(),
            openh264::encoder::EncoderConfig::new()
                .intra_frame_period(openh264::encoder::IntraFramePeriod::from_num_frames(4)),
        )
        .unwrap();
        let pixels = vec![80; 128 * 96 * 3];
        let mut samples = Vec::new();
        let mut sps = Vec::new();
        let mut pps = Vec::new();
        for _ in 0..8 {
            let encoded = encoder
                .encode(&YUVBuffer::from_rgb8_source(RgbSliceU8::new(
                    &pixels,
                    (128, 96),
                )))
                .unwrap()
                .to_vec();
            let mut sample = Vec::new();
            let mut sync = false;
            for nal in openh264::nal_units(&encoded) {
                let nal = if nal.starts_with(&[0, 0, 0, 1]) {
                    &nal[4..]
                } else {
                    &nal[3..]
                };
                match nal[0] & 31 {
                    7 => sps = nal.to_vec(),
                    8 => pps = nal.to_vec(),
                    _ => {
                        sync |= nal[0] & 31 == 5;
                        sample.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                        sample.extend_from_slice(nal);
                    }
                }
            }
            samples.push((sample, sync));
        }
        let mut writer = Mp4Writer::write_start(
            Cursor::new(Vec::new()),
            &Mp4Config {
                major_brand: (*b"isom").into(),
                minor_version: 512,
                compatible_brands: vec![(*b"isom").into()],
                timescale: 1000,
            },
        )
        .unwrap();
        writer
            .add_track(&TrackConfig::from(MediaConfig::AvcConfig(AvcConfig {
                width: 128,
                height: 96,
                seq_param_set: sps,
                pic_param_set: pps,
            })))
            .unwrap();
        for (index, (bytes, sync)) in samples.into_iter().enumerate() {
            writer
                .write_sample(
                    1,
                    &Mp4Sample {
                        start_time: index as u64 * u64::from(frame_ms),
                        duration: frame_ms,
                        rendering_offset: 0,
                        is_sync: sync,
                        bytes: Bytes::from(bytes),
                    },
                )
                .unwrap();
        }
        writer.write_end().unwrap();
        writer.into_writer().into_inner()
    }

    #[test]
    fn release_drops_scratch_without_redecoding_cached_frames() {
        let data = synthetic_video();
        let mut decoder = FrameDecoder::new(&data).unwrap();
        let mut reference = FrameDecoder::new(&data).unwrap();
        for _ in 0..20 {
            for rank in [0, 3, 7, 2] {
                decoder.release();
                let frame = decoder.at(rank);
                let expected = reference.at(rank);
                assert_eq!(frame.index, expected.index);
                assert_eq!(frame.timestamp, expected.timestamp);
                assert_eq!(frame.image.as_bytes(0), expected.image.as_bytes(0));
            }
            assert!(decoder.rgba_buffer.capacity() >= 128 * 96 * 4);
            let samples = decoder.track.samples.as_ptr();
            decoder.release();
            decoder.release();
            let frame = decoder.current_frame.as_ref().unwrap();
            let image = frame.image.clone();
            let index = frame.index;
            let cursor = decoder.last_decoded_index;
            decoder.at(index);
            assert_eq!(decoder.last_decoded_index, cursor);
            assert!(Arc::ptr_eq(&image, &decoder.at(index).image));
            assert_eq!(decoder.rgba_buffer.capacity(), 0);
            assert_eq!(decoder.track.samples.as_ptr(), samples);
        }
    }

    #[test]
    #[ignore = "synthetic profiling, set OXIDE_VIDEO_PROFILE_MP4"]
    fn profile_idle_video_resources() {
        let data = std::fs::read(std::env::var("OXIDE_VIDEO_PROFILE_MP4").unwrap()).unwrap();
        let rss = || {
            std::fs::read_to_string("/proc/self/status")
                .unwrap()
                .lines()
                .find(|line| line.starts_with("VmRSS:"))
                .unwrap()
                .to_owned()
        };
        let cpu = || {
            let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
            let fields: Vec<_> = stat
                .rsplit_once(')')
                .unwrap()
                .1
                .split_whitespace()
                .collect();
            fields[11].parse::<u64>().unwrap() + fields[12].parse::<u64>().unwrap()
        };
        let legacy = std::env::var_os("OXIDE_VIDEO_PROFILE_LEGACY").is_some();
        let mut decoders = Vec::new();
        for _ in 0..10 {
            let mut decoder = FrameDecoder::new(&data).unwrap();
            decoder.at(decoder.track.index_at(decoder.track.duration / 2));
            decoders.push(decoder);
        }
        let scratch: usize = decoders.iter().map(|d| d.rgba_buffer.capacity()).sum();
        let frames: usize = decoders
            .iter()
            .map(|d| {
                d.current_frame
                    .as_ref()
                    .unwrap()
                    .image
                    .as_bytes(0)
                    .unwrap()
                    .len()
            })
            .sum();
        let compressed: usize = decoders
            .iter()
            .flat_map(|d| &d.track.samples)
            .map(|s| s.data.capacity())
            .sum();
        println!(
            "loaded codec_count=10 scratch={scratch} decoded_frames={frames} compressed={compressed} {}",
            rss()
        );
        let start_cpu = cpu();
        let start = wacore::time::Instant::now();
        for decoder in &mut decoders {
            decoder.at(0);
            if !legacy {
                decoder.release();
            }
        }
        println!(
            "legacy={legacy} close_wall={:?} close_cpu_ticks={} {}",
            start.elapsed(),
            cpu() - start_cpu,
            rss()
        );
        if !legacy {
            assert!(
                decoders
                    .iter()
                    .all(|d| d.rgba_buffer.capacity() == 0 && d.current_frame.is_some())
            );
        }
        let start_cpu = cpu();
        let start = wacore::time::Instant::now();
        for decoder in &mut decoders {
            decoder.at(0);
        }
        println!(
            "reopen_10_wall={:?} reopen_cpu_ticks={} {}",
            start.elapsed(),
            cpu() - start_cpu,
            rss()
        );
    }

    /// Ask the thread and wait for its answer, as the player's polls do.
    fn answer(decoder: &mut StreamingVideoDecoder, rank: usize) -> StreamingFrame {
        for _ in 0..500 {
            decoder.seek_to_frame(rank);
            if let Some(frame) = decoder.current_frame()
                && frame.index == rank
            {
                return frame.clone();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the picture never came");
    }

    #[test]
    fn the_decode_thread_answers_any_order_of_seeks() {
        let data = synthetic_video();
        let mut decoder = StreamingVideoDecoder::new(&data).unwrap();
        let mut reference = FrameDecoder::new(&data).unwrap();
        // 7 is past a later keyframe, which is entered instead of walked to.
        for rank in [7, 1, 2, 5, 0, 3] {
            let frame = answer(&mut decoder, rank);
            let expected = reference.at(rank);
            assert_eq!(frame.timestamp, expected.timestamp);
            assert_eq!(frame.image.as_bytes(0), expected.image.as_bytes(0));
        }
        decoder.reset();
        assert_eq!(decoder.current_frame().unwrap().index, 0);
        assert!(decoder.shows(Duration::ZERO));
        // Let go and taken up again, twice over.
        for rank in [4, 6] {
            decoder.release();
            assert_eq!(answer(&mut decoder, rank).index, rank);
        }
    }

    /// 24 grey pictures, each 10.5 lighter than the one before, in two groups
    /// with a pyramid of B-frames. Made with ffmpeg's `geq` and x264.
    #[test]
    fn b_frames_are_shown_in_their_own_places() {
        let data = include_bytes!("testdata/b-frames.mp4");
        let mut decoder = FrameDecoder::new(data).unwrap();
        assert_eq!(decoder.track.samples.len(), 24);
        assert!((0..24).any(|rank| decoder.track.decode_index_of(rank) != rank));
        // Straight through first, then skipping and going back.
        let jumps = [5, 2, 3, 11, 12, 10, 23, 1, 14, 17, 16, 22, 0, 13];
        for rank in (0..24).chain(jumps) {
            let frame = decoder.at(rank);
            assert_eq!(frame.index, rank);
            let grey = f32::from(frame.image.as_bytes(0).unwrap()[32 * 64 * 4 + 32 * 4]);
            let expected = 4.7 + rank as f32 * 10.48;
            assert!(
                (grey - expected).abs() < 4.0,
                "at {rank}: {grey}, not {expected}"
            );
        }
    }

    /// Playing on must not decode a group again for every B-frame in it.
    #[test]
    fn playing_b_frames_forward_never_goes_back() {
        let mut decoder = FrameDecoder::new(include_bytes!("testdata/b-frames.mp4")).unwrap();
        let mut furthest = -1;
        for rank in 0..24 {
            assert_eq!(decoder.at(rank).index, rank);
            assert!(decoder.last_decoded_index >= furthest);
            furthest = decoder.last_decoded_index;
            let ahead = furthest - decoder.track.decode_through(rank) as i32;
            assert!(ahead <= 2, "read {ahead} too far for {rank}");
        }
    }

    #[test]
    fn letting_go_ends_the_thread_and_frees_the_file() {
        let mut decoder = StreamingVideoDecoder::new(&synthetic_video()).unwrap();
        answer(&mut decoder, 5);
        let (track, codec) = (
            Arc::downgrade(&decoder.track),
            Arc::downgrade(&decoder.decoder),
        );
        drop(decoder);
        for _ in 0..500 {
            if track.strong_count() == 0 && codec.strong_count() == 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the thread still holds the video");
    }

    /// The crash a `.mp4` used to cause, and the sizing that stops it.
    ///
    /// `avc1` declares a size and the picture is coded against another; a
    /// remux or a crop is enough. openh264 asserts that the RGBA target
    /// matches what it decoded, so a buffer taken from the declaration ends
    /// the process rather than the playback.
    ///
    /// Encoded and decoded for real, because a hand-built picture would only
    /// prove that this test agrees with itself.
    #[test]
    fn a_frame_larger_than_the_container_declared_does_not_panic() {
        use openh264::encoder::{Encoder, EncoderConfig};
        use openh264::formats::{RgbSliceU8, YUVBuffer};

        let (coded_width, coded_height) = (128usize, 96usize);
        let mut encoder =
            Encoder::with_api_config(openh264::OpenH264API::from_source(), EncoderConfig::new())
                .expect("encoder");
        let pixels = vec![0u8; coded_width * coded_height * 3];
        let unit = encoder
            .encode(&YUVBuffer::from_rgb8_source(RgbSliceU8::new(
                &pixels,
                (coded_width, coded_height),
            )))
            .expect("encode")
            .to_vec();

        let mut decoder = Decoder::new().expect("decoder");
        let yuv = decoder
            .decode(&unit)
            .expect("decode")
            .expect("a keyframe decodes to a picture");
        let (width, height) = yuv.dimensions();

        // What the container claimed, which is not what came out.
        let declared = (64usize, 48usize);
        assert_ne!(declared, (width, height));
        assert_ne!(
            frame_byte_len(declared.0, declared.1),
            frame_byte_len(width, height),
            "the two sizes have to disagree for this to be testing anything"
        );

        // The call that used to end the window, against the buffer this
        // pipeline now hands it.
        let byte_len = frame_byte_len(width, height).expect("within budget");
        let mut rgba = vec![0u8; byte_len];
        yuv.write_rgba8(&mut rgba);

        let mut turned = vec![0u8; byte_len];
        write_bgra_rotated(&rgba, width, height, Rotation::None, &mut turned);
        assert!(
            RgbaImage::from_raw(width as u32, height as u32, turned).is_some(),
            "the image is drawn at the size it decoded at"
        );
    }

    /// A budget read off the container is one a sample walks past: an `avc1`
    /// entry can declare a thumbnail and the picture in front of it declare
    /// 16K, and openh264 allocates from whichever set it saw last.
    ///
    /// Encoded rather than hand-built, for the reason above.
    #[test]
    fn a_sample_declaring_its_own_picture_is_bounded_before_the_decoder_sees_it() {
        use openh264::encoder::{Encoder, EncoderConfig};
        use openh264::formats::{RgbSliceU8, YUVBuffer};

        let (width, height) = (128usize, 96usize);
        let mut encoder =
            Encoder::with_api_config(openh264::OpenH264API::from_source(), EncoderConfig::new())
                .expect("encoder");
        let pixels = vec![0u8; width * height * 3];
        let unit = encoder
            .encode(&YUVBuffer::from_rgb8_source(RgbSliceU8::new(
                &pixels,
                (width, height),
            )))
            .expect("encode")
            .to_vec();

        assert_eq!(
            declares_more_than(&unit, MAX_VIDEO_PIXELS),
            None,
            "an ordinary picture is decoded"
        );
        assert_eq!(
            declares_more_than(&unit, 64 * 48),
            Some((width as u32, height as u32)),
            "one past the budget is refused by what it declares, not by what it decoded to"
        );
        // A unit that declares nothing is decoded against the set before it.
        assert_eq!(declares_more_than(b"nothing here", MAX_VIDEO_PIXELS), None);
        assert!(!declares_unreadably(b"nothing here"));
    }

    /// The way past the budget is a parameter set shaped so the parser gives
    /// up: it declares geometry, so it is not the "decoded against the set
    /// before it" case, and nothing here can check what the decoder is about
    /// to allocate from it.
    #[test]
    fn a_parameter_set_that_cannot_be_read_is_refused() {
        let truncated = [0, 0, 0, 1, 0x67, 0x42];
        assert!(declares_unreadably(&truncated));
        assert_eq!(
            declares_more_than(&truncated, MAX_VIDEO_PIXELS),
            None,
            "and it is not a size, which is why it needs its own answer"
        );
    }
}
