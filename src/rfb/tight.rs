//! Tight rectangles for the client's negotiated 32-bit RGB pixel format.

use super::{grow_scratch, rd_u8};
use anyhow::{bail, ensure, Result};
use image::{codecs::jpeg::JpegDecoder, ImageDecoder};
use std::io::{Cursor, Read};
use std::time::{Duration, Instant};

pub(super) const ENCODING: i32 = 7;
pub(super) const QUALITY: i32 = -26; // Tight quality level 6.

#[derive(Default)]
pub(super) struct Tight {
    streams: [Option<flate2::Decompress>; 4],
    wire: Vec<u8>,
    filtered: Vec<u8>,
    pixels: Vec<u8>,
    /// Time spent decoding (after each rectangle's bytes were read) since [`Tight::take_time`].
    time: Duration,
}

fn compact(reader: &mut impl Read) -> Result<usize> {
    let first = usize::from(rd_u8(reader)?);
    if first < 128 {
        return Ok(first);
    }
    let second = usize::from(rd_u8(reader)?);
    let high = if second & 128 != 0 {
        usize::from(rd_u8(reader)?) << 14
    } else {
        0
    };
    Ok((first & 127) | ((second & 127) << 7) | high)
}

fn color(rgb: &[u8]) -> [u8; 4] {
    [rgb[2], rgb[1], rgb[0], 255]
}

impl Tight {
    /// Decoding time since the last call, for the stats meter (as [`super::Zrle::take_time`]).
    pub(super) fn take_time(&mut self) -> Duration {
        std::mem::take(&mut self.time)
    }

    pub(super) fn read(&mut self, reader: &mut impl Read, w: u32, h: u32) -> Result<&[u8]> {
        ensure!(
            w > 0 && h > 0 && w <= 2048 && u64::from(w) * u64::from(h) <= 16 << 20,
            "Tight rectangle exceeds limits"
        );
        let (width, height) = (w as usize, h as usize);
        let count = width * height;
        let control = rd_u8(reader)?;
        for i in 0..4 {
            if control & (1 << i) != 0 {
                self.streams[i] = None;
            }
        }
        let mode = control >> 4;
        self.pixels.clear();
        let decoding;
        match mode {
            8 => {
                let mut rgb = [0; 3];
                reader.read_exact(&mut rgb)?;
                decoding = Instant::now();
                self.pixels.resize(count * 4, 0);
                for pixel in self.pixels.chunks_exact_mut(4) {
                    pixel.copy_from_slice(&color(&rgb));
                }
            }
            9 => {
                let len = compact(reader)?;
                grow_scratch(&mut self.wire, len);
                reader.read_exact(&mut self.wire[..len])?;
                decoding = Instant::now();
                let jpeg = JpegDecoder::new(Cursor::new(&self.wire[..len]))?;
                ensure!(
                    jpeg.dimensions() == (w, h),
                    "Tight JPEG dimensions don't match rectangle"
                );
                let rgb = image::DynamicImage::from_decoder(jpeg)?.into_rgb8();
                for pixel in rgb.as_raw().chunks_exact(3) {
                    self.pixels.extend_from_slice(&color(pixel));
                }
            }
            0..=7 => {
                let filter = if mode & 4 != 0 { rd_u8(reader)? } else { 0 };
                let mut palette = [0; 768];
                let mut colors = 0;
                let row = match filter {
                    0 | 2 => width * 3,
                    1 => {
                        colors = usize::from(rd_u8(reader)?) + 1;
                        ensure!(colors >= 2, "invalid Tight palette");
                        reader.read_exact(&mut palette[..colors * 3])?;
                        if colors == 2 {
                            width.div_ceil(8)
                        } else {
                            width
                        }
                    }
                    _ => bail!("unsupported Tight filter {filter}"),
                };
                let len = row * height;
                grow_scratch(&mut self.filtered, len + 1);
                let data = &mut self.filtered[..len];
                if len < 12 {
                    reader.read_exact(data)?;
                    decoding = Instant::now();
                } else {
                    let compressed = compact(reader)?;
                    grow_scratch(&mut self.wire, compressed);
                    reader.read_exact(&mut self.wire[..compressed])?;
                    decoding = Instant::now();
                    let stream = self.streams[usize::from(mode & 3)]
                        .get_or_insert_with(|| flate2::Decompress::new(true));
                    let (before_in, before_out) = (stream.total_in(), stream.total_out());
                    stream.decompress(
                        &self.wire[..compressed],
                        &mut self.filtered[..len + 1],
                        flate2::FlushDecompress::Sync,
                    )?;
                    ensure!(
                        stream.total_in() - before_in == compressed as u64
                            && stream.total_out() - before_out == len as u64,
                        "invalid Tight decompressed length"
                    );
                }

                let data = &mut self.filtered[..len];
                if filter == 2 {
                    for y in 0..height {
                        for x in 0..row {
                            let i = y * row + x;
                            let left = if x >= 3 { i16::from(data[i - 3]) } else { 0 };
                            let up = if y > 0 { i16::from(data[i - row]) } else { 0 };
                            let diagonal = if x >= 3 && y > 0 {
                                i16::from(data[i - row - 3])
                            } else {
                                0
                            };
                            data[i] =
                                data[i].wrapping_add((left + up - diagonal).clamp(0, 255) as u8);
                        }
                    }
                }
                if filter == 1 {
                    for line in data.chunks_exact(row) {
                        for x in 0..width {
                            let index = if colors == 2 {
                                usize::from((line[x / 8] >> (7 - x % 8)) & 1)
                            } else {
                                usize::from(line[x])
                            };
                            ensure!(index < colors, "Tight palette index out of range");
                            self.pixels.extend_from_slice(&color(&palette[index * 3..]));
                        }
                    }
                } else {
                    for pixel in data.chunks_exact(3) {
                        self.pixels.extend_from_slice(&color(pixel));
                    }
                }
            }
            _ => bail!("unsupported Tight compression {mode}"),
        }
        self.time += decoding.elapsed();
        Ok(&self.pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_length(out: &mut Vec<u8>, bytes: &[u8]) {
        let n = bytes.len();
        out.push((n & 127) as u8 | if n >= 128 { 128 } else { 0 });
        if n >= 128 {
            out.push(((n >> 7) & 127) as u8 | if n >= 16384 { 128 } else { 0 });
        }
        if n >= 16384 {
            out.push((n >> 14) as u8);
        }
        out.extend(bytes);
    }

    #[test]
    fn tight_fill_copy_palette_and_gradient() {
        let mut tight = Tight::default();
        assert_eq!(
            tight.read(&mut &[0x80, 42, 3, 11][..], 2, 1).unwrap(),
            [11, 3, 42, 255].repeat(2)
        );
        assert_eq!(
            tight.read(&mut &[0, 12, 13, 14][..], 1, 1).unwrap(),
            [14, 13, 12, 255]
        );
        // Two rows of three pixels, with an independent bit-packed byte on each row.
        let palette = [0x40, 1, 1, 10, 20, 30, 40, 50, 60, 0b1010_0000, 0b0100_0000];
        let pixels = tight.read(&mut &palette[..], 3, 2).unwrap();
        assert_eq!(
            pixels,
            [
                60, 50, 40, 255, 30, 20, 10, 255, 60, 50, 40, 255, 30, 20, 10, 255, 60, 50, 40,
                255, 30, 20, 10, 255
            ]
        );
        let gradient = [0x40, 2, 250, 20, 30, 10, 5, 15];
        assert_eq!(
            tight.read(&mut &gradient[..], 2, 1).unwrap(),
            [30, 20, 250, 255, 45, 25, 4, 255]
        );
        assert!(tight
            .read(
                &mut &[0x40, 1, 2, 10, 0, 0, 20, 0, 0, 30, 0, 0, 3][..],
                1,
                1
            )
            .is_err());
    }

    #[test]
    fn tight_streams_persist_independently_and_fill_resets_one() {
        let mut tight = Tight::default();
        let mut encoders: [flate2::Compress; 2] =
            std::array::from_fn(|_| flate2::Compress::new(flate2::Compression::default(), true));
        for (stream, value) in [(0, 9), (1, 54), (0, 22), (1, 87), (0, 38)] {
            if value == 38 {
                tight.read(&mut &[0x81, 5, 6, 7][..], 1, 1).unwrap();
                encoders[0].reset();
            }
            let mut data = Vec::with_capacity(128);
            encoders[stream]
                .compress_vec(&[value; 24], &mut data, flate2::FlushCompress::Sync)
                .unwrap();
            let mut packet = vec![(stream as u8) << 4];
            add_length(&mut packet, &data);
            assert_eq!(
                tight.read(&mut &packet[..], 4, 2).unwrap(),
                [value, value, value, 255].repeat(8)
            );
        }
    }

    #[test]
    fn tight_jpeg_checks_dimensions_before_decoding_pixels() {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 82)
            .encode(
                &[32, 64, 96].repeat(64),
                8,
                8,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        let mut packet = vec![0x9f];
        add_length(&mut packet, &jpeg);
        let mut decoder = Tight::default();
        assert!(decoder.read(&mut &packet[..], 8, 7).is_err());
        let decoded = decoder.read(&mut &packet[..], 8, 8).unwrap();
        assert_eq!(decoded.len(), 8 * 8 * 4);
        assert!(decoded.chunks_exact(4).all(|p| p[0].abs_diff(96) <= 2
            && p[1].abs_diff(64) <= 2
            && p[2].abs_diff(32) <= 2
            && p[3] == 255));
        assert!(decoder.read(&mut &[0x90, 4, 1, 2, 3, 4][..], 8, 8).is_err());
    }
}
