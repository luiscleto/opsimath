//! What a GIF's blocks or a WebP's chunks say of its size and frames, read from start to
//! end without decoding a frame. A file is a GIF or WebP only when the walk reads all of it
//! as the decoders surfaces draw with read it: GIF's loops for ever on some blocks it cannot
//! read, and both make room for the size a frame's own header gives before they compare it.
//! The desktop app walks pictures by the same rules.

use std::io::{ErrorKind, Read, Result};

/// A picture's size, and how many frames a surface decodes of it, each as large as the
/// whole picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Walked {
    pub width: u32,
    pub height: u32,
    pub frames: u32,
}

/// Bytes read in order, a few at a time, and how many have been read.
struct Bytes<R> {
    reader: R,
    read: u64,
}

impl<R: Read> Bytes<R> {
    fn new(reader: R) -> Bytes<R> {
        Bytes { reader, read: 0 }
    }

    /// The next `count` bytes; none when the file ends first.
    fn take(&mut self, count: usize) -> Result<Option<Vec<u8>>> {
        let mut taken = vec![0; count];
        match self.reader.read_exact(&mut taken) {
            Ok(()) => {
                self.read += count as u64;
                Ok(Some(taken))
            }
            Err(err) if err.kind() == ErrorKind::UnexpectedEof => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn byte(&mut self) -> Result<Option<u8>> {
        Ok(self.take(1)?.map(|taken| taken[0]))
    }

    /// Reads past `count` bytes; false when the file ends first.
    fn skip(&mut self, count: u64) -> Result<bool> {
        let skipped = std::io::copy(&mut (&mut self.reader).take(count), &mut std::io::sink())?;
        self.read += skipped;
        Ok(skipped == count)
    }

    fn at_end(&mut self) -> Result<bool> {
        Ok(self.byte()?.is_none())
    }
}

fn le16(bytes: &[u8], at: usize) -> u32 {
    u32::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
}

fn le24(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], 0])
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The size in bytes of the colour table a GIF's packed flags give.
fn gif_table(flags: u8) -> u64 {
    if flags & 0x80 == 0 {
        0
    } else {
        3 << ((flags & 7) + 1)
    }
}

/// A GIF's screen and frames, when its bytes are exactly a header, a screen, extension
/// blocks the format defines and frames, each with well-formed blocks of data, and the
/// trailer, with nothing after it. Each frame lies inside the screen and has a colour
/// table, and its codes end, with none the decoder refuses, once they give all its pixels.
pub fn gif(bytes: impl Read) -> Result<Option<Walked>> {
    let mut bytes = Bytes::new(bytes);
    let Some(head) = bytes.take(6)? else {
        return Ok(None);
    };
    if head != b"GIF87a" && head != b"GIF89a" {
        return Ok(None);
    }
    let Some(screen) = bytes.take(7)? else {
        return Ok(None);
    };
    let (width, height, global) = (le16(&screen, 0), le16(&screen, 2), screen[4]);
    if !bytes.skip(gif_table(global))? {
        return Ok(None);
    }
    let mut frames: u32 = 0;
    loop {
        let read = match bytes.byte()? {
            Some(0x21) => match bytes.byte()? {
                // A graphic control block holds four bytes, and the decoder reads any
                // other for ever.
                Some(0xf9) => bytes
                    .take(6)?
                    .is_some_and(|control| control[0] == 4 && control[5] == 0),
                Some(0x01 | 0xfe | 0xff) => gif_blocks(&mut bytes, None)?,
                _ => false,
            },
            Some(0x2c) => {
                let read = gif_frame(&mut bytes, width, height, global)?;
                frames += 1;
                read
            }
            Some(0x3b) if frames > 0 && bytes.at_end()? => {
                return Ok(Some(Walked {
                    width,
                    height,
                    frames,
                }));
            }
            _ => false,
        };
        if !read {
            return Ok(None);
        }
    }
}

/// Reads one frame of a GIF, after its `0x2c`, on a screen `width` by `height` whose flags
/// are `global`; false when it is not one the decoder reads whole.
fn gif_frame(bytes: &mut Bytes<impl Read>, width: u32, height: u32, global: u8) -> Result<bool> {
    let Some(frame) = bytes.take(9)? else {
        return Ok(false);
    };
    let (left, top) = (le16(&frame, 0), le16(&frame, 2));
    let (across, down, flags) = (le16(&frame, 4), le16(&frame, 6), frame[8]);
    let inside = across > 0 && down > 0 && left + across <= width && top + down <= height;
    if !inside || (flags & 0x80 == 0 && global & 0x80 == 0) || !bytes.skip(gif_table(flags))? {
        return Ok(false);
    }
    let code_size = match bytes.byte()? {
        Some(code_size @ 2..=8) => code_size,
        _ => return Ok(false),
    };
    let mut codes = Lzw::new(code_size);
    Ok(gif_blocks(bytes, Some(&mut codes))?
        && codes.ended
        && codes.pixels == u64::from(across * down))
}

/// Reads a GIF's blocks of data, each its length and then that many bytes, up to the empty
/// one that ends them, following them as `codes` when given; false when they do not end,
/// or hold a code the decoder refuses.
fn gif_blocks(bytes: &mut Bytes<impl Read>, mut codes: Option<&mut Lzw>) -> Result<bool> {
    loop {
        let length = match bytes.byte()? {
            None => return Ok(false),
            Some(0) => return Ok(true),
            Some(length) => usize::from(length),
        };
        let Some(block) = bytes.take(length)? else {
            return Ok(false);
        };
        if let Some(codes) = codes.as_deref_mut()
            && block.iter().any(|byte| codes.read(*byte).is_none())
        {
            return Ok(false);
        }
    }
}

/// A GIF frame's LZW codes followed as GIF's decoder reads them, without making a pixel:
/// how many pixels they give, and whether the end code has come.
struct Lzw {
    code_size: u8,
    width: u8,
    next: u16,
    last: Option<u16>,
    /// How many pixels each code in the table gives.
    lengths: Vec<u32>,
    bits: u32,
    held: u8,
    pixels: u64,
    ended: bool,
}

impl Lzw {
    fn new(code_size: u8) -> Lzw {
        let mut lengths = vec![0; 4096];
        lengths[..1 << code_size].fill(1);
        Lzw {
            code_size,
            width: code_size + 1,
            next: (1 << code_size) + 2,
            last: None,
            lengths,
            bits: 0,
            held: 0,
            pixels: 0,
            ended: false,
        }
    }

    /// Reads the codes `byte` completes; none on a code the decoder refuses. Nothing after
    /// the end code is read, as the decoder reads nothing after it.
    fn read(&mut self, byte: u8) -> Option<()> {
        if self.ended {
            return Some(());
        }
        self.bits |= u32::from(byte) << self.held;
        self.held += 8;
        while !self.ended && self.held >= self.width {
            let code = (self.bits & ((1 << self.width) - 1)) as u16;
            self.bits >>= self.width;
            self.held -= self.width;
            self.code(code)?;
        }
        Some(())
    }

    fn code(&mut self, code: u16) -> Option<()> {
        let clear = 1 << self.code_size;
        if code == clear {
            self.width = self.code_size + 1;
            self.next = clear + 2;
            self.last = None;
            return Some(());
        }
        if code == clear + 1 {
            self.ended = true;
            return Some(());
        }
        let length = match self.last {
            None if code < self.next => 1,
            Some(_) if code < self.next => self.lengths[usize::from(code)],
            Some(last) if code == self.next => self.lengths[usize::from(last)] + 1,
            _ => return None,
        };
        if let Some(last) = self.last
            && self.next < 4096
        {
            self.lengths[usize::from(self.next)] = self.lengths[usize::from(last)] + 1;
            if self.next >= (1 << self.width) - 1 && self.width < 12 {
                self.width += 1;
            }
            self.next += 1;
        }
        self.pixels += u64::from(length);
        self.last = Some(code);
        Some(())
    }
}

/// What a WebP's walk keeps of one chunk: its name, the size its picture's own header
/// gives when it is a `VP8 ` or `VP8L` one, and the length of its data.
struct Chunk {
    name: [u8; 4],
    picture: Option<(u32, u32)>,
    length: u32,
}

/// A WebP's size and frames, when its RIFF size is the file's `length`, its chunks fill
/// it exactly, each padded to an even length, and they are what WebP's decoder reads as
/// this walk does. The first chunk decides the kind: a lone `VP8 ` or `VP8L` picture, or a
/// `VP8X` header of ten bytes, then one picture, or `ANIM` and frames in a row, which the
/// decoder reads one after another. No chunk but `ANMF` comes twice. Every picture's own
/// header gives the size it is drawn at, since the decoder makes room for that size before
/// it compares.
pub fn webp(bytes: impl Read, length: u64) -> Result<Option<Walked>> {
    let mut bytes = Bytes::new(bytes);
    let Some(head) = bytes.take(12)? else {
        return Ok(None);
    };
    if &head[..4] != b"RIFF" || &head[8..] != b"WEBP" || u64::from(le32(&head, 4)) + 8 != length {
        return Ok(None);
    }
    let Some((first, size)) = webp_chunk_head(&mut bytes)? else {
        return Ok(None);
    };
    if first == *b"VP8X" {
        return match (size, bytes.take(10)?) {
            (10, Some(header)) => webp_extended(&mut bytes, &header, length),
            _ => Ok(None),
        };
    }
    let Some((width, height)) = webp_picture(&mut bytes, first, size)? else {
        return Ok(None);
    };
    Ok((bytes.read == length).then_some(Walked {
        width,
        height,
        frames: 1,
    }))
}

/// The name and size of the next chunk; none when the file ends first.
fn webp_chunk_head(bytes: &mut Bytes<impl Read>) -> Result<Option<([u8; 4], u32)>> {
    Ok(bytes
        .take(8)?
        .map(|head| ([head[0], head[1], head[2], head[3]], le32(&head, 4))))
}

/// The size a `VP8 ` or `VP8L` chunk of `size` bytes gives in its own header, a key
/// frame's or a lossless picture's of version 0, read past it and its padding; none for
/// any other chunk.
fn webp_picture(
    bytes: &mut Bytes<impl Read>,
    name: [u8; 4],
    size: u32,
) -> Result<Option<(u32, u32)>> {
    let head = match &name {
        b"VP8 " if size >= 10 => bytes.take(10)?,
        b"VP8L" if size >= 5 => bytes.take(5)?,
        _ => return Ok(None),
    };
    let Some(head) = head else {
        return Ok(None);
    };
    let read = bytes.skip(u64::from(size) - head.len() as u64 + u64::from(size % 2))?;
    let picture = if name == *b"VP8 " {
        let key = head[0] & 1 == 0 && head[3..6] == [0x9d, 0x01, 0x2a];
        key.then(|| (le16(&head, 6) & 0x3fff, le16(&head, 8) & 0x3fff))
    } else {
        let bits = le32(&head, 1);
        (head[0] == 0x2f && bits >> 29 == 0)
            .then(|| ((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
    };
    Ok(picture.filter(|_| read))
}

/// The size and frames of a WebP `length` bytes long whose `VP8X` header is `header`, from
/// the chunks after it.
fn webp_extended(
    bytes: &mut Bytes<impl Read>,
    header: &[u8],
    length: u64,
) -> Result<Option<Walked>> {
    let flags = header[0];
    let (width, height) = (le24(header, 4) + 1, le24(header, 7) + 1);
    let mut chunks = vec![Chunk {
        name: *b"VP8X",
        picture: None,
        length: 10,
    }];
    let mut frames: u32 = 0;
    while bytes.read < length {
        let Some((name, size)) = webp_chunk_head(bytes)? else {
            return Ok(None);
        };
        let repeated = chunks.iter().any(|chunk| chunk.name == name);
        let after_frames = chunks.last().is_some_and(|chunk| chunk.name != *b"ANMF");
        if name == *b"ANMF" {
            if repeated && after_frames {
                return Ok(None);
            }
            if !webp_frame(bytes, size, width, height)? {
                return Ok(None);
            }
            frames += 1;
            chunks.push(Chunk {
                name,
                picture: None,
                length: size,
            });
            continue;
        }
        if repeated {
            return Ok(None);
        }
        let picture = match &name {
            b"VP8 " | b"VP8L" => match webp_picture(bytes, name, size)? {
                Some(picture) => Some(picture),
                None => return Ok(None),
            },
            _ => {
                if !bytes.skip(u64::from(size) + u64::from(size % 2))? {
                    return Ok(None);
                }
                None
            }
        };
        chunks.push(Chunk {
            name,
            picture,
            length: size,
        });
    }
    let named = |name: &[u8; 4]| chunks.iter().find(|chunk| chunk.name == *name);
    let metadata = (flags & 0x08 == 0 || named(b"EXIF").is_some())
        && (flags & 0x04 == 0 || named(b"XMP ").is_some());
    if !metadata {
        return Ok(None);
    }
    if flags & 0x02 == 0 {
        if named(b"ANIM").is_some() || named(b"ANMF").is_some() {
            return Ok(None);
        }
        let picture = match (named(b"VP8 "), named(b"VP8L"), named(b"ALPH")) {
            (Some(lossy), None, alpha) if alpha.is_some() || flags & 0x10 == 0 => lossy,
            (None, Some(lossless), None) => lossless,
            _ => return Ok(None),
        };
        return Ok(
            (picture.picture == Some((width, height))).then_some(Walked {
                width,
                height,
                frames: 1,
            }),
        );
    }
    let stills = [b"VP8 ", b"VP8L", b"ALPH"].map(|name| named(name).is_some());
    let anim = named(b"ANIM").map(|chunk| chunk.length);
    if stills.contains(&true) || anim != Some(6) || frames == 0 {
        return Ok(None);
    }
    Ok(Some(Walked {
        width,
        height,
        frames,
    }))
}

/// Reads one `ANMF` frame of `size` bytes, on a canvas `width` by `height`, and its padding;
/// false unless it lies on the canvas and holds a `VP8L` picture, or a `VP8 ` one with or
/// without its `ALPH`, of its own size, within the frame's chunk.
fn webp_frame(bytes: &mut Bytes<impl Read>, size: u32, width: u32, height: u32) -> Result<bool> {
    if size < 32 || size % 2 == 1 {
        return Ok(false);
    }
    let Some(frame) = bytes.take(16)? else {
        return Ok(false);
    };
    let (left, top) = (le24(&frame, 0) * 2, le24(&frame, 3) * 2);
    let (across, down) = (le24(&frame, 6) + 1, le24(&frame, 9) + 1);
    if left + across > width || top + down > height {
        return Ok(false);
    }
    let mut left_over = u64::from(size) - 16;
    let mut inner = |bytes: &mut Bytes<_>| -> Result<Option<([u8; 4], u32)>> {
        let Some((name, size)) = webp_chunk_head(bytes)? else {
            return Ok(None);
        };
        let whole = 8 + u64::from(size) + u64::from(size % 2);
        if whole > left_over {
            return Ok(None);
        }
        left_over -= whole;
        Ok(Some((name, size)))
    };
    let mut picture = inner(bytes)?;
    if let Some((name, size)) = picture
        && name == *b"ALPH"
    {
        if !bytes.skip(u64::from(size) + u64::from(size % 2))? {
            return Ok(false);
        }
        picture = inner(bytes)?.filter(|(name, _)| name == b"VP8 ");
    }
    let Some((name, size)) = picture else {
        return Ok(false);
    };
    let drawn = webp_picture(bytes, name, size)?;
    Ok(drawn == Some((across, down)) && bytes.skip(left_over)?)
}
