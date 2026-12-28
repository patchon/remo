//! The Windowing Alternate Secondary Drawing Orders (MS-RDPERP 2.2.1.3):
//! where a server tells a client that opened one program which windows there
//! are, in the Orders update (MS-RDPEGDI 2.2.2.2).
//!
//! Read for what this client acts on, a window's owner, style, show state
//! and size, and never for its title: a title often names the person's
//! document, so it is stepped over, neither kept nor logged.

/// The control byte of every order read here (MS-RDPEGDI
/// 2.2.2.2.1.3.1.1): TS_ALTSEC_WINDOW (0x0B) above the two class bits, which
/// are TS_SECONDARY alone (0x2) for an alternate secondary order.
const WINDOW_ORDER: u8 = (0x0B << 2) | 0x02;
/// Header, OrderSize and FieldsPresentFlags, which every one begins with
/// (2.2.1.3.1.1, 2.2.1.3.2.1, 2.2.1.3.3.1).
const HEAD_LEN: usize = 7;

const WINDOW_ORDER_TYPE_WINDOW: u32 = 0x0100_0000;
const WINDOW_ORDER_TYPE_NOTIFY: u32 = 0x0200_0000;
const WINDOW_ORDER_TYPE_DESKTOP: u32 = 0x0400_0000;
#[cfg(any(test, feature = "testing"))]
const WINDOW_ORDER_STATE_NEW: u32 = 0x1000_0000;
const WINDOW_ORDER_STATE_DELETED: u32 = 0x2000_0000;
const WINDOW_ORDER_ICON: u32 = 0x4000_0000;
const WINDOW_ORDER_CACHEDICON: u32 = 0x8000_0000;

const WINDOW_ORDER_FIELD_OWNER: u32 = 0x0000_0002;
const WINDOW_ORDER_FIELD_STYLE: u32 = 0x0000_0008;
const WINDOW_ORDER_FIELD_SHOW: u32 = 0x0000_0010;
const WINDOW_ORDER_FIELD_TITLE: u32 = 0x0000_0004;
const WINDOW_ORDER_FIELD_CLIENTAREAOFFSET: u32 = 0x0000_4000;
const WINDOW_ORDER_FIELD_CLIENTAREASIZE: u32 = 0x0001_0000;
const WINDOW_ORDER_FIELD_RESIZE_MARGIN_X: u32 = 0x0000_0080;
const WINDOW_ORDER_FIELD_RESIZE_MARGIN_Y: u32 = 0x0800_0000;
const WINDOW_ORDER_FIELD_RPCONTENT: u32 = 0x0002_0000;
const WINDOW_ORDER_FIELD_ROOTPARENT: u32 = 0x0004_0000;
const WINDOW_ORDER_FIELD_WNDOFFSET: u32 = 0x0000_0800;
const WINDOW_ORDER_FIELD_CLIENTDELTA: u32 = 0x0000_8000;
const WINDOW_ORDER_FIELD_WNDSIZE: u32 = 0x0000_0400;

const WINDOW_ORDER_FIELD_DESKTOP_NONE: u32 = 0x0000_0001;
const WINDOW_ORDER_FIELD_DESKTOP_HOOKED: u32 = 0x0000_0002;
const WINDOW_ORDER_FIELD_DESKTOP_ARC_COMPLETED: u32 = 0x0000_0004;
const WINDOW_ORDER_FIELD_DESKTOP_ARC_BEGAN: u32 = 0x0000_0008;

/// One order, as far as this client acts on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    /// A window came or changed (2.2.1.3.1.2.1): the fields it names.
    Window { id: u32, fields: Fields },
    /// A window is gone (2.2.1.3.1.2.4).
    Deleted { id: u32 },
    /// The server's word on its desktop (2.2.1.3.3.2).
    Desktop(Desktop),
    /// An icon (2.2.1.3.1.2.2, 2.2.1.3.1.2.3) or a notification icon
    /// (2.2.1.3.2), neither of which this client shows.
    Unshown,
}

/// What a window order says of its window; `None` for a field it leaves out,
/// which stays as it was.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Fields {
    pub(crate) owner: Option<u32>,
    /// Style and ExtendedStyle, which come together.
    pub(crate) style: Option<(u32, u32)>,
    pub(crate) show: Option<u8>,
    pub(crate) size: Option<(u32, u32)>,
}

/// The desktop flags of 2.2.1.3.3.2.1 and 2.2.1.3.3.2.2.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Desktop {
    /// The server is not watching its input desktop: a lock screen, say.
    pub(crate) unmonitored: bool,
    /// It is, and says what is on it.
    pub(crate) hooked: bool,
    /// The list of what is there begins.
    pub(crate) list_began: bool,
    /// The list is complete: "any window ... not received during the
    /// synchronization is discarded".
    pub(crate) list_completed: bool,
}

/// Why a reading stopped before the update's end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stopped {
    /// An order of another kind, whose length this client cannot know: it
    /// offers no drawing orders (MS-RDPBCGR 2.2.7.1.3), so none is owed one.
    AnotherOrder { control: u8 },
    /// An order that does not fit itself or the update.
    Malformed { size: u16, left: usize },
}

/// The orders of an update's `orderData`, at most `number` of them, each
/// handed to `each`. The orders before a fault are good, so they are kept.
pub(crate) fn read_orders(
    number: u16,
    mut data: &[u8],
    mut each: impl FnMut(Order),
) -> Result<(), Stopped> {
    for _ in 0..number {
        let Some(&control) = data.first() else {
            return Err(Stopped::Malformed { size: 0, left: 0 });
        };
        if control != WINDOW_ORDER {
            return Err(Stopped::AnotherOrder { control });
        }
        let left = data.len();
        let size = data
            .get(1..3)
            .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        let malformed = Stopped::Malformed { size, left };
        // OrderSize is "the size of the entire packet in bytes".
        let (order, rest) = data
            .split_at_checked(usize::from(size))
            .filter(|(order, _)| order.len() >= HEAD_LEN)
            .ok_or(malformed)?;
        each(read_order(&order[3..]).ok_or(malformed)?);
        data = rest;
    }
    Ok(())
}

/// One order from its FieldsPresentFlags on.
fn read_order(body: &[u8]) -> Option<Order> {
    let mut r = Reader(body);
    let flags = r.u32()?;
    if flags & WINDOW_ORDER_TYPE_DESKTOP != 0 {
        let has = |flag| flags & flag != 0;
        return Some(Order::Desktop(Desktop {
            unmonitored: has(WINDOW_ORDER_FIELD_DESKTOP_NONE),
            hooked: has(WINDOW_ORDER_FIELD_DESKTOP_HOOKED),
            list_began: has(WINDOW_ORDER_FIELD_DESKTOP_ARC_BEGAN),
            list_completed: has(WINDOW_ORDER_FIELD_DESKTOP_ARC_COMPLETED),
        }));
    }
    let icon = WINDOW_ORDER_TYPE_NOTIFY | WINDOW_ORDER_ICON | WINDOW_ORDER_CACHEDICON;
    if flags & icon != 0 || flags & WINDOW_ORDER_TYPE_WINDOW == 0 {
        return Some(Order::Unshown);
    }
    let id = r.u32()?;
    if flags & WINDOW_ORDER_STATE_DELETED != 0 {
        return Some(Order::Deleted { id });
    }
    Some(Order::Window {
        id,
        fields: read_fields(flags, &mut r)?,
    })
}

/// A window order's fields up to its size, in the order 2.2.1.3.1.2.1 lays
/// them out; those after it say nothing this client uses, and OrderSize has
/// already said where the order ends.
fn read_fields(flags: u32, r: &mut Reader<'_>) -> Option<Fields> {
    let has = |flag| flags & flag != 0;
    let mut fields = Fields::default();
    if has(WINDOW_ORDER_FIELD_OWNER) {
        fields.owner = Some(r.u32()?);
    }
    if has(WINDOW_ORDER_FIELD_STYLE) {
        fields.style = Some((r.u32()?, r.u32()?));
    }
    if has(WINDOW_ORDER_FIELD_SHOW) {
        fields.show = Some(r.skip(1)?[0]);
    }
    if has(WINDOW_ORDER_FIELD_TITLE) {
        // A UNICODE_STRING (2.2.1.2.1), stepped over (the module's own
        // comment says why).
        let len = r.skip(2)?;
        r.skip(usize::from(u16::from_le_bytes([len[0], len[1]])))?;
    }
    for (flag, len) in [
        (WINDOW_ORDER_FIELD_CLIENTAREAOFFSET, 8),
        (WINDOW_ORDER_FIELD_CLIENTAREASIZE, 8),
        (WINDOW_ORDER_FIELD_RESIZE_MARGIN_X, 8),
        (WINDOW_ORDER_FIELD_RESIZE_MARGIN_Y, 8),
        (WINDOW_ORDER_FIELD_RPCONTENT, 1),
        (WINDOW_ORDER_FIELD_ROOTPARENT, 4),
        (WINDOW_ORDER_FIELD_WNDOFFSET, 8),
        (WINDOW_ORDER_FIELD_CLIENTDELTA, 8),
    ] {
        if has(flag) {
            r.skip(len)?;
        }
    }
    if has(WINDOW_ORDER_FIELD_WNDSIZE) {
        fields.size = Some((r.u32()?, r.u32()?));
    }
    Some(fields)
}

/// A cursor over one order's bytes.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn skip(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn u32(&mut self) -> Option<u32> {
        let b = self.skip(4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// One window order carrying `fields`, as a server writes it: for tests and
/// the fuzz targets' seeds.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn build_window(id: u32, new: bool, fields: &Fields) -> Vec<u8> {
    let mut flags = WINDOW_ORDER_TYPE_WINDOW;
    if new {
        flags |= WINDOW_ORDER_STATE_NEW;
    }
    let mut body = Vec::new();
    if let Some(owner) = fields.owner {
        flags |= WINDOW_ORDER_FIELD_OWNER;
        body.extend_from_slice(&owner.to_le_bytes());
    }
    if let Some((style, ex)) = fields.style {
        flags |= WINDOW_ORDER_FIELD_STYLE;
        body.extend_from_slice(&style.to_le_bytes());
        body.extend_from_slice(&ex.to_le_bytes());
    }
    if let Some(show) = fields.show {
        flags |= WINDOW_ORDER_FIELD_SHOW;
        body.push(show);
    }
    if let Some((width, height)) = fields.size {
        flags |= WINDOW_ORDER_FIELD_WNDSIZE;
        body.extend_from_slice(&width.to_le_bytes());
        body.extend_from_slice(&height.to_le_bytes());
    }
    build(flags, &[&id.to_le_bytes(), body.as_slice()].concat())
}

/// The order that says window `id` is gone.
#[cfg(test)]
pub(crate) fn build_deleted(id: u32) -> Vec<u8> {
    build(
        WINDOW_ORDER_TYPE_WINDOW | WINDOW_ORDER_STATE_DELETED,
        &id.to_le_bytes(),
    )
}

/// The order with the server's word on its desktop.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn build_desktop(desktop: Desktop) -> Vec<u8> {
    let mut flags = WINDOW_ORDER_TYPE_DESKTOP;
    for (set, flag) in [
        (desktop.unmonitored, WINDOW_ORDER_FIELD_DESKTOP_NONE),
        (desktop.hooked, WINDOW_ORDER_FIELD_DESKTOP_HOOKED),
        (desktop.list_began, WINDOW_ORDER_FIELD_DESKTOP_ARC_BEGAN),
        (
            desktop.list_completed,
            WINDOW_ORDER_FIELD_DESKTOP_ARC_COMPLETED,
        ),
    ] {
        if set {
            flags |= flag;
        }
    }
    build(flags, &[])
}

#[cfg(any(test, feature = "testing"))]
fn build(flags: u32, body: &[u8]) -> Vec<u8> {
    let size = u16::try_from(HEAD_LEN + body.len()).expect("a fixture is short");
    let mut order = vec![WINDOW_ORDER];
    order.extend_from_slice(&size.to_le_bytes());
    order.extend_from_slice(&flags.to_le_bytes());
    order.extend_from_slice(body);
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn read(number: u16, data: &[u8]) -> (Vec<Order>, Result<(), Stopped>) {
        let mut orders = Vec::new();
        let end = read_orders(number, data, |o| orders.push(o));
        (orders, end)
    }

    /// MS-RDPERP 4.1.1.1's capture, File Explorer's window. The printed dump
    /// is 128 bytes where its OrderSize says 129: its flags name
    /// EnforceServerZOrder, whose byte neither the dump nor the annotation
    /// shows, so a 0 stands for it here.
    const NEW_WINDOW: [u8; 129] = [
        0x2e, 0x81, 0x00, 0x9e, 0xdf, 0x08, 0x19, 0x58, 0x01, 0x12, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0xcf, 0x14, 0x00, 0x01, 0x00, 0x00, 0x05, 0x1a, 0x00, 0x46, 0x00, 0x69, 0x00,
        0x6c, 0x00, 0x65, 0x00, 0x20, 0x00, 0x45, 0x00, 0x78, 0x00, 0x70, 0x00, 0x6c, 0x00, 0x6f,
        0x00, 0x72, 0x00, 0x65, 0x00, 0x72, 0x00, 0x1b, 0x01, 0x00, 0x00, 0x34, 0x01, 0x00, 0x00,
        0x07, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00,
        0x00, 0x8d, 0x00, 0x00, 0x00, 0x9a, 0x00, 0x00, 0x00, 0x8e, 0x00, 0x00, 0x00, 0x9a, 0x00,
        0x00, 0x00, 0xe6, 0x05, 0x00, 0x00, 0x42, 0x03, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0xe6, 0x05, 0x42, 0x03, 0x8d, 0x00, 0x00, 0x00, 0x9a, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0xe6, 0x05, 0x42, 0x03, 0x00,
    ];

    #[test]
    fn the_specifications_new_window_is_read() {
        let (orders, end) = read(1, &NEW_WINDOW);
        assert_eq!(end, Ok(()));
        assert_eq!(
            orders,
            [Order::Window {
                id: 0x0012_0158,
                fields: Fields {
                    owner: Some(0),
                    style: Some((0x14CF_0000, 0x0000_0100)),
                    show: Some(5),
                    size: Some((1510, 834)),
                },
            }]
        );
    }

    /// 4.1.1.2.
    #[test]
    fn the_specifications_deleted_window_is_read() {
        let order = [
            0x2e, 0x0b, 0x00, 0x00, 0x00, 0x00, 0x21, 0x24, 0x00, 0x03, 0x00,
        ];
        assert_eq!(
            read(1, &order),
            (vec![Order::Deleted { id: 0x0003_0024 }], Ok(()))
        );
        assert_eq!(build_deleted(0x0003_0024), order);
    }

    /// 4.1.1.5, by its annotation, and 4.1.1.6.
    #[test]
    fn the_specifications_desktops_are_read() {
        let monitored = [
            0x2e, 0x14, 0x00, 0x30, 0x00, 0x00, 0x04, 0xa0, 0x00, 0x01, 0x00, 0x02, 0x66, 0x00,
            0x02, 0x00, 0xa0, 0x00, 0x01, 0x00,
        ];
        assert_eq!(
            read(1, &monitored),
            (vec![Order::Desktop(Desktop::default())], Ok(()))
        );
        let none = [0x2e, 0x07, 0x00, 0x01, 0x00, 0x00, 0x04];
        let unmonitored = Desktop {
            unmonitored: true,
            ..Desktop::default()
        };
        assert_eq!(read(1, &none), (vec![Order::Desktop(unmonitored)], Ok(())));
        assert_eq!(build_desktop(unmonitored), none);
    }

    /// The flags Windows Server 2025 began and ended its list with
    /// (measured 2026-12-28).
    #[test]
    fn the_lists_beginning_and_end_are_told_apart() {
        let read_flags = |flags: u32| match read(1, &build(flags, &[])).0[..] {
            [Order::Desktop(d)] => d,
            ref other => panic!("{other:?}"),
        };
        let began = read_flags(0x0400_000a);
        assert!(began.hooked && began.list_began && !began.list_completed);
        let completed = read_flags(0x0400_0004);
        assert!(completed.list_completed && !completed.list_began && !completed.hooked);
    }

    #[test]
    fn icons_and_notification_icons_are_stepped_over() {
        let mut data = build(0x4100_2000, &[0; 40]);
        data.extend(build(0x8100_0000, &[0; 7]));
        data.extend(build(0x1200_0001, &[0; 30]));
        data.extend(build_deleted(7));
        let (orders, end) = read(4, &data);
        assert_eq!(end, Ok(()));
        assert_eq!(
            orders,
            [
                Order::Unshown,
                Order::Unshown,
                Order::Unshown,
                Order::Deleted { id: 7 }
            ]
        );
    }

    #[test]
    fn a_fault_ends_the_reading_and_keeps_what_came_before_it() {
        let mut data = build_deleted(1);
        data.extend([0x09, 0x00, 0x00, 0x00]);
        assert_eq!(
            read(2, &data),
            (
                vec![Order::Deleted { id: 1 }],
                Err(Stopped::AnotherOrder { control: 0x09 })
            )
        );
        // An OrderSize under its own head, and one past the update.
        for size in [0u16, 6, 12] {
            let mut order = build_deleted(1);
            order[1..3].copy_from_slice(&size.to_le_bytes());
            assert_eq!(
                read(1, &order),
                (vec![], Err(Stopped::Malformed { size, left: 11 }))
            );
        }
        // A field the flags name and the order does not hold.
        let short = build(0x0100_0002, &[1, 0, 0, 0]);
        assert_eq!(
            read(1, &short),
            (vec![], Err(Stopped::Malformed { size: 11, left: 11 }))
        );
        // Fewer orders than the update counts.
        assert_eq!(
            read(1, &[]),
            (vec![], Err(Stopped::Malformed { size: 0, left: 0 }))
        );
    }

    #[test]
    fn no_more_orders_are_read_than_the_update_counts() {
        let data = [build_deleted(1), build_deleted(2)].concat();
        assert_eq!(read(1, &data), (vec![Order::Deleted { id: 1 }], Ok(())));
    }

    fn any_fields() -> impl Strategy<Value = Fields> {
        (
            any::<Option<u32>>(),
            any::<Option<(u32, u32)>>(),
            any::<Option<u8>>(),
            any::<Option<(u32, u32)>>(),
        )
            .prop_map(|(owner, style, show, size)| Fields {
                owner,
                style,
                show,
                size,
            })
    }

    proptest! {
        #[test]
        fn a_window_reads_back_as_it_was_written(id: u32, new: bool, fields in any_fields()) {
            let data = build_window(id, new, &fields);
            prop_assert_eq!(read(1, &data), (vec![Order::Window { id, fields }], Ok(())));
        }

        #[test]
        fn arbitrary_bytes_are_read_or_refused(number: u16, data in proptest::collection::vec(any::<u8>(), 0..512)) {
            let (orders, _) = read(number, &data);
            prop_assert!(orders.len() * HEAD_LEN <= data.len());
        }

        #[test]
        fn a_windows_flags_and_any_body_never_panic(flags: u32, body in proptest::collection::vec(any::<u8>(), 0..160)) {
            let _ = read(1, &build(flags, &body));
        }
    }
}
