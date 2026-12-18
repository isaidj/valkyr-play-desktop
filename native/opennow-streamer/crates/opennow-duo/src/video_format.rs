//! The host's real video format, read from the bitstream the guest receives.
//!
//! The guest used to start its decoder as 8-bit SDR BT.709 whatever the host streamed. A host
//! whose GFN session is 10-bit or HDR (an Android phone with HDR or 10-bit color on) then showed
//! washed-out or over-contrasted colors on the guest. The sequence parameter set says what the
//! stream really is, so the guest reads it from each keyframe and starts (or restarts) its decoder
//! to match.

use crate::media::GuestVideoCodec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuestVideoFormat {
    pub bit_depth: u8,
    pub full_range: bool,
    /// SMPTE ST 2084 (PQ) transfer: HDR10.
    pub hdr_pq: bool,
    /// BT.2020 primaries or matrix.
    pub bt2020: bool,
    /// 4:4:4 chroma (GFN's 4:4:4 color option); otherwise 4:2:0.
    pub yuv444: bool,
}

impl Default for GuestVideoFormat {
    /// What every GFN SDR session sends: 8-bit limited-range BT.709.
    fn default() -> Self {
        Self {
            bit_depth: 8,
            full_range: false,
            hdr_pq: false,
            bt2020: false,
            yuv444: false,
        }
    }
}

const TRANSFER_PQ: u8 = 16;
const PRIMARIES_BT2020: u8 = 9;
const MATRIX_BT2020_NCL: u8 = 9;
const MATRIX_BT2020_CL: u8 = 10;

/// Reads the format from a keyframe's parameter sets. `None` when the frame carries none (or the
/// codec is not parsed); the caller keeps what it had.
pub fn probe(codec: GuestVideoCodec, annex_b: &[u8]) -> Option<GuestVideoFormat> {
    match codec {
        GuestVideoCodec::H265 => nal_units(annex_b)
            .find(|nal| nal.len() > 2 && (nal[0] >> 1) & 0x3f == 33)
            .and_then(|nal| parse_hevc_sps(&unescape(&nal[2..]))),
        // GFN's H.264 is always 8-bit SDR; AV1 keeps the default until it is parsed too.
        GuestVideoCodec::H264 | GuestVideoCodec::Av1 => None,
    }
}

pub(crate) fn nal_units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut units = Vec::with_capacity(starts.len());
    for (n, &start) in starts.iter().enumerate() {
        let mut end = starts.get(n + 1).map_or(data.len(), |next| next - 3);
        while end > start && data[end - 1] == 0 {
            end -= 1;
        }
        units.push(&data[start..end]);
    }
    units.into_iter()
}

/// Removes emulation-prevention bytes (00 00 03 -> 00 00).
fn unescape(rbsp: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rbsp.len());
    let mut zeros = 0;
    for &b in rbsp {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.pos / 8)?;
        let bit = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Some(u32::from(bit))
    }

    fn bits(&mut self, n: u32) -> Option<u32> {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Some(v)
    }

    fn flag(&mut self) -> Option<bool> {
        Some(self.bit()? == 1)
    }

    fn skip(&mut self, n: usize) -> Option<()> {
        self.pos += n;
        (self.pos <= self.data.len() * 8).then_some(())
    }

    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some(((1u64 << zeros) - 1 + u64::from(self.bits(zeros)?)) as u32)
    }

    fn se(&mut self) -> Option<i32> {
        let k = self.ue()?;
        Some(if k % 2 == 1 {
            k.div_ceil(2) as i32
        } else {
            -((k / 2) as i32)
        })
    }
}

fn skip_profile_tier_level(r: &mut Bits, max_sub_layers_minus1: u32) -> Option<()> {
    r.skip(2 + 1 + 5 + 32 + 4 + 43 + 1 + 8)?;
    let mut profile_present = [false; 8];
    let mut level_present = [false; 8];
    for i in 0..max_sub_layers_minus1 as usize {
        profile_present[i] = r.flag()?;
        level_present[i] = r.flag()?;
    }
    if max_sub_layers_minus1 > 0 {
        for _ in max_sub_layers_minus1..8 {
            r.skip(2)?;
        }
    }
    for i in 0..max_sub_layers_minus1 as usize {
        if profile_present[i] {
            r.skip(88)?;
        }
        if level_present[i] {
            r.skip(8)?;
        }
    }
    Some(())
}

fn skip_scaling_list_data(r: &mut Bits) -> Option<()> {
    for size_id in 0..4 {
        let step = if size_id == 3 { 3 } else { 1 };
        let mut matrix_id = 0;
        while matrix_id < 6 {
            if !r.flag()? {
                r.ue()?;
            } else {
                let coef = 64.min(1 << (4 + (size_id << 1)));
                if size_id > 1 {
                    r.se()?;
                }
                for _ in 0..coef {
                    r.se()?;
                }
            }
            matrix_id += step;
        }
    }
    Some(())
}

/// Skips `st_ref_pic_set(idx)`; `deltas[i]` is NumDeltaPocs of set i.
fn skip_st_ref_pic_set(r: &mut Bits, idx: usize, deltas: &mut Vec<u32>) -> Option<()> {
    let inter = idx != 0 && r.flag()?;
    if inter {
        // Only parsed inside the SPS, so delta_idx_minus1 is absent.
        r.flag()?; // delta_rps_sign
        r.ue()?; // abs_delta_rps_minus1
        let ref_deltas = *deltas.get(idx - 1)?;
        let mut count = 0;
        for _ in 0..=ref_deltas {
            let used = r.flag()?;
            let use_delta = if used { true } else { r.flag()? };
            if use_delta {
                count += 1;
            }
        }
        deltas.push(count);
    } else {
        let neg = r.ue()?;
        let pos = r.ue()?;
        if neg > 16 || pos > 16 {
            return None;
        }
        for _ in 0..neg + pos {
            r.ue()?;
            r.flag()?;
        }
        deltas.push(neg + pos);
    }
    Some(())
}

/// H.265 seq_parameter_set_rbsp (ITU-T H.265 7.3.2.2) as far as the VUI video signal type.
fn parse_hevc_sps(rbsp: &[u8]) -> Option<GuestVideoFormat> {
    let mut r = Bits::new(rbsp);
    r.skip(4)?; // sps_video_parameter_set_id
    let max_sub_layers_minus1 = r.bits(3)?;
    r.skip(1)?;
    skip_profile_tier_level(&mut r, max_sub_layers_minus1)?;
    r.ue()?; // sps_seq_parameter_set_id
    let chroma_format_idc = r.ue()?;
    if chroma_format_idc == 3 {
        r.skip(1)?;
    }
    r.ue()?;
    r.ue()?; // width, height
    if r.flag()? {
        for _ in 0..4 {
            r.ue()?;
        }
    }
    let bit_depth = 8 + r.ue()?;
    r.ue()?; // bit_depth_chroma_minus8
    let mut format = GuestVideoFormat {
        bit_depth: bit_depth.min(16) as u8,
        yuv444: chroma_format_idc == 3,
        ..GuestVideoFormat::default()
    };
    let log2_max_poc_lsb = r.ue()? + 4;
    let ordering_all = r.flag()?;
    let first = if ordering_all {
        0
    } else {
        max_sub_layers_minus1
    };
    for _ in first..=max_sub_layers_minus1 {
        r.ue()?;
        r.ue()?;
        r.ue()?;
    }
    for _ in 0..6 {
        r.ue()?;
    }
    if r.flag()? && r.flag()? {
        skip_scaling_list_data(&mut r)?;
    }
    r.skip(2)?; // amp, sao
    if r.flag()? {
        // pcm
        r.skip(8)?;
        r.ue()?;
        r.ue()?;
        r.skip(1)?;
    }
    let num_sets = r.ue()?;
    if num_sets > 64 {
        return Some(format);
    }
    let mut deltas = Vec::new();
    for idx in 0..num_sets as usize {
        skip_st_ref_pic_set(&mut r, idx, &mut deltas)?;
    }
    if r.flag()? {
        let n = r.ue()?;
        for _ in 0..n.min(33) {
            r.skip(log2_max_poc_lsb as usize + 1)?;
        }
    }
    r.skip(2)?; // temporal_mvp, strong_intra_smoothing
    if !r.flag()? {
        return Some(format); // no VUI: defaults
    }
    if r.flag()? {
        // aspect_ratio_info
        if r.bits(8)? == 255 {
            r.skip(32)?;
        }
    }
    if r.flag()? {
        r.skip(1)?; // overscan
    }
    if r.flag()? {
        // video_signal_type_present_flag
        r.skip(3)?;
        format.full_range = r.flag()?;
        if r.flag()? {
            let primaries = r.bits(8)? as u8;
            let transfer = r.bits(8)? as u8;
            let matrix = r.bits(8)? as u8;
            format.hdr_pq = transfer == TRANSFER_PQ;
            format.bt2020 = primaries == PRIMARIES_BT2020
                || matrix == MATRIX_BT2020_NCL
                || matrix == MATRIX_BT2020_CL;
        }
    }
    Some(format)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes bits MSB-first, for building SPS fixtures.
    #[derive(Default)]
    struct W {
        bytes: Vec<u8>,
        n: usize,
    }
    impl W {
        fn bit(&mut self, b: u32) {
            if self.n % 8 == 0 {
                self.bytes.push(0);
            }
            if b & 1 == 1 {
                *self.bytes.last_mut().unwrap() |= 0x80 >> (self.n % 8);
            }
            self.n += 1;
        }
        fn bits(&mut self, v: u32, n: u32) {
            for i in (0..n).rev() {
                self.bit(v >> i);
            }
        }
        fn ue(&mut self, v: u32) {
            let x = v + 1;
            let len = 32 - x.leading_zeros();
            self.bits(0, len - 1);
            self.bits(x, len);
        }
    }

    /// A Main/Main10 SPS shaped like GFN's: one sub-layer, one short-term RPS, VUI with the given
    /// video signal type (`None` = no colour description).
    fn hevc_sps(bit_depth: u32, signal: Option<(bool, u8, u8, u8)>) -> Vec<u8> {
        let mut w = W::default();
        w.bits(0, 4);
        w.bits(0, 3); // max_sub_layers_minus1
        w.bit(1);
        // profile_tier_level(1, 0): 96 bits
        w.bits(0, 2);
        w.bit(0);
        w.bits(if bit_depth == 10 { 2 } else { 1 }, 5);
        w.bits(0x6000_0000, 32);
        w.bits(0b1001, 4);
        w.bits(0, 32);
        w.bits(0, 11);
        w.bit(0);
        w.bits(153, 8);
        w.ue(0); // sps id
        w.ue(1); // 4:2:0
        w.ue(1920);
        w.ue(1088);
        w.bit(1); // conformance window
        w.ue(0);
        w.ue(0);
        w.ue(0);
        w.ue(4);
        w.ue(bit_depth - 8);
        w.ue(bit_depth - 8);
        w.ue(4); // log2_max_poc_lsb_minus4
        w.bit(1);
        w.ue(1);
        w.ue(0);
        w.ue(0);
        for v in [0, 3, 0, 3, 0, 0] {
            w.ue(v);
        }
        w.bit(0); // scaling_list_enabled
        w.bit(0);
        w.bit(1); // amp, sao
        w.bit(0); // pcm
        w.ue(2); // two short-term RPS, the second predicted from the first
        w.ue(1);
        w.ue(0);
        w.ue(0);
        w.bit(1);
        w.bit(1); // inter_ref_pic_set_prediction_flag
        w.bit(0);
        w.ue(0);
        w.bit(1);
        w.bit(0);
        w.bit(1); // used_by_curr_pic_flag[1]=0, use_delta_flag=1
        w.bit(0); // long_term_ref_pics_present
        w.bit(1);
        w.bit(0); // temporal_mvp, strong_intra
        w.bit(1); // vui present
        w.bit(0); // aspect
        w.bit(0); // overscan
        match signal {
            None => w.bit(0),
            Some((full, primaries, transfer, matrix)) => {
                w.bit(1);
                w.bits(5, 3);
                w.bit(u32::from(full));
                w.bit(1);
                w.bits(u32::from(primaries), 8);
                w.bits(u32::from(transfer), 8);
                w.bits(u32::from(matrix), 8);
            }
        }
        w.bits(0, 16); // rest of VUI / trailing, irrelevant
        // Annex B: start code + NAL header (type 33) + payload with emulation prevention.
        let mut out = vec![0, 0, 0, 1, 33 << 1, 1];
        let mut zeros = 0;
        for b in w.bytes {
            if zeros >= 2 && b <= 3 {
                out.push(3);
                zeros = 0;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            out.push(b);
        }
        // A following IDR slice NAL, which must be ignored.
        out.extend_from_slice(&[0, 0, 1, 19 << 1, 1, 0xaf, 0x00, 0x00, 0x03, 0x01]);
        out
    }

    #[test]
    fn reads_8_bit_sdr() {
        let f = probe(GuestVideoCodec::H265, &hevc_sps(8, Some((false, 1, 1, 1)))).unwrap();
        assert_eq!(f, GuestVideoFormat::default());
    }

    #[test]
    fn reads_10_bit_hdr10() {
        let f = probe(
            GuestVideoCodec::H265,
            &hevc_sps(10, Some((false, 9, 16, 9))),
        )
        .unwrap();
        assert_eq!(
            f,
            GuestVideoFormat {
                bit_depth: 10,
                hdr_pq: true,
                bt2020: true,
                ..GuestVideoFormat::default()
            }
        );
    }

    #[test]
    fn reads_10_bit_sdr_full_range() {
        let f = probe(GuestVideoCodec::H265, &hevc_sps(10, Some((true, 1, 1, 1)))).unwrap();
        assert_eq!(f.bit_depth, 10);
        assert!(f.full_range);
        assert!(!f.hdr_pq);
    }

    #[test]
    fn missing_colour_description_keeps_sdr_defaults() {
        let f = probe(GuestVideoCodec::H265, &hevc_sps(10, None)).unwrap();
        assert_eq!(f.bit_depth, 10);
        assert!(!f.hdr_pq && !f.bt2020 && !f.full_range);
    }

    fn fixture(path: &str) -> Vec<u8> {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../");
        std::fs::read(format!("{root}{path}")).expect("fixture")
    }

    /// Real encoder output (ffprobe: p010 PQ = 10-bit tv bt2020nc/smpte2084/bt2020, p010 SDR =
    /// 10-bit tv bt709, y410 = 10-bit 4:4:4 tv bt709, cuda = 8-bit without colour description).
    #[test]
    fn reads_real_encoder_streams() {
        let probe_dir = "opennow-streamer-platform-windows/fixtures/probe/";
        let pq = probe(
            GuestVideoCodec::H265,
            &fixture(&format!("{probe_dir}hevc-p010-pq.hevc")),
        );
        assert_eq!(
            pq,
            Some(GuestVideoFormat {
                bit_depth: 10,
                hdr_pq: true,
                bt2020: true,
                ..GuestVideoFormat::default()
            })
        );
        for (name, yuv444) in [("hevc-p010-sdr.hevc", false), ("hevc-y410-sdr.hevc", true)] {
            let sdr = probe(
                GuestVideoCodec::H265,
                &fixture(&format!("{probe_dir}{name}")),
            );
            let expected = GuestVideoFormat {
                bit_depth: 10,
                yuv444,
                ..GuestVideoFormat::default()
            };
            assert_eq!(sdr, Some(expected), "{name}");
        }
        let cuda = probe(
            GuestVideoCodec::H265,
            &fixture("opennow-streamer-platform-linux/src/video/fixtures/cuda_probe.hevc"),
        );
        assert_eq!(cuda, Some(GuestVideoFormat::default()));
    }

    #[test]
    fn frames_without_sps_or_other_codecs_report_nothing() {
        assert_eq!(
            probe(GuestVideoCodec::H265, &[0, 0, 0, 1, 2, 1, 0xd0]),
            None
        );
        assert_eq!(probe(GuestVideoCodec::H264, &hevc_sps(10, None)), None);
        assert_eq!(probe(GuestVideoCodec::H265, &[]), None);
    }
}
