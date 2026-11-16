//! RLGR1 entropy decoding (MS-RDPRFX 3.1.8.1.7.3.1): the adaptive
//! run-length and Golomb-Rice code a Progressive tile's coefficients come
//! in (MS-RDPEGFX 2.2.4.2.1.5.3, 2.2.4.2.1.5.4: `yData`, `cbData` and
//! `crData` are RLGR1, each component one run of 4,096 terms).

/// The largest `kp` and `krp` (KPMAX), and the shift that makes `k` of
/// `kp` (LSGR).
const KP_MAX: i32 = 80;
const LS_GR: u32 = 3;
/// How `kp` moves: up after a run of zeros and down after a nonzero term
/// in run-length mode (UP_GR, DN_GR); up after a zero and down after a
/// nonzero term in Golomb-Rice mode (UQ_GR, DQ_GR: the listing's code, its
/// Figure 12 and the streams of MS-RDPEGFX 4.1.2 have it so, its comments
/// on the two constants the other way round).
const UP_GR: i32 = 4;
const DN_GR: i32 = 6;
const UQ_GR: i32 = 3;
const DQ_GR: i32 = 3;

/// A stream's bits, most significant bit of each byte first. Past the end
/// of the data every bit is 0, which ends every loop of the decoder: a
/// stream may stop inside a run of zeros (3.1.8.1.7.3.1 reads on only
/// `if (termsToDecode > 0)`).
pub(super) struct Bits<'a> {
    data: &'a [u8],
    /// The next bit, counted from the stream's first.
    at: usize,
}

impl<'a> Bits<'a> {
    pub(super) fn new(data: &'a [u8]) -> Self {
        Bits { data, at: 0 }
    }

    pub(super) fn bit(&mut self) -> u32 {
        let byte = self.data.get(self.at / 8).copied().unwrap_or(0);
        let bit = (byte >> (7 - self.at % 8)) & 1;
        self.at = self.at.saturating_add(1);
        u32::from(bit)
    }

    /// The next `n` bits as a number, the first its most significant; `n`
    /// is at most 32, and more than that gives the last 32.
    pub(super) fn bits(&mut self, n: u32) -> u32 {
        (0..n).fold(0u32, |value, _| (value << 1) | self.bit())
    }

    /// Whether every bit of the data has been read.
    pub(super) fn ended(&self) -> bool {
        self.at >= self.data.len().saturating_mul(8)
    }
}

/// UpdateParam: move `param` by `delta`, hold it to 0..=KPMAX, and give it
/// shifted down by LSGR.
fn update(param: &mut i32, delta: i32) -> u32 {
    *param = (*param).saturating_add(delta).clamp(0, KP_MAX);
    (*param >> LS_GR).cast_unsigned()
}

/// GetGRCode: a Golomb-Rice coded number, its leading 1s counted and its
/// next `kr` bits under them, and `kr` adapted by how many 1s there were.
fn gr_code(bits: &mut Bits<'_>, krp: &mut i32, kr: &mut u32) -> u32 {
    let mut vk = 0u32;
    // Past the data every bit is 0, so a run of 1s ends with the data.
    while bits.bit() == 1 {
        vk = vk.saturating_add(1);
    }
    let mag = vk.checked_shl(*kr).unwrap_or(0) | bits.bits(*kr);
    if vk == 0 {
        *kr = update(krp, -2);
    } else if vk != 1 {
        *kr = update(krp, i32::try_from(vk).unwrap_or(KP_MAX));
    }
    mag
}

/// A decoded term as the 16 bits a coefficient is. One past them is no
/// coefficient an encoder made, and is held to the nearest that is.
fn term(value: i64) -> i16 {
    i16::try_from(value.clamp(i64::from(i16::MIN), i64::from(i16::MAX))).unwrap_or(0)
}

/// Decode `out.len()` terms of an RLGR1 stream into `out`. Terms the data
/// does not reach are 0.
pub(super) fn decode(data: &[u8], out: &mut [i16]) {
    let mut bits = Bits::new(data);
    let (mut kp, mut krp) = (1i32 << LS_GR, 1i32 << LS_GR);
    let (mut k, mut kr) = (1u32, 1u32);
    let mut at = 0usize;
    // WriteZeroes and WriteValue, each checking what is left to decode.
    let len = out.len();
    let zeros = |at: &mut usize, n: usize| *at = at.saturating_add(n).min(len);
    out.fill(0);
    while at < out.len() {
        if bits.ended() {
            // Nothing but zeros can follow: they are written already.
            break;
        }
        if k != 0 {
            // Run-length mode: each 0 is a whole run of 1 << k zeros.
            while at < out.len() && bits.bit() == 0 {
                if bits.ended() {
                    return;
                }
                zeros(&mut at, 1usize << k);
                k = update(&mut kp, UP_GR);
            }
            if at < out.len() {
                let run = bits.bits(k);
                zeros(&mut at, run as usize);
            }
            if at < out.len() {
                // A nonzero term: its sign, then its magnitude less one.
                let negative = bits.bit() == 1;
                let mag = i64::from(gr_code(&mut bits, &mut krp, &mut kr)) + 1;
                out[at] = term(if negative { -mag } else { mag });
                at += 1;
                k = update(&mut kp, -DN_GR);
            }
        } else {
            // Golomb-Rice mode: the number is 2 * magnitude - sign.
            let mag = gr_code(&mut bits, &mut krp, &mut kr);
            if mag == 0 {
                k = update(&mut kp, UQ_GR);
            } else {
                let value = if mag & 1 == 1 {
                    -i64::from(mag.div_ceil(2))
                } else {
                    i64::from(mag / 2)
                };
                out[at] = term(value);
                k = update(&mut kp, -DQ_GR);
            }
            at += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// MS-RDPEGFX 4.1.2.1.1 and 4.1.2.1.3: the two RLGR1 streams of the
    /// specification's example, and the terms each was made from.
    #[test]
    fn the_specifications_two_streams_decode_to_their_terms() {
        let mut out = [0i16; 14];
        decode(&[0xA8, 0x62, 0x6D, 0xFF, 0xF7, 0x00], &mut out);
        assert_eq!(out, [-2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 3, 1, -7, 6]);
        decode(&[0x88, 0x76, 0xBD, 0xFF, 0xFE, 0xF2], &mut out);
        assert_eq!(out, [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, -4, 8, -9]);
    }

    #[test]
    fn a_stream_that_ends_early_leaves_zeros() {
        let mut out = [7i16; 40];
        decode(&[0xA8], &mut out);
        assert_eq!(out[0], -2);
        assert!(out[1..].iter().all(|&v| v == 0));
        decode(&[], &mut out);
        assert!(out.iter().all(|&v| v == 0));
    }

    #[test]
    fn bits_come_most_significant_first_and_are_zero_past_the_end() {
        let mut bits = Bits::new(&[0b1010_0000, 0xFF]);
        assert_eq!([bits.bit(), bits.bit(), bits.bit()], [1, 0, 1]);
        assert_eq!(bits.bits(5), 0);
        assert_eq!(bits.bits(4), 0xF);
        assert!(!bits.ended());
        assert_eq!(bits.bits(8), 0xF0);
        assert!(bits.ended());
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..300), n in 0usize..5000) {
            let mut out = vec![1i16; n];
            decode(&data, &mut out);
            prop_assert_eq!(out.len(), n);
        }
    }
}
