//! CPU benchmark of the decode and pixel paths, for comparing builds of the same source (for
//! example the x86 and x64 Windows builds, see PERFORMANCE_PLAN.md W1). It is ignored by default:
//!
//! ```text
//! cargo test --locked --release --lib --target <triple> arch_benchmark -- --ignored --nocapture
//! ```
//!
//! Each line reports `bench <name> median_us=<..> p95_us=<..> samples=<..>` for one workload.

use std::time::{Duration, Instant};

const SAMPLES: usize = 30;
const WARMUP: usize = 3;

fn report(name: &str, mut times: Vec<Duration>) {
    times.sort();
    let us = |d: Duration| d.as_secs_f64() * 1e6;
    let median = us(times[times.len() / 2]);
    let p95 = us(times[(times.len() * 95 / 100).min(times.len() - 1)]);
    println!("bench {name} median_us={median:.1} p95_us={p95:.1} samples={}", times.len());
}

fn time(name: &str, mut run: impl FnMut()) {
    for _ in 0..WARMUP {
        run();
    }
    let times = (0..SAMPLES)
        .map(|_| {
            let t = Instant::now();
            run();
            t.elapsed()
        })
        .collect();
    report(name, times);
}

/// Deterministic, varied bytes (a simple LCG), so no workload is all zeros.
fn pattern(len: usize, seed: u32) -> Vec<u8> {
    let mut x = seed;
    (0..len)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect()
}

/// Raw NAL units (without start codes) of an Annex B stream.
fn split_annex_b(d: &[u8]) -> Vec<Vec<u8>> {
    let mut starts: Vec<usize> = d.windows(3).enumerate().filter(|(_, w)| *w == [0, 0, 1]).map(|(i, _)| i + 3).collect();
    starts.push(d.len() + 3);
    starts
        .windows(2)
        .map(|w| {
            let mut n = d[w[0]..w[1] - 3].to_vec();
            while n.last() == Some(&0) {
                n.pop();
            }
            n
        })
        .collect()
}

/// One ZRLE rectangle of `w`×`h`: alternating solid and raw 64×64 tiles, the mix desktops send.
fn zrle_rect(w: u32, h: u32) -> Vec<u8> {
    let mut raw = vec![];
    let noise = pattern(64 * 64 * 3, 7);
    let mut n = 0;
    for ty in (0..h).step_by(64) {
        for tx in (0..w).step_by(64) {
            let (tw, th) = ((w - tx).min(64) as usize, (h - ty).min(64) as usize);
            if n % 2 == 0 {
                raw.push(1);
                raw.extend([n as u8, 40, 200]);
            } else {
                raw.push(0);
                raw.extend_from_slice(&noise[..tw * th * 3]);
            }
            n += 1;
        }
    }
    raw
}

fn zlib_chunk(comp: &mut flate2::Compress, raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + 1024);
    comp.compress_vec(raw, &mut out, flate2::FlushCompress::Sync).unwrap();
    out
}

#[test]
#[ignore = "CPU benchmark; run with --ignored --nocapture in a release build"]
fn arch_benchmark() {
    use crate::hp::decode::{yuv444_to_bgra, yuv_to_bgra, Codec, VideoDecoder};

    println!("bench-target arch={} pointer_bits={}", std::env::consts::ARCH, usize::BITS);

    // YUV → BGRA colour conversion, as the software video path does for every picture.
    let (w, h) = (1920usize, 1080usize);
    let (y, u, v) = (pattern(w * h, 1), pattern(w * h / 4, 2), pattern(w * h / 4, 3));
    let mut out = vec![0u8; w * h * 4];
    time("yuv420_to_bgra_1080p", || {
        yuv_to_bgra(&y, &u, &v, w, w / 2, w / 2, w, h, &mut out);
        std::hint::black_box(&mut out);
    });
    let (u4, v4) = (pattern(w * h, 4), pattern(w * h, 5));
    time("yuv444_to_bgra_1080p", || {
        yuv444_to_bgra(&y, &u4, &v4, w, w, h, &mut out);
        std::hint::black_box(&mut out);
    });

    // The bundled H.264 (64×48) and HEVC 4:4:4 (160×96) clips, 20 passes per sample.
    let h264 = split_annex_b(include_bytes!("hp/testdata/selftest.h264"));
    let hevc = split_annex_b(include_bytes!("hp/testdata/selftest444.h265"));
    // H.264 takes its SPS and PPS up front; HEVC finds its parameter sets in the stream.
    let avc_params = vec![h264.iter().find(|n| n[0] & 0x1f == 7).unwrap().clone(), h264.iter().find(|n| n[0] & 0x1f == 8).unwrap().clone()];
    let h264_slices: Vec<Vec<u8>> = h264.iter().filter(|n| matches!(n[0] & 0x1f, 1 | 5)).cloned().collect();
    let decode = |codec: Codec, params: &[Vec<u8>], nals: &[Vec<u8>], is_vcl: fn(&[u8]) -> bool| -> usize {
        let (mut bgra, mut pictures) = (vec![], 0);
        for _ in 0..20 {
            let mut d = VideoDecoder::software(codec, params);
            let mut au = vec![];
            for n in nals {
                let vcl = is_vcl(n);
                au.push(n.clone());
                if vcl {
                    pictures += d.feed_au(&std::mem::take(&mut au), &mut bgra).unwrap().is_some() as usize;
                }
            }
            pictures += d.finish(&mut bgra).unwrap().is_some() as usize;
        }
        pictures
    };
    assert!(decode(Codec::Avc, &avc_params, &h264_slices, |_| true) >= 20, "the H.264 clip decoded no pictures");
    assert!(decode(Codec::Hevc, &[], &hevc, |n| crate::hp::decode::hevc_type(n) <= 31) >= 20, "the HEVC clip decoded no pictures");
    time("h264_clip_x20", || {
        decode(Codec::Avc, &avc_params, &h264_slices, |_| true);
    });
    time("hevc444_clip_x20", || {
        decode(Codec::Hevc, &[], &hevc, |n| crate::hp::decode::hevc_type(n) <= 31);
    });

    // ZRLE: one full 1080p rectangle per sample on a persistent zlib stream.
    let raw = zrle_rect(1920, 1080);
    let mut comp = flate2::Compress::new(flate2::Compression::fast(), true);
    let chunks: Vec<Vec<u8>> = (0..WARMUP + SAMPLES).map(|_| zlib_chunk(&mut comp, &raw)).collect();
    let mut zrle = crate::rfb::Zrle::new();
    let mut next = chunks.iter();
    time("zrle_1080p", || {
        let px = zrle.decode(next.next().unwrap(), 1920, 1080).unwrap();
        assert_eq!(px.len(), 1920 * 1080 * 4);
    });

    // RDP publication: copy a 1080p desktop with alpha normalisation.
    let src = pattern(w * h * 4, 6);
    let mut dst = vec![0u8; w * h * 4];
    time("rdp_opaque_copy_1080p", || {
        for (d, s) in dst.chunks_exact_mut(w * 4).zip(src.chunks_exact(w * 4)) {
            crate::rdp::copy_opaque_row(d, std::hint::black_box(s));
        }
        // Otherwise the optimiser drops copies nothing reads.
        std::hint::black_box(&mut dst);
    });
}
