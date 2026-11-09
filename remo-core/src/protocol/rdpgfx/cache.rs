//! The Bitmap Cache (MS-RDPEGFX 3.3.1.4): what SurfaceToCache stores
//! (2.2.2.6) and CacheToSurface replays (2.2.2.7), held to the size the spec
//! gives the connection.
//!
//! 3.3.1.4 caps the cache by the capability set the server confirmed
//! (2.2.2.19): 16 MB in at most 4,096 slots when the set carries
//! RDPGFX_CAPS_FLAG_SMALL_CACHE, or is 8 or 8.1 with
//! RDPGFX_CAPS_FLAG_THINCLIENT (a flag of those two alone), or is
//! RDPGFX_CAPSET_VERSION103, and 100 MB in at most 25,600 otherwise, with
//! slots numbered from one. A server that keeps within that loses nothing
//! by the client holding it to it; one that does not could otherwise make
//! the client keep a surface-sized buffer in each of 65,536 slots.

use super::pdu::{
    CAP_FLAG_SMALL_CACHE, CAP_FLAG_THIN_CLIENT, CAP_VERSION_10, CAP_VERSION_101, CAP_VERSION_102,
    CAP_VERSION_103, CAP_VERSION_104, CAP_VERSION_105, CAP_VERSION_106, CAP_VERSION_106_ERR,
    CAP_VERSION_107, CAP_VERSION_8, CAP_VERSION_81,
};
use std::collections::HashMap;

/// One slot's bitmap.
pub(super) struct CacheEntry {
    /// `None` for an entry taken from a surface whose pixels core does not
    /// hold (`Surface::pixels_held`): it keeps its slot, since the server
    /// means it by that slot from now on, but replaying it draws nothing.
    pub(super) data: Option<Vec<u8>>,
    /// Pixel counts, not coordinates: the rect was clipped to the surface it
    /// was taken from (MS-RDPEGFX 2.2.2.6).
    pub(super) width: usize,
    pub(super) height: usize,
}

/// What 3.3.1.4 lets the cache hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CacheBound {
    /// The last slot; the first is 1.
    pub(super) slots: u16,
    /// The bytes the entries may count between them.
    pub(super) bytes: usize,
}

/// 3.3.1.4's 16 MB cache. Its megabytes are taken as 2^20 bytes, the larger
/// reading, so that no server counting either way is refused short of what
/// it was given.
pub(super) const SMALL_CACHE: CacheBound = CacheBound {
    slots: 4_096,
    bytes: 16 * 1024 * 1024,
};

/// 3.3.1.4's 100 MB cache, read as `SMALL_CACHE` is.
pub(super) const LARGE_CACHE: CacheBound = CacheBound {
    slots: 25_600,
    bytes: 100 * 1024 * 1024,
};

/// The bound 3.3.1.4 gives a connection whose RDPGFX_CAPS_CONFIRM_PDU
/// carries capability set `version` with `flags`, `None` when the set has
/// no flags field to read them from. `None` back for a set 2.2.3 does not
/// specify, which the client ignores (3.3.5.19), and for one of the sets
/// with flags that came without them.
pub(super) fn bound_for(version: u32, flags: Option<u32>) -> Option<CacheBound> {
    match version {
        CAP_VERSION_103 => Some(SMALL_CACHE),
        // 2.2.3.4 has sixteen reserved bytes where the others have flags,
        // and 3.3.1.4 names it in neither of its 16 MB rules.
        CAP_VERSION_101 => Some(LARGE_CACHE),
        // THINCLIENT is a flag of 8 and 8.1 alone (2.2.3.1, 2.2.3.2); the
        // later sets leave bit 0x1 undefined, so it asks nothing of them.
        CAP_VERSION_8 | CAP_VERSION_81 => Some(small_if(
            flags? & (CAP_FLAG_THIN_CLIENT | CAP_FLAG_SMALL_CACHE),
        )),
        CAP_VERSION_10 | CAP_VERSION_102 | CAP_VERSION_104 | CAP_VERSION_105 | CAP_VERSION_106
        | CAP_VERSION_106_ERR | CAP_VERSION_107 => Some(small_if(flags? & CAP_FLAG_SMALL_CACHE)),
        _ => None,
    }
}

/// The 16 MB cache when any of the flags asking for it is set.
fn small_if(asking: u32) -> CacheBound {
    if asking != 0 {
        SMALL_CACHE
    } else {
        LARGE_CACHE
    }
}

/// Why a SurfaceToCache was not stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refused {
    /// The slot is 0, or past the bound's last.
    Slot { last: u16 },
    /// The cache would hold `would_hold` bytes, past `budget`.
    Bytes { would_hold: usize, budget: usize },
}

/// The slots and what they count against the bound.
pub(super) struct BitmapCache {
    entries: HashMap<u16, CacheEntry>,
    /// The bytes the entries count between them (`counted`).
    held: usize,
    bound: CacheBound,
}

/// What an entry of `width` x `height` counts against the bound: its bitmap
/// at 32 bpp, whether or not core has its pixels, since the server counts
/// it either way. Saturates, so that a size no buffer could have is past
/// every bound rather than wrapped into one.
fn counted(width: usize, height: usize) -> usize {
    width.saturating_mul(height).saturating_mul(4)
}

impl BitmapCache {
    /// An empty cache under `SMALL_CACHE` until a confirm says otherwise:
    /// every capability set this client advertises gives that but 10.1, so
    /// it is the bound a server can least complain of.
    pub(super) fn new() -> Self {
        BitmapCache {
            entries: HashMap::new(),
            held: 0,
            bound: SMALL_CACHE,
        }
    }

    /// The bound the cache is held to now.
    #[cfg(test)]
    pub(super) fn bound(&self) -> CacheBound {
        self.bound
    }

    /// Hold the cache to `bound` from now on. A server sends one confirm a
    /// channel; should another shrink the bound below what the cache holds,
    /// the cache is emptied, since no one entry is the one to drop, and the
    /// answer is whether it was.
    pub(super) fn set_bound(&mut self, bound: CacheBound) -> bool {
        self.bound = bound;
        let fits = self.held <= bound.bytes && self.entries.keys().all(|&slot| slot <= bound.slots);
        if !fits {
            self.entries.clear();
            self.held = 0;
        }
        !fits
    }

    /// The entry in `slot`.
    pub(super) fn get(&self, slot: u16) -> Option<&CacheEntry> {
        self.entries.get(&slot)
    }

    /// Put a `width` x `height` entry in `slot`, replacing what is there,
    /// with the pixels `pixels` gives (`None` when core has none), unless
    /// the slot or the bytes are past the bound. `pixels` is called only
    /// once the entry is known to fit, so a refused entry is never copied.
    /// An entry refused for its bytes empties its slot as well: the server
    /// means the refused bitmap by it now, so the one there would draw the
    /// wrong pixels.
    pub(super) fn store(
        &mut self,
        slot: u16,
        width: usize,
        height: usize,
        pixels: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Result<(), Refused> {
        if slot == 0 || slot > self.bound.slots {
            return Err(Refused::Slot {
                last: self.bound.slots,
            });
        }
        let replaced = self
            .entries
            .get(&slot)
            .map_or(0, |e| counted(e.width, e.height));
        // `held` counts `replaced`, so the subtraction cannot wrap.
        let would_hold = (self.held - replaced).saturating_add(counted(width, height));
        if would_hold > self.bound.bytes {
            self.evict(slot);
            return Err(Refused::Bytes {
                would_hold,
                budget: self.bound.bytes,
            });
        }
        let data = pixels();
        self.entries.insert(
            slot,
            CacheEntry {
                data,
                width,
                height,
            },
        );
        self.held = would_hold;
        Ok(())
    }

    /// Empty `slot` (3.3.5.8), freeing what it counted.
    pub(super) fn evict(&mut self, slot: u16) {
        if let Some(e) = self.entries.remove(&slot) {
            self.held -= counted(e.width, e.height);
        }
    }

    /// The bytes the entries count between them.
    #[cfg(test)]
    pub(super) fn held(&self) -> usize {
        self.held
    }

    /// Every slot and its entry, in no order.
    #[cfg(test)]
    pub(super) fn iter(&self) -> impl Iterator<Item = (&u16, &CacheEntry)> {
        self.entries.iter()
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(test)]
    pub(super) fn contains_key(&self, slot: &u16) -> bool {
        self.entries.contains_key(slot)
    }
}

#[cfg(test)]
mod tests {
    use super::super::pdu::build_caps_advertise;
    use super::*;
    use proptest::prelude::*;

    /// The sets 2.2.3 gives THINCLIENT as well as SMALL_CACHE.
    const THIN_CLIENT_SETS: [u32; 2] = [CAP_VERSION_8, CAP_VERSION_81];

    /// The later sets with flags, which give SMALL_CACHE alone.
    const SMALL_CACHE_SETS: [u32; 7] = [
        CAP_VERSION_10,
        CAP_VERSION_102,
        CAP_VERSION_104,
        CAP_VERSION_105,
        CAP_VERSION_106,
        CAP_VERSION_106_ERR,
        CAP_VERSION_107,
    ];

    /// 3.3.1.4, rule by rule.
    #[test]
    fn the_bound_is_the_confirmed_sets() {
        let sets = THIN_CLIENT_SETS.into_iter().chain(SMALL_CACHE_SETS);
        for version in sets {
            for flags in [CAP_FLAG_SMALL_CACHE, 0x13, u32::MAX] {
                assert_eq!(
                    bound_for(version, Some(flags)),
                    Some(SMALL_CACHE),
                    "{version:#x} {flags:#x}"
                );
            }
            for flags in [0, 0x10, 0x20, 0x40, 0xFFFF_FFFC] {
                assert_eq!(
                    bound_for(version, Some(flags)),
                    Some(LARGE_CACHE),
                    "{version:#x} {flags:#x}"
                );
            }
            assert_eq!(bound_for(version, None), None, "{version:#x} no flags");
        }
        // Bit 0x1 is THINCLIENT in 8 and 8.1 (2.2.3.1, 2.2.3.2) and
        // undefined in the later sets, so it asks for nothing there.
        for version in THIN_CLIENT_SETS {
            let bound = bound_for(version, Some(CAP_FLAG_THIN_CLIENT));
            assert_eq!(bound, Some(SMALL_CACHE), "{version:#x}");
        }
        for version in SMALL_CACHE_SETS {
            let bound = bound_for(version, Some(CAP_FLAG_THIN_CLIENT));
            assert_eq!(bound, Some(LARGE_CACHE), "{version:#x}");
        }
        // 10.3 is 16 MB whatever its flags, and 10.1 has none: 3.3.1.4
        // names it in neither 16 MB rule.
        for flags in [None, Some(0), Some(u32::MAX)] {
            assert_eq!(bound_for(CAP_VERSION_103, flags), Some(SMALL_CACHE));
            assert_eq!(bound_for(CAP_VERSION_101, flags), Some(LARGE_CACHE));
        }
        // Not specified by 2.2.3, so ignored (3.3.5.19).
        for version in [0, 0x000A_0800, u32::MAX] {
            assert_eq!(bound_for(version, Some(CAP_FLAG_SMALL_CACHE)), None);
        }
    }

    /// Every set this client advertises, as a server would confirm it,
    /// gives the 16 MB cache but 10.1, which gives the 100 MB one.
    #[test]
    fn what_each_set_this_client_advertises_gives() {
        let pdu = build_caps_advertise();
        let mut off = 10;
        let mut gives = Vec::new();
        while off < pdu.len() {
            let le = |at: usize| u32::from_le_bytes(pdu[at..at + 4].try_into().unwrap());
            let (version, len) = (le(off), le(off + 4) as usize);
            gives.push((version, bound_for(version, Some(le(off + 8)))));
            off += 8 + len;
        }
        let small = Some(SMALL_CACHE);
        assert_eq!(
            gives,
            [
                (CAP_VERSION_8, small),
                (CAP_VERSION_81, small),
                (CAP_VERSION_10, small),
                (CAP_VERSION_101, Some(LARGE_CACHE)),
                (CAP_VERSION_102, small),
                (CAP_VERSION_103, small),
                (CAP_VERSION_104, small),
                (CAP_VERSION_105, small),
                (CAP_VERSION_106, small),
                (CAP_VERSION_106_ERR, small),
                (CAP_VERSION_107, small),
            ]
        );
    }

    fn pixels(width: usize, height: usize) -> impl FnOnce() -> Option<Vec<u8>> {
        move || Some(vec![7; width * height * 4])
    }

    #[test]
    fn a_new_cache_is_empty_and_small() {
        let cache = BitmapCache::new();
        assert!(cache.is_empty());
        assert_eq!(cache.held(), 0);
        assert_eq!(cache.bound(), SMALL_CACHE);
    }

    #[test]
    fn slots_run_from_one_to_the_bounds_last() {
        let mut cache = BitmapCache::new();
        for slot in [0, 4_097, u16::MAX] {
            assert_eq!(
                cache.store(slot, 1, 1, pixels(1, 1)),
                Err(Refused::Slot { last: 4_096 }),
                "slot {slot}"
            );
        }
        for slot in [1, 4_096] {
            assert_eq!(cache.store(slot, 1, 1, pixels(1, 1)), Ok(()), "slot {slot}");
        }
        assert_eq!(cache.len(), 2);
        assert!(!cache.set_bound(LARGE_CACHE));
        assert_eq!(cache.store(25_600, 1, 1, pixels(1, 1)), Ok(()));
        assert_eq!(
            cache.store(25_601, 1, 1, pixels(1, 1)),
            Err(Refused::Slot { last: 25_600 })
        );
    }

    #[test]
    fn the_bytes_are_counted_whether_or_not_core_has_the_pixels() {
        let mut cache = BitmapCache::new();
        assert_eq!(cache.store(1, 1024, 1024, || None), Ok(()));
        assert_eq!(cache.store(2, 1024, 1024, pixels(1024, 1024)), Ok(()));
        assert_eq!(cache.held(), 8 * 1024 * 1024);
        assert!(cache.get(1).is_some_and(|e| e.data.is_none()));
        assert!(cache.get(2).is_some_and(|e| e.data.is_some()));
    }

    #[test]
    fn a_replacement_frees_what_it_replaces_and_an_eviction_frees_its_bytes() {
        let mut cache = BitmapCache::new();
        let quarter = (1024, 1024);
        for slot in 1..=4 {
            assert_eq!(cache.store(slot, quarter.0, quarter.1, || None), Ok(()));
        }
        assert_eq!(cache.held(), 16 * 1024 * 1024);
        assert_eq!(
            cache.store(5, 1, 1, || None),
            Err(Refused::Bytes {
                would_hold: 16 * 1024 * 1024 + 4,
                budget: 16 * 1024 * 1024
            })
        );
        assert_eq!(cache.store(4, 1023, 1024, || None), Ok(()), "a replacement");
        assert_eq!(cache.held(), 16 * 1024 * 1024 - 4096);
        cache.evict(3);
        assert_eq!(cache.held(), 12 * 1024 * 1024 - 4096);
        cache.evict(3);
        assert_eq!(cache.held(), 12 * 1024 * 1024 - 4096, "evicted twice");
        cache.evict(0);
        assert_eq!(cache.len(), 3);
    }

    #[test]
    fn an_entry_refused_for_its_bytes_empties_its_slot_and_is_never_copied() {
        let mut cache = BitmapCache::new();
        assert_eq!(cache.store(1, 8, 8, pixels(8, 8)), Ok(()));
        let refused = cache.store(1, 2049, 2048, || unreachable!("copied"));
        assert!(matches!(refused, Err(Refused::Bytes { .. })), "{refused:?}");
        assert!(cache.get(1).is_none());
        assert_eq!(cache.held(), 0);
        // A size no buffer could have is past every bound, not wrapped.
        let refused = cache.store(2, usize::MAX, 2, || unreachable!("copied"));
        assert!(matches!(refused, Err(Refused::Bytes { .. })), "{refused:?}");
    }

    #[test]
    fn a_bound_shrunk_below_what_the_cache_holds_empties_it() {
        let mut cache = BitmapCache::new();
        assert!(!cache.set_bound(LARGE_CACHE));
        assert_eq!(cache.store(5_000, 1, 1, || None), Ok(()));
        assert!(cache.set_bound(SMALL_CACHE), "slot 5000 is past 4096");
        assert!(cache.is_empty());
        assert_eq!(cache.held(), 0);

        assert!(!cache.set_bound(LARGE_CACHE));
        for slot in 1..=5 {
            assert_eq!(cache.store(slot, 1024, 1024, || None), Ok(()));
        }
        assert!(cache.set_bound(SMALL_CACHE), "20 MiB is past 16");
        assert!(cache.is_empty());

        assert_eq!(cache.store(1, 1, 1, || None), Ok(()));
        assert!(!cache.set_bound(SMALL_CACHE), "what fits stays");
        assert_eq!(cache.len(), 1);
    }

    #[derive(Clone, Copy, Debug)]
    enum Op {
        Store(u16, usize, usize, bool),
        Evict(u16),
        Bound(bool),
    }

    fn op() -> impl Strategy<Value = Op> {
        let slot = prop_oneof![
            Just(0u16),
            1u16..=16,
            4_090u16..=4_100,
            25_595u16..=25_605,
            any::<u16>(),
        ];
        let side = prop_oneof![1usize..=64, 1000usize..=3000, Just(usize::MAX)];
        prop_oneof![
            6 => (slot.clone(), side.clone(), side, any::<bool>())
                .prop_map(|(s, w, h, known)| Op::Store(s, w, h, known)),
            2 => slot.prop_map(Op::Evict),
            1 => any::<bool>().prop_map(Op::Bound),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// Whatever is stored, evicted or bounded, in any order: no slot 0,
        /// none past the last, the bytes counted are the entries' own, and
        /// never more than the budget.
        #[test]
        fn the_cache_keeps_its_bound_and_its_count(
            ops in proptest::collection::vec(op(), 0..64),
        ) {
            let mut cache = BitmapCache::new();
            for op in ops {
                match op {
                    // Pixels only for an entry small enough to make here.
                    Op::Store(slot, w, h, known) => {
                        let small = w <= 64 && h <= 64;
                        let _ = cache.store(slot, w, h, move || {
                            (known && small).then(|| vec![1; w * h * 4])
                        });
                    }
                    Op::Evict(slot) => cache.evict(slot),
                    Op::Bound(large) => {
                        cache.set_bound(if large { LARGE_CACHE } else { SMALL_CACHE });
                    }
                }
                let bound = cache.bound();
                let mut sum = 0usize;
                for (&slot, entry) in cache.iter() {
                    prop_assert!((1..=bound.slots).contains(&slot), "slot {}", slot);
                    sum += counted(entry.width, entry.height);
                    if let Some(data) = &entry.data {
                        prop_assert_eq!(data.len(), counted(entry.width, entry.height));
                    }
                }
                prop_assert_eq!(sum, cache.held());
                prop_assert!(cache.held() <= bound.bytes);
            }
        }
    }
}
