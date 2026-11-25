//! GIFs and WebPs judged by `judge`, and the same bytes read by the decoder the window
//! draws them with, `image` as GPUI calls it: every frame, skipping those that fail.

use std::io::Cursor;
use std::ops::Range;

use image::codecs::gif::GifDecoder;
use image::codecs::webp::{WebPDecoder, WebPEncoder};
use image::{AnimationDecoder, DynamicImage, ExtendedColorType, Rgba};

use super::{Kind, Shape, Verdict, judge, read, shape};

/// opsi's walk, which judges a session's picture before it reaches a vault.
#[path = "../../../src/attach/walk.rs"]
mod opsi;

/// Past this many frames read, the decoder is taken to read for ever.
const LOOPS: usize = 10_000;

/// What the decoder makes of `bytes` as GPUI calls it: how many frames it decodes, or none
/// when it reads past `LOOPS`.
fn decoded(bytes: &[u8]) -> Option<usize> {
    let frames = |frames: image::Frames| {
        let mut read = 0;
        let mut good = 0;
        for frame in frames {
            read += 1;
            if read > LOOPS {
                return None;
            }
            good += usize::from(frame.is_ok());
        }
        Some(good)
    };
    if bytes.starts_with(b"GIF") {
        return match GifDecoder::new(Cursor::new(bytes)) {
            Ok(decoder) => frames(decoder.into_frames()),
            Err(_) => Some(0),
        };
    }
    let Ok(mut decoder) = WebPDecoder::new(Cursor::new(bytes)) else {
        return Some(0);
    };
    if decoder.has_animation() {
        decoder
            .set_background_color(Rgba([0, 0, 0, 0]))
            .expect("an animated WebP takes a background");
        frames(decoder.into_frames())
    } else {
        Some(usize::from(DynamicImage::from_decoder(decoder).is_ok()))
    }
}

/// The walk's frames of `bytes`, a GIF or WebP; none when it is no picture. opsi's walk
/// reads it as the window's does.
fn walked(bytes: &[u8]) -> Option<u32> {
    let walked = shape(bytes);
    let by_opsi = if bytes.starts_with(b"GIF") {
        opsi::gif(bytes)
    } else {
        opsi::webp(bytes, bytes.len() as u64)
    };
    let by_opsi = by_opsi.expect("bytes in memory read").map(|walked| Shape {
        width: walked.width,
        height: walked.height,
        frames: walked.frames,
    });
    assert_eq!(walked, by_opsi, "opsi reads {bytes:?} as the window does");
    walked.map(|Shape { frames, .. }| frames)
}

/// Numbers that look random and are the same on every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, end: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % end
    }

    fn up_to(&mut self, most: u32) -> u32 {
        1 + self.below(u64::from(most)) as u32
    }

    fn chance(&mut self, in_: u64) -> bool {
        self.below(in_) == 0
    }
}

/// A picture made for the tests, and where its pixels' data lies in it.
struct Made {
    bytes: Vec<u8>,
    pixels: Vec<Range<usize>>,
}

/// One frame of a GIF: where it lies on the screen, its size, and whether it brings its
/// own colour table and is interlaced.
struct GifFrame {
    left: u16,
    top: u16,
    width: u16,
    height: u16,
    table: bool,
    interlaced: bool,
}

/// LZW data for `pixels` pixels of colour 0 at the smallest code size: a clear code before
/// every two pixels keeps every code three bits wide.
fn lzw(pixels: usize) -> Vec<u8> {
    let mut codes = Vec::new();
    for at in 0..pixels {
        if at % 2 == 0 {
            codes.push(4u32);
        }
        codes.push(0);
    }
    codes.push(5);
    let mut out = Vec::new();
    let (mut bits, mut held) = (0u32, 0u32);
    for code in codes {
        bits |= code << held;
        held += 3;
        while held >= 8 {
            out.push(bits as u8);
            bits >>= 8;
            held -= 8;
        }
    }
    if held > 0 {
        out.push(bits as u8);
    }
    out
}

/// A GIF of a screen `width` by `height`, with a colour table of its own when `global`,
/// and these frames, each with a graphic control block before it.
fn gif_of(width: u16, height: u16, global: bool, frames: &[GifFrame]) -> Made {
    let mut bytes = b"GIF89a".to_vec();
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes.extend_from_slice(&[if global { 0x80 } else { 0 }, 0, 0]);
    if global {
        bytes.extend_from_slice(&[0, 0, 0, 255, 255, 255]);
    }
    bytes.extend_from_slice(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00");
    bytes.extend_from_slice(b"\x21\xfe\x05hello\x00");
    let mut pixels = Vec::new();
    for frame in frames {
        bytes.extend_from_slice(&[0x21, 0xf9, 0x04, 0x04, 0x05, 0x00, 0x00, 0x00]);
        bytes.push(0x2c);
        for number in [frame.left, frame.top, frame.width, frame.height] {
            bytes.extend_from_slice(&number.to_le_bytes());
        }
        let flags = if frame.table { 0x80 } else { 0 } | if frame.interlaced { 0x40 } else { 0 };
        bytes.push(flags);
        if frame.table {
            bytes.extend_from_slice(&[255, 0, 0, 0, 0, 255]);
        }
        bytes.push(2);
        let start = bytes.len();
        let data = lzw(usize::from(frame.width) * usize::from(frame.height));
        for block in data.chunks(255) {
            bytes.push(block.len() as u8);
            bytes.extend_from_slice(block);
        }
        bytes.push(0);
        pixels.push(start..bytes.len());
    }
    bytes.push(0x3b);
    Made { bytes, pixels }
}

/// A lossless picture `width` by `height`, as the `VP8L` chunk's data.
fn lossless(width: u32, height: u32, dice: &mut Dice) -> Vec<u8> {
    let colour = [dice.below(256) as u8, 40, 200, 255];
    let rgba = colour.repeat((width * height) as usize);
    let mut file = Vec::new();
    WebPEncoder::new_lossless(&mut file)
        .encode(&rgba, width, height, ExtendedColorType::Rgba8)
        .expect("a small picture encodes");
    assert_eq!(&file[12..16], b"VP8L");
    let size = u32::from_le_bytes(file[16..20].try_into().unwrap()) as usize;
    file[20..20 + size].to_vec()
}

fn chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut bytes = name.to_vec();
    bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
    bytes.extend_from_slice(data);
    if data.len() % 2 == 1 {
        bytes.push(0);
    }
    bytes
}

fn riff(chunks: &[u8]) -> Vec<u8> {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&(chunks.len() as u32 + 4).to_le_bytes());
    bytes.extend_from_slice(b"WEBP");
    bytes.extend_from_slice(chunks);
    bytes
}

fn vp8x(flags: u8, width: u32, height: u32) -> Vec<u8> {
    let mut data = vec![flags, 0, 0, 0];
    data.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
    data.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
    chunk(b"VP8X", &data)
}

/// One frame of an animated WebP: where it lies, its size, and its picture's data.
fn anmf(left: u32, top: u32, width: u32, height: u32, picture: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    for number in [left / 2, top / 2, width - 1, height - 1, 100] {
        data.extend_from_slice(&number.to_le_bytes()[..3]);
    }
    data.push(0);
    data.extend_from_slice(&chunk(b"VP8L", picture));
    chunk(b"ANMF", &data)
}

/// An animated WebP on a canvas `width` by `height` with these frames, each a place, a
/// size and a lossless picture of that size.
fn animated_webp(width: u32, height: u32, frames: &[(u32, u32, u32, u32, Vec<u8>)]) -> Made {
    let mut chunks = vp8x(0x02 | 0x10, width, height);
    chunks.extend_from_slice(&chunk(b"ANIM", &[0, 0, 0, 0, 0, 0]));
    let mut pixels = Vec::new();
    for (left, top, across, down, picture) in frames {
        let start = 12 + chunks.len() + 8 + 16 + 8;
        chunks.extend_from_slice(&anmf(*left, *top, *across, *down, picture));
        pixels.push(start..start + picture.len());
    }
    Made {
        bytes: riff(&chunks),
        pixels,
    }
}

fn one_pixel_gif() -> Vec<u8> {
    let frame = GifFrame {
        left: 0,
        top: 0,
        width: 1,
        height: 1,
        table: false,
        interlaced: false,
    };
    gif_of(1, 1, true, &[frame]).bytes
}

#[test]
fn a_gif_the_decoder_could_read_for_ever_is_no_picture() {
    let good = one_pixel_gif();
    assert_eq!(judge(&good), Verdict::Draw);
    assert_eq!(decoded(&good), Some(1));
    let ended = &good[..good.len() - 1];
    for (name, tail) in [
        ("a padding byte where the trailer goes", &b"\x00"[..]),
        ("an unknown block", b"\x42"),
        ("an unknown extension", b"\x21\x55\x00"),
        ("no trailer", b""),
        ("a byte after the trailer", b"\x3b\x00"),
    ] {
        let bytes = [ended, tail].concat();
        assert_eq!(judge(&bytes), Verdict::Unreadable, "{name}");
        assert_eq!(walked(&bytes), None, "{name}");
    }
    for (name, tail) in [
        ("a padding byte", &b"\x00"[..]),
        ("an unknown block", b"\x42"),
        ("an unknown extension", b"\x21\x55\x00"),
    ] {
        let bytes = [ended, tail].concat();
        assert_eq!(decoded(&bytes), None, "the decoder reads {name} for ever");
    }
}

#[test]
fn a_gifs_frame_must_lie_inside_its_screen_and_have_colours() {
    let frame = |left, width, table| GifFrame {
        left,
        top: 0,
        width,
        height: 2,
        table,
        interlaced: false,
    };
    for (name, global, frame, verdict) in [
        ("inside", true, frame(1, 3, false), Verdict::Draw),
        ("its own colours", false, frame(0, 4, true), Verdict::Draw),
        (
            "past the edge",
            true,
            frame(2, 3, false),
            Verdict::Unreadable,
        ),
        ("of no width", true, frame(0, 0, false), Verdict::Unreadable),
        (
            "of no colours",
            false,
            frame(0, 4, false),
            Verdict::Unreadable,
        ),
    ] {
        let bytes = gif_of(4, 2, global, &[frame]).bytes;
        assert_eq!(judge(&bytes), verdict, "a frame {name}");
    }
    let mut huge = gif_of(1, 1, true, &[]).bytes;
    huge.pop();
    huge.extend_from_slice(b"\x2c\x00\x00\x00\x00\xff\xff\xff\xff\x00\x02\x02\x4c\x01\x00\x3b");
    assert_eq!(
        judge(&huge),
        Verdict::Unreadable,
        "a frame of 65,535 by 65,535 pixels on a screen of one"
    );
}

#[test]
fn a_gifs_control_block_and_code_size_are_what_the_decoder_reads() {
    let good = dotted_gif(1, 1, 2);
    let control = good
        .windows(3)
        .rposition(|window| window == b"\x21\xf9\x04")
        .unwrap();
    let mut short = good.clone();
    short[control + 2] = 3;
    short.remove(control + 3);
    assert_eq!(
        judge(&short),
        Verdict::Unreadable,
        "a control block of three bytes"
    );
    assert_eq!(decoded(&short), None, "which the decoder reads for ever");
    let code = control + 18;
    assert_eq!(good[code], 2);
    let mut wide = good.clone();
    wide[code] = 12;
    assert_eq!(judge(&wide), Verdict::Unreadable, "an LZW code size of 12");
    assert_eq!(decoded(&wide), None, "which the decoder reads for ever");
}

#[test]
fn a_webp_is_read_as_its_first_chunk_and_its_size_say() {
    let mut dice = Dice(7);
    let picture = lossless(3, 2, &mut dice);
    let still = riff(&chunk(b"VP8L", &picture));
    assert_eq!(judge(&still), Verdict::Draw);
    assert_eq!(decoded(&still), Some(1));
    let mut longer = still.clone();
    longer.extend_from_slice(&chunk(b"EXIF", b"meta"));
    assert_eq!(
        judge(&longer),
        Verdict::Unreadable,
        "a size short of the file"
    );
    let mut extended = vp8x(0, 3, 2);
    extended.extend_from_slice(&chunk(b"VP8L", &picture));
    assert_eq!(judge(&riff(&extended)), Verdict::Draw);
    let mut wrong = vp8x(0, 30, 20);
    wrong.extend_from_slice(&chunk(b"VP8L", &picture));
    assert_eq!(
        judge(&riff(&wrong)),
        Verdict::Unreadable,
        "a canvas its picture does not fill"
    );
}

#[test]
fn a_moving_webp_counts_every_frame_the_decoder_decodes() {
    let mut dice = Dice(11);
    let frame = lossless(1000, 1000, &mut dice);
    let frames: Vec<_> = (0..20).map(|_| (0, 0, 1000, 1000, frame.clone())).collect();
    let many = animated_webp(1000, 1000, &frames).bytes;
    assert_eq!(judge(&many), Verdict::TooLarge);

    let mut trailing = many.clone();
    let tail = vp8x(0, 1000, 1000);
    trailing.extend_from_slice(&tail);
    let size = trailing.len() as u32 - 8;
    trailing[4..8].copy_from_slice(&size.to_le_bytes());
    assert_eq!(judge(&trailing), Verdict::Unreadable, "a second VP8X");
    assert_eq!(walked(&trailing), None, "a second VP8X");

    let mut empty = b"VP8X\x00\x00\x00\x00\x02\x00\x00\x00".to_vec();
    empty.extend_from_slice(&999u32.to_le_bytes()[..3]);
    empty.extend_from_slice(&1024u32.to_le_bytes()[..3]);
    empty.extend_from_slice(&chunk(b"ANIM", &[0; 6]));
    let frame = lossless(1000, 1025, &mut dice);
    for _ in 0..20 {
        empty.extend_from_slice(&anmf(0, 0, 1000, 1025, &frame));
    }
    assert_eq!(
        judge(&riff(&empty)),
        Verdict::Unreadable,
        "a VP8X of no bytes"
    );
    assert_eq!(walked(&riff(&empty)), None, "a VP8X of no bytes");
}

#[test]
fn a_canvas_of_two_to_the_twenty_four_is_too_large_however_many_frames() {
    let mut dice = Dice(3);
    let pixel = lossless(1, 1, &mut dice);
    let side = 1 << 24;
    let frames: Vec<_> = (0..65_536).map(|_| (0, 0, 1, 1, pixel.clone())).collect();
    let made = animated_webp(side, side, &frames);
    assert_eq!(walked(&made.bytes), Some(65_536));
    assert_eq!(judge(&made.bytes), Verdict::TooLarge);
}

/// A GIF of random size and frames, each inside the screen.
fn random_gif(dice: &mut Dice) -> Made {
    let (width, height) = (dice.up_to(40) as u16, dice.up_to(40) as u16);
    let global = !dice.chance(3);
    let frames: Vec<_> = (0..dice.up_to(5))
        .map(|_| {
            let across = dice.up_to(u32::from(width)) as u16;
            let down = dice.up_to(u32::from(height)) as u16;
            GifFrame {
                left: dice.below(u64::from(width - across) + 1) as u16,
                top: dice.below(u64::from(height - down) + 1) as u16,
                width: across,
                height: down,
                table: !global || dice.chance(2),
                interlaced: dice.chance(3),
            }
        })
        .collect();
    gif_of(width, height, global, &frames)
}

/// A WebP still or moving, of random size and frames, each on the canvas.
fn random_webp(dice: &mut Dice) -> Made {
    let (width, height) = (dice.up_to(24), dice.up_to(24));
    if dice.chance(3) {
        let picture = lossless(width, height, dice);
        let start = 20;
        let bytes = if dice.chance(2) {
            riff(&chunk(b"VP8L", &picture))
        } else {
            riff(&[vp8x(0, width, height), chunk(b"VP8L", &picture)].concat())
        };
        let start = if bytes[12..16] == *b"VP8X" {
            start + 18
        } else {
            start
        };
        return Made {
            pixels: std::iter::once(start..start + picture.len()).collect(),
            bytes,
        };
    }
    let frames: Vec<_> = (0..dice.up_to(5))
        .map(|_| {
            let left = dice.below(u64::from(width)) as u32 & !1;
            let top = dice.below(u64::from(height)) as u32 & !1;
            let across = dice.up_to(width - left);
            let down = dice.up_to(height - top);
            (left, top, across, down, lossless(across, down, dice))
        })
        .collect();
    animated_webp(width, height, &frames)
}

/// Ways to break a picture's bytes, each with whether it may touch its pixels' data:
/// cut short, a byte added at the end, a bit flipped, a byte taken out or put in, and a
/// byte outside the pixels' data changed.
fn broken(made: &Made, dice: &mut Dice) -> Vec<(Vec<u8>, bool)> {
    let bytes = &made.bytes;
    let at = dice.below(bytes.len() as u64) as usize;
    let mut out = Vec::new();
    out.push((bytes[..at].to_vec(), false));
    out.push(([&bytes[..], &[dice.below(256) as u8]].concat(), false));
    let mut flipped = bytes.clone();
    flipped[at] ^= 1 << dice.below(8);
    out.push((flipped, true));
    let mut cut = bytes.clone();
    cut.remove(at);
    out.push((cut, true));
    let mut grown = bytes.clone();
    grown.insert(at, dice.below(256) as u8);
    out.push((grown, true));
    if let Some(pixels) = made.pixels.first() {
        let outside = (0..bytes.len()).filter(|at| !pixels.contains(at)).count();
        let mut skip = dice.below(outside as u64) as usize;
        let at = (0..bytes.len())
            .filter(|at| made.pixels.iter().all(|pixels| !pixels.contains(at)))
            .find(|_| {
                let found = skip == 0;
                skip = skip.saturating_sub(1);
                found
            });
        if let Some(at) = at {
            let mut flipped = bytes.clone();
            flipped[at] = dice.below(256) as u8;
            out.push((flipped, false));
        }
    }
    out
}

#[test]
fn the_walk_counts_the_frames_the_decoder_decodes_and_the_decoder_ends() {
    let mut dice = Dice(0x5eed_1234_abcd);
    let mut checked = (0, 0, 0);
    for round in 0..400 {
        let made = if round % 2 == 0 {
            random_gif(&mut dice)
        } else {
            random_webp(&mut dice)
        };
        let frames = walked(&made.bytes).expect("a picture made whole is read whole");
        assert_eq!(
            decoded(&made.bytes),
            Some(frames as usize),
            "round {round}: every frame decodes"
        );
        checked.0 += 1;
        for (bytes, pixels) in broken(&made, &mut dice) {
            let Some(frames) = walked(&bytes) else {
                checked.2 += 1;
                continue;
            };
            checked.1 += 1;
            let read = decoded(&bytes);
            let read = read.unwrap_or_else(|| panic!("round {round}: the decoder ends"));
            // A GIF's codes are followed to their end; a WebP's frames are not decoded, and
            // the decoder stops at the first it cannot read.
            if pixels && bytes.starts_with(b"RIFF") {
                assert!(read <= frames as usize, "round {round}: no frame more");
            } else {
                assert_eq!(read, frames as usize, "round {round}: {bytes:?}");
            }
        }
    }
    assert!(
        checked.1 > 100,
        "{checked:?}: enough broken files still read"
    );
    assert!(checked.2 > 500, "{checked:?}: enough are refused");
}

/// A GIF `width` by `height` of `frames` frames of one pixel each.
fn dotted_gif(width: u16, height: u16, frames: usize) -> Vec<u8> {
    let dot = || GifFrame {
        left: 0,
        top: 0,
        width: 1,
        height: 1,
        table: false,
        interlaced: false,
    };
    let frames: Vec<_> = (0..frames).map(|_| dot()).collect();
    gif_of(width, height, true, &frames).bytes
}

/// The header of a lossless picture `width` by `height`, all the walk reads of it.
fn lossless_header(width: u32, height: u32) -> Vec<u8> {
    let bits = (width - 1) | ((height - 1) << 14);
    [&[0x2f][..], &bits.to_le_bytes()].concat()
}

/// A WebP `width` by `height` that moves when `frames` is some, with that many frames of a
/// pixel each.
fn dotted_webp(width: u32, height: u32, frames: Option<usize>) -> Vec<u8> {
    match frames {
        Some(frames) => {
            let dot = (0, 0, 1, 1, lossless(1, 1, &mut Dice(5)));
            animated_webp(width, height, &vec![dot; frames]).bytes
        }
        None => riff(&chunk(b"VP8L", &lossless_header(width, height))),
    }
}

#[test]
fn a_moving_picture_is_drawn_only_when_its_frames_hold_few_enough_pixels() {
    for (name, bytes, expected) in [
        ("eight.gif", dotted_gif(4096, 4096, 8), Verdict::TooLarge),
        ("wave.gif", dotted_gif(800, 500, 41), Verdict::TooLarge),
        ("short.gif", dotted_gif(800, 500, 40), Verdict::Draw),
        ("still.gif", dotted_gif(4096, 4000, 1), Verdict::Draw),
        (
            "many.webp",
            dotted_webp(1000, 1000, Some(17)),
            Verdict::TooLarge,
        ),
        ("few.webp", dotted_webp(1000, 1000, Some(16)), Verdict::Draw),
        ("still.webp", dotted_webp(4000, 4000, None), Verdict::Draw),
        ("wide.webp", dotted_webp(4097, 10, None), Verdict::TooLarge),
    ] {
        assert_eq!(judge(&bytes), expected, "{name}");
    }
}

#[test]
fn the_bytes_judged_are_the_bytes_handed_back_to_draw() {
    let bytes = dotted_gif(20, 10, 2);
    let path = std::env::temp_dir().join(format!("opsimath-moving-{}.gif", std::process::id()));
    std::fs::write(&path, &bytes).unwrap();
    let checked = read(&path);
    assert_eq!(checked.verdict, Verdict::Draw);
    assert_eq!(checked.picture, Some((Kind::Gif, bytes)));
    std::fs::write(&path, dotted_gif(4096, 4096, 8)).unwrap();
    assert_eq!(
        read(&path).picture,
        None,
        "nothing is kept of a refused picture"
    );
    std::fs::remove_file(&path).unwrap();
}
