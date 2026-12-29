//! The first picture of an MP4, for the message that carries the video.

use anyhow::{Context, Result, ensure};
use openh264::formats::YUVSource;
use std::io::Cursor;

const START_CODE: [u8; 4] = [0, 0, 0, 1];
/// The most samples read before giving up. A decoder may hold a few back to
/// put them in order, and a cut clip may start between two key pictures.
const MOST_SAMPLES: u32 = 120;
/// 8K. The size comes out of a file somebody chose.
const MOST_PIXELS: u64 = 7680 * 4320;

pub(super) fn first_picture(bytes: &[u8]) -> Result<super::Picture> {
    let mut reader = mp4::Mp4Reader::read_header(Cursor::new(bytes), bytes.len() as u64)?;
    let track = reader
        .tracks()
        .values()
        .find(|track| matches!(track.track_type(), Ok(mp4::TrackType::Video)))
        .context("no video track")?;
    ensure!(
        u64::from(track.width()) * u64::from(track.height()) <= MOST_PIXELS,
        "the picture is too large"
    );
    let id = track.track_id();
    let samples = track.sample_count().min(MOST_SAMPLES);
    let avcc = &track
        .trak
        .mdia
        .minf
        .stbl
        .stsd
        .avc1
        .as_ref()
        .context("not H.264")?
        .avcc;
    let prefix = usize::from(avcc.length_size_minus_one & 3) + 1;
    ensure!(prefix != 3, "a reserved length prefix");
    let mut stream = Vec::new();
    for set in [
        track.sequence_parameter_set()?,
        track.picture_parameter_set()?,
    ] {
        stream.extend_from_slice(&START_CODE);
        stream.extend_from_slice(set);
    }
    let matrix = &track.trak.tkhd.matrix;
    let turns = quarter_turns(matrix.a, matrix.b, matrix.c, matrix.d);

    let mut decoder = openh264::decoder::Decoder::new()?;
    for sample in 1..=samples {
        let Some(sample) = reader.read_sample(id, sample)? else {
            break;
        };
        annex_b(&sample.bytes, prefix, &mut stream);
        // A picture that cannot be read is not the last one in the file.
        if let Ok(Some(picture)) = decoder.decode(&stream) {
            return Ok(upright(&picture, turns));
        }
        stream.clear();
    }
    let held = decoder.flush_remaining()?;
    let picture = held.first().context("no picture could be read")?;
    Ok(upright(picture, turns))
}

/// Append a sample with its lengths written as start codes. What is cut off
/// is left out.
fn annex_b(mut sample: &[u8], prefix: usize, stream: &mut Vec<u8>) {
    while let Some((length, rest)) = sample.split_at_checked(prefix) {
        let length = length
            .iter()
            .fold(0, |sum, byte| sum << 8 | usize::from(*byte));
        let Some((unit, rest)) = rest.split_at_checked(length) else {
            break;
        };
        stream.extend_from_slice(&START_CODE);
        stream.extend_from_slice(unit);
        sample = rest;
    }
}

/// How far a phone says to turn what its sensor saw, clockwise.
fn quarter_turns(a: i32, b: i32, c: i32, d: i32) -> u8 {
    const ONE: i32 = 0x0001_0000;
    match (a, b, c, d) {
        (0, ONE, c, 0) if c == -ONE => 1,
        (a, 0, 0, d) if a == -ONE && d == -ONE => 2,
        (0, b, ONE, 0) if b == -ONE => 3,
        _ => 0,
    }
}

fn upright(picture: &openh264::decoder::DecodedYUV<'_>, turns: u8) -> super::Picture {
    let (width, height) = picture.dimensions();
    let mut seen = vec![0; width * height * 3];
    picture.write_rgb8(&mut seen);
    let (out_width, out_height) = if turns % 2 == 1 {
        (height, width)
    } else {
        (width, height)
    };
    let rgb = if turns == 0 {
        seen
    } else {
        let mut turned = Vec::with_capacity(seen.len());
        for y in 0..out_height {
            for x in 0..out_width {
                let (from_x, from_y) = match turns {
                    1 => (y, height - 1 - x),
                    2 => (width - 1 - x, height - 1 - y),
                    _ => (width - 1 - y, x),
                };
                let at = (from_y * width + from_x) * 3;
                turned.extend_from_slice(&seen[at..at + 3]);
            }
        }
        turned
    };
    super::Picture {
        width: out_width as u32,
        height: out_height as u32,
        rgb,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Red on the left, blue on the right.
    fn clip() -> Vec<u8> {
        let mut gif = Vec::new();
        let picture = image::RgbaImage::from_fn(64, 32, |x, _| {
            image::Rgba(if x < 32 {
                [230, 0, 0, 255]
            } else {
                [0, 0, 230, 255]
            })
        });
        image::codecs::gif::GifEncoder::new(&mut gif)
            .encode_frame(image::Frame::new(picture))
            .unwrap();
        crate::gif_to_mp4(&gif).unwrap()
    }

    fn at(picture: &super::super::Picture, x: u32, y: u32) -> [u8; 3] {
        let at = ((y * picture.width + x) * 3) as usize;
        picture.rgb[at..at + 3].try_into().unwrap()
    }

    fn red(pixel: [u8; 3]) -> bool {
        pixel[0] > 150 && pixel[2] < 100
    }

    /// The same clip as a phone held another way would have written it.
    fn turned(mut clip: Vec<u8>, matrix: [i32; 4]) -> Vec<u8> {
        let header = clip.windows(4).position(|at| at == b"tkhd").unwrap();
        let version = clip[header + 4];
        let start = header + 8 + if version == 1 { 32 } else { 20 } + 16;
        for (value, place) in matrix.into_iter().zip([0, 4, 12, 16]) {
            clip[start + place..start + place + 4].copy_from_slice(&value.to_be_bytes());
        }
        clip
    }

    #[test]
    fn the_first_picture_of_a_clip_is_read() {
        let picture = first_picture(&clip()).unwrap();
        assert_eq!((picture.width, picture.height), (64, 32));
        assert!(red(at(&picture, 8, 16)));
        assert!(!red(at(&picture, 56, 16)));
    }

    #[test]
    fn a_clip_from_a_phone_is_the_right_way_up() {
        const ONE: i32 = 0x0001_0000;
        let read = |matrix| first_picture(&turned(clip(), matrix)).unwrap();
        // Turned clockwise, what was on the left is on top.
        let picture = read([0, ONE, -ONE, 0]);
        assert_eq!((picture.width, picture.height), (32, 64));
        assert!(red(at(&picture, 16, 8)) && !red(at(&picture, 16, 56)));
        let picture = read([-ONE, 0, 0, -ONE]);
        assert_eq!((picture.width, picture.height), (64, 32));
        assert!(!red(at(&picture, 8, 16)) && red(at(&picture, 56, 16)));
        let picture = read([0, -ONE, ONE, 0]);
        assert!(!red(at(&picture, 16, 8)) && red(at(&picture, 16, 56)));
    }

    #[test]
    fn a_broken_file_has_no_picture() {
        assert!(first_picture(b"").is_err());
        let clip = clip();
        assert!(first_picture(&clip[..clip.len() / 2]).is_err());
    }
}
