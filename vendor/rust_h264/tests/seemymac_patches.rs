use rust_h264::nal::{parse_annex_b, NalUnit, NalUnitType};
use rust_h264::threading::ThreadedDecoder;

fn stream(name: &str) -> Vec<NalUnit<'static>> {
    let data = std::fs::read(format!("testdata/{name}")).unwrap();
    parse_annex_b(&data)
        .into_iter()
        .map(|n| NalUnit { nal_ref_idc: n.nal_ref_idc, nal_unit_type: n.nal_unit_type, rbsp: n.rbsp.into_owned().into() })
        .collect()
}

fn decoder(fill: bool, report: bool) -> ThreadedDecoder {
    let mut d = ThreadedDecoder::new(4);
    d.set_fill_truncated_p_slices(fill);
    d.set_low_delay(true);
    d.set_report_damaged_pictures(report);
    d
}

/// Decode like SeeMyMac does; returns (frames, errors).
fn run(d: &mut ThreadedDecoder, nals: &[NalUnit]) -> (usize, usize) {
    let (mut frames, mut errors) = (0, 0);
    for n in nals {
        match d.decode_nal(n) {
            Ok(v) => frames += v.len(),
            Err(_) => errors += 1,
        }
        d.end_picture();
        let (v, e) = d.poll();
        frames += v.len();
        errors += e.is_some() as usize;
    }
    frames += d.flush().len();
    (frames, errors)
}

fn slices(nals: &[NalUnit]) -> usize {
    nals.iter().filter(|n| n.nal_unit_type == NalUnitType::Slice || n.nal_unit_type == NalUnitType::SliceIdr).count()
}

#[test]
fn truncated_p_slices_fill_with_skips() {
    let mut nals = stream("bench_720p_300f_ponly.h264");
    let pictures = slices(&nals);
    for n in nals.iter_mut().filter(|n| n.nal_unit_type == NalUnitType::Slice) {
        let keep = n.rbsp.len() * 2 / 3;
        n.rbsp = n.rbsp[..keep].to_vec().into();
    }
    let (frames, errors) = run(&mut decoder(true, true), &nals);
    assert_eq!((frames, errors), (pictures, 0));
    let (_, errors) = run(&mut decoder(false, true), &nals);
    assert!(errors > 0, "without the fill, truncated slices are errors");
}

#[test]
fn damaged_pictures_are_reported_and_later_frames_kept() {
    let mut nals = stream("bench_720p_300f_ponly.h264");
    let pictures = slices(&nals);
    let mut damaged = 0;
    for (i, n) in nals.iter_mut().enumerate().filter(|(_, n)| n.nal_unit_type == NalUnitType::Slice) {
        if i % 40 == 0 {
            let mut b = n.rbsp.to_vec();
            let mid = b.len() / 2;
            let mut r = 0x9e3779b9u32 ^ i as u32;
            for x in &mut b[mid..] { r ^= r << 13; r ^= r >> 17; r ^= r << 5; *x = r as u8; }
            n.rbsp = b.into();
            damaged += 1;
        }
    }
    assert!(damaged > 0);
    let (frames, errors) = run(&mut decoder(true, true), &nals);
    assert!(errors > 0, "damaged pictures are reported");
    assert!(frames >= pictures - damaged, "{frames} frames of {pictures}, {damaged} damaged");
    let (frames, errors) = run(&mut decoder(true, false), &nals);
    assert_eq!((frames, errors), (pictures, 0), "upstream behaviour: concealed and output");
}
