//! One decoded rectangle of screen content, and its conversion to RGBA.

/// A rectangle of pixels the server sent for the frontend to paint.
///
/// This is the decoded form of `TS_BITMAP_DATA` (MS-RDPBCGR 2.2.9.1.1.3.1.2.2)
/// and of the equivalent Surface Bits and RDPGFX blits: whatever compression
/// the wire used — RLE, NSCodec, planar, H.264 — has already been undone, so
/// [`data`](Self::data) is always uncompressed pixels in top-row-first order.
/// Every field on the wire is a `UINT16`; they are widened to `i32` here
/// because the browser treats them as signed screen coordinates.
///
/// The server chooses all of these values, so nothing here is trusted: see
/// [`to_rgba`](Self::to_rgba) for what a rectangle whose data is too short
/// produces.
pub struct Bitmap {
    /// Left edge of the destination rectangle, in pixels from the left of the
    /// session's primary surface. `destLeft` on the wire.
    pub dest_left: i32,
    /// Top edge of the destination rectangle, in pixels from the top of the
    /// session's primary surface. `destTop` on the wire.
    pub dest_top: i32,
    /// Right edge of what is painted, **inclusive**: a one-pixel-wide update
    /// has `dest_right == dest_left`, and every `Bitmap` core makes has
    /// `dest_right == dest_left + width - 1`. For a TS_BITMAP_DATA that is
    /// `destRight`, or the bitmap's right edge when the bitmap is narrower
    /// (see [`width`](Self::width)); a Surface Bits command's destRight,
    /// which MS-RDPBCGR 2.2.9.2.1 says to ignore, is not read.
    pub dest_right: i32,
    /// Bottom edge of what is painted, **inclusive**, like
    /// [`dest_right`](Self::dest_right): `dest_top + height - 1`.
    pub dest_bottom: i32,
    /// Width of [`data`](Self::data) in pixels, the width painted. A
    /// TS_BITMAP_DATA's bitmap may be wider than its destination (MS-RDPBCGR
    /// 2.2.9.1.1.3.1.2.2): servers round its width up so the compressor has
    /// whole blocks, xrdp to a multiple of four. Core cuts the bitmap to
    /// what of it lies inside the destination before handing it on
    /// (BUG-053), so a frontend that draws `data` whole at (`dest_left`,
    /// `dest_top`) paints nothing past the destination.
    pub width: i32,
    /// Height of [`data`](Self::data) in pixels, the height painted, cut as
    /// [`width`](Self::width) is.
    pub height: i32,
    /// Bits per pixel of [`data`](Self::data): 32, 24, 16 or 15 are converted
    /// by [`to_rgba`](Self::to_rgba); any other depth converts to nothing.
    pub bits_per_pixel: i32,
    /// The pixels, top row first, packed at
    /// [`bits_per_pixel`](Self::bits_per_pixel) with no row padding: 32 bpp is
    /// `[B, G, R, X]`, 24 bpp is `[B, G, R]`, 16 bpp is little-endian
    /// RGB565 and 15 bpp little-endian RGB555, its top bit unused. Its length is the server's claim and may not reach
    /// `width * height`, in which case [`to_rgba`](Self::to_rgba) converts
    /// nothing.
    pub data: Vec<u8>,
}

impl Bitmap {
    /// The update's pixels as RGBA, one byte per channel, top row first:
    /// what a canvas `ImageData` takes. The wire
    /// order is BGR(A) (MS-RDPBCGR 2.2.9.1.1.3.1.2.2), 16-bpp is RGB565 and
    /// 15-bpp RGB555, whose channels are widened by replicating their high
    /// bits into the low ones, so 0x1F stays 255 and not 248.
    ///
    /// The rect's size is the server's and so is the length of its data, so
    /// nothing is allocated from the size alone: the result is empty unless
    /// [`data`](Self::data) holds all `width * height` pixels at a depth
    /// this converts (BR-1). An empty result means there is nothing to
    /// paint; any other result is exactly `width * height * 4` bytes, so it
    /// can be handed straight to a texture upload.
    ///
    /// # Examples
    ///
    /// ```
    /// use remo_core::bitmap::Bitmap;
    ///
    /// // One 32-bpp pixel. The wire order is BGRX, so the red and blue
    /// // channels swap and the unused byte becomes an opaque alpha.
    /// let bmp = Bitmap {
    ///     dest_left: 0,
    ///     dest_top: 0,
    ///     dest_right: 0, // inclusive: one pixel wide
    ///     dest_bottom: 0,
    ///     width: 1,
    ///     height: 1,
    ///     bits_per_pixel: 32,
    ///     data: vec![0x11, 0x22, 0x33, 0x44],
    /// };
    /// assert_eq!(bmp.to_rgba(), [0x33, 0x22, 0x11, 0xFF]);
    /// ```
    pub fn to_rgba(&self) -> Vec<u8> {
        let Some(pixels) = self.pixels_covered() else {
            return Vec::new();
        };
        // `pixels` is at most `data.len() / 2`, so this is bounded by the
        // bytes that arrived, never by the header.
        let mut out = vec![0u8; pixels * 4];
        let (pixels, _) = out.as_chunks_mut::<4>();
        let pixels = pixels.iter_mut();
        match self.bits_per_pixel {
            32 => {
                // One whole pixel at a time rather than four bytes: `[B,G,R,X]`
                // read little-endian is `X<<24 | R<<16 | G<<8 | B`, so moving R
                // down, B up, leaving G and forcing the alpha opaque is the same
                // `[R,G,B,255]` the byte form wrote. Written as four byte moves
                // the loop does not vectorise and costs 1.32 ms a 1280x800 rect;
                // as a word it does, and costs 0.30 ms (rank 8).
                for (px, src) in pixels.zip(self.data.as_chunks::<4>().0) {
                    let v = u32::from_le_bytes(*src);
                    *px =
                        (((v >> 16) & 0xFF) | (v & 0x0000_FF00) | ((v & 0xFF) << 16) | 0xFF00_0000)
                            .to_le_bytes();
                }
            }
            24 => {
                // Same word form as the 32-bpp arm above. A 3-byte source
                // cannot be loaded as one word, so the lanes are assembled
                // rather than shuffled; the single store is still what pays.
                for (px, src) in pixels.zip(self.data.as_chunks::<3>().0) {
                    let v = u32::from(src[2])
                        | (u32::from(src[1]) << 8)
                        | (u32::from(src[0]) << 16)
                        | 0xFF00_0000;
                    *px = v.to_le_bytes();
                }
            }
            16 => {
                // Same word form as the 32-bpp arm above, and for the same
                // reason. The channel widening is unchanged: each channel's
                // high bits are replicated into the bits it gains, so 0x1F
                // still becomes 255 and not 248.
                for (px, src) in pixels.zip(self.data.as_chunks::<2>().0) {
                    let v = u32::from(u16::from_le_bytes(*src));
                    let r = (v >> 11) & 0x1F;
                    let g = (v >> 5) & 0x3F;
                    let b = v & 0x1F;
                    let r = (r << 3) | (r >> 2);
                    let g = (g << 2) | (g >> 4);
                    let b = (b << 3) | (b >> 2);
                    *px = (r | (g << 8) | (b << 16) | 0xFF00_0000).to_le_bytes();
                }
            }
            15 => {
                // RGB555, the top bit no channel's (2.2.9.1.1.3.1.2.2), which
                // Client Core Data advertises (RNS_UD_15BPP_SUPPORT) and the
                // RLE decoder reads; it converted to nothing until 2026-10-23
                // (audit BUG-014). Widened as the 16-bpp arm widens.
                let widen = |c: u32| (c << 3) | (c >> 2);
                for (px, src) in pixels.zip(self.data.as_chunks::<2>().0) {
                    let v = u32::from(u16::from_le_bytes(*src));
                    let r = widen((v >> 10) & 0x1F);
                    let g = widen((v >> 5) & 0x1F);
                    let b = widen(v & 0x1F);
                    *px = (r | (g << 8) | (b << 16) | 0xFF00_0000).to_le_bytes();
                }
            }
            _ => {}
        }
        out
    }

    /// The rect's pixel count when its data holds every one of them at a
    /// depth [`to_rgba`](Self::to_rgba) converts, else `None`.
    fn pixels_covered(&self) -> Option<usize> {
        let bytes_per_pixel = match self.bits_per_pixel {
            15 | 16 => 2,
            24 => 3,
            32 => 4,
            _ => return None,
        };
        let width = usize::try_from(self.width).ok().filter(|&w| w > 0)?;
        let height = usize::try_from(self.height).ok().filter(|&h| h > 0)?;
        let pixels = width.checked_mul(height)?;
        (pixels.checked_mul(bytes_per_pixel)? <= self.data.len()).then_some(pixels)
    }
}

/// The codecs of the pictures core decoded itself, as a set: a frontend
/// that counts pictures names them beside its count, in the names the
/// specifications give them ([`names`](Self::names)).
///
/// # Examples
///
/// ```
/// use remo_core::bitmap::BitmapCodecs;
///
/// let mut codecs = BitmapCodecs::PROGRESSIVE;
/// codecs.insert(BitmapCodecs::PLANAR);
/// assert_eq!(codecs.names().collect::<Vec<_>>(), ["Planar", "Progressive"]);
/// assert!(BitmapCodecs::default().is_empty());
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BitmapCodecs(u8);

impl BitmapCodecs {
    /// Pixels sent as they are: an uncompressed TS_BITMAP_DATA (MS-RDPBCGR
    /// 2.2.9.1.1.3.1.2.2), a Surface Bits command of no codec (2.2.9.2.1)
    /// or an RDPGFX_CODECID_UNCOMPRESSED WireToSurface (MS-RDPEGFX 2.2.2.1).
    pub const UNCOMPRESSED: Self = Self(1 << 0);
    /// Interleaved RLE (MS-RDPBCGR 2.2.9.1.1.3.1.2.4), a compressed
    /// TS_BITMAP_DATA of under 32 bits a pixel.
    pub const RLE: Self = Self(1 << 1);
    /// The RDP 6.0 planar codec (MS-RDPEGDI 2.2.2.5.1): a compressed
    /// TS_BITMAP_DATA of 32 bits a pixel, or RDPGFX_CODECID_PLANAR.
    pub const PLANAR: Self = Self(1 << 2);
    /// NSCodec (MS-RDPNSC) in a Surface Bits command.
    pub const NSCODEC: Self = Self(1 << 3);
    /// ClearCodec (MS-RDPEGFX 2.2.4.1).
    pub const CLEARCODEC: Self = Self(1 << 4);
    /// RemoteFX Progressive (MS-RDPEGFX 2.2.4.2).
    pub const PROGRESSIVE: Self = Self(1 << 5);

    /// Every codec with its name, in the order [`names`](Self::names)
    /// gives them.
    const NAMED: [(Self, &'static str); 6] = [
        (Self::UNCOMPRESSED, "Uncompressed"),
        (Self::RLE, "RLE"),
        (Self::PLANAR, "Planar"),
        (Self::NSCODEC, "NSCodec"),
        (Self::CLEARCODEC, "ClearCodec"),
        (Self::PROGRESSIVE, "Progressive"),
    ];

    /// Add `other`'s codecs to these.
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// No codec at all.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether every codec of `other` is among these.
    #[must_use]
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The codecs' names, each once, in one fixed order whatever order they
    /// were added in.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        Self::NAMED
            .into_iter()
            .filter(move |(codec, _)| self.contains(*codec))
            .map(|(_, name)| name)
    }
}

/// Pictures core decoded and handed on as [`Bitmap`]s, counted for a
/// frontend that shows how many it drew (`RdpEvent::Painted`). A picture is
/// a frame of the graphics channel that painted anything (MS-RDPEGFX
/// 2.2.2.11 to 2.2.2.12: "the frame is shown" at its END_FRAME, 3.3.5.12),
/// however many rectangles and messages it came in; where the server names
/// no frame, on the legacy path and for what a graphics channel paints
/// outside one, it is one message of the server's that painted anything.
/// An H.264 picture is not counted here: the frontend that decodes it
/// counts it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Painted {
    /// How many pictures ended, each already handed on.
    pub pictures: u32,
    /// The codecs they, or anything decoded since the last count, came in;
    /// empty for pictures of fills and copies alone.
    pub codecs: BitmapCodecs,
}

impl Painted {
    /// One picture in `codecs`.
    #[must_use]
    pub fn one(codecs: BitmapCodecs) -> Self {
        Self {
            pictures: 1,
            codecs,
        }
    }

    /// No picture and no codec: nothing to say.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.pictures == 0 && self.codecs.is_empty()
    }

    /// Add `other`'s pictures and codecs to these.
    pub fn add(&mut self, other: Self) {
        self.pictures = self.pictures.saturating_add(other.pictures);
        self.codecs.insert(other.codecs);
    }
}

#[cfg(test)]
mod tests {
    use super::{Bitmap, BitmapCodecs, Painted};
    use proptest::prelude::*;

    fn bitmap(bits_per_pixel: i32, width: i32, height: i32, data: Vec<u8>) -> Bitmap {
        Bitmap {
            dest_left: 0,
            dest_top: 0,
            dest_right: width,
            dest_bottom: height,
            width,
            height,
            bits_per_pixel,
            data,
        }
    }

    #[test]
    fn bitmap_to_rgba_rgb565_white_is_full_white() {
        // RGB565 white is 0x1F/0x3F/0x1F, and the low bits of each channel
        // are replicated into the bits the wider channel gains, so the
        // brightest value stays the brightest. Shifting left and leaving
        // zeros behind (what the page's own loop did) turns white into
        // (248, 252, 248), a grey the server never sent (WASM-04).
        let white = bitmap(16, 1, 1, vec![0xFF, 0xFF]);
        assert_eq!(white.to_rgba(), [255, 255, 255, 255]);
        // Black and the channel extremes stay exact either way.
        let black = bitmap(16, 1, 1, vec![0x00, 0x00]);
        assert_eq!(black.to_rgba(), [0, 0, 0, 255]);
    }

    #[test]
    fn bitmap_to_rgba_swaps_the_blue_and_red_of_the_wire_order() {
        // The wire order is BGR(A); a canvas takes RGBA.
        let bgra = bitmap(32, 1, 1, vec![0x11, 0x22, 0x33, 0x44]);
        assert_eq!(bgra.to_rgba(), [0x33, 0x22, 0x11, 255]);
        let bgr = bitmap(24, 1, 1, vec![0x11, 0x22, 0x33]);
        assert_eq!(bgr.to_rgba(), [0x33, 0x22, 0x11, 255]);
    }

    /// 15 bpp is RGB555, `0RRRRRGGGGGBBBBB` little-endian (MS-RDPBCGR
    /// 2.2.9.1.1.3.1.2.2), which Client Core Data advertises
    /// (RNS_UD_15BPP_SUPPORT in supportedColorDepths) and the RLE decoder
    /// reads, but which converted to nothing until 2026-10-23 (audit
    /// BUG-014): a server that picked it painted a black desktop. Each
    /// channel widens as the 16-bpp ones do.
    #[test]
    fn bitmap_to_rgba_converts_rgb555() {
        // Red full, green half (0x10), blue zero; then white; then the top
        // bit set, which is no channel's.
        let px = |v: u16| v.to_le_bytes();
        let data = [px(0x7E00), px(0x7FFF), px(0x8000)].concat();
        assert_eq!(
            bitmap(15, 3, 1, data).to_rgba(),
            [255, 132, 0, 255, 255, 255, 255, 255, 0, 0, 0, 255]
        );
    }

    #[test]
    fn bitmap_to_rgba_refuses_an_update_its_data_does_not_cover() {
        // The pixel data comes off the wire, so its length is the server's
        // word and not this side's. A rect wider than its data converts to
        // nothing rather than to a buffer sized by the header (BR-1).
        let short = bitmap(32, 2, 1, vec![0x11, 0x22, 0x33, 0x44, 0x55]);
        assert!(short.to_rgba().is_empty());
        assert!(bitmap(16, 4, 4, Vec::new()).to_rgba().is_empty());
        // Unknown depths, and sizes no canvas takes, convert to nothing too.
        assert!(bitmap(8, 1, 1, vec![0; 4]).to_rgba().is_empty());
        assert!(bitmap(32, 0, 1, vec![0; 4]).to_rgba().is_empty());
        assert!(bitmap(32, -1, 1, vec![0; 4]).to_rgba().is_empty());
        // Longer data than the rect needs is fine: the padding is ignored.
        assert_eq!(
            bitmap(32, 1, 1, vec![1, 2, 3, 4, 5]).to_rgba(),
            [3, 2, 1, 255]
        );
    }

    #[test]
    fn bitmap_to_rgba_allocates_nothing_for_a_large_header_over_a_few_bytes() {
        // BR-1: 18 bytes under an 8192x8192 header asked for 256 MiB of
        // zeroes, never returned, on every PDU; under 65535x65535 the size
        // saturated to `usize::MAX` on wasm32 and `vec!` trapped.
        let wide = bitmap(32, 8192, 8192, vec![0xAB; 18]);
        assert!(wide.to_rgba().is_empty());
        let widest = bitmap(32, 65535, 65535, vec![0xAB; 18]);
        assert!(widest.to_rgba().is_empty());
    }

    proptest! {
        #[test]
        fn bitmap_to_rgba_never_allocates_past_what_its_data_fills(
            bpp in prop_oneof![Just(8i32), Just(15), Just(16), Just(24), Just(32), any::<i32>()],
            width in prop_oneof![0i32..9, Just(65535), any::<i32>()],
            height in prop_oneof![0i32..9, Just(65535), any::<i32>()],
            data in proptest::collection::vec(any::<u8>(), 0..300),
        ) {
            let rgba = bitmap(bpp, width, height, data.clone()).to_rgba();
            // At most four bytes out per two bytes in (16 bpp is the
            // densest depth converted), whatever the header says.
            prop_assert!(rgba.len() <= data.len() * 2);
            if !rgba.is_empty() {
                let pixels = usize::try_from(width).unwrap() * usize::try_from(height).unwrap();
                prop_assert_eq!(rgba.len(), pixels * 4);
            }
        }
    }

    #[test]
    fn codec_names_come_once_each_in_one_order() {
        let mut codecs = BitmapCodecs::default();
        assert!(codecs.is_empty());
        assert_eq!(codecs.names().count(), 0);
        codecs.insert(BitmapCodecs::PROGRESSIVE);
        codecs.insert(BitmapCodecs::UNCOMPRESSED);
        codecs.insert(BitmapCodecs::PROGRESSIVE);
        assert_eq!(
            codecs.names().collect::<Vec<_>>(),
            ["Uncompressed", "Progressive"]
        );
        assert!(codecs.contains(BitmapCodecs::PROGRESSIVE));
        assert!(!codecs.contains(BitmapCodecs::PLANAR));
        let mut all = BitmapCodecs::default();
        for (codec, _) in BitmapCodecs::NAMED {
            all.insert(codec);
        }
        assert_eq!(
            all.names().collect::<Vec<_>>(),
            [
                "Uncompressed",
                "RLE",
                "Planar",
                "NSCodec",
                "ClearCodec",
                "Progressive"
            ]
        );
    }

    #[test]
    fn painted_adds_pictures_and_codecs_and_saturates() {
        let mut painted = Painted::default();
        assert!(painted.is_empty());
        painted.add(Painted::one(BitmapCodecs::PLANAR));
        painted.add(Painted::one(BitmapCodecs::CLEARCODEC));
        assert_eq!(painted.pictures, 2);
        assert_eq!(
            painted.codecs.names().collect::<Vec<_>>(),
            ["Planar", "ClearCodec"]
        );
        painted.add(Painted {
            pictures: u32::MAX,
            codecs: BitmapCodecs::default(),
        });
        assert_eq!(painted.pictures, u32::MAX);
        assert!(!Painted {
            pictures: 0,
            codecs: BitmapCodecs::RLE
        }
        .is_empty());
    }
}
