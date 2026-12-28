//! The one object `connect({...})` takes, read off a JS value.
//!
//! `connect` used to take sixteen positional arguments, eight of them
//! `js_sys::Function` in a row. wasm-bindgen checks the count and nothing
//! checks the order, so swapping two callbacks -- or `width` and `height` --
//! compiled, loaded, connected and then misbehaved somewhere else entirely.
//! Named keys make that mistake unrepresentable.
//!
//! What is traded away is that a mistyped key is no longer a compile error.
//! It was not one before either: the hazard this replaces had no compile-time
//! check at all. Every key is read once, here, and a missing, ill-typed or
//! unknown one is an error that names it, which is what `connect` already
//! does with every other failure.
//!
//! The page's `Desk` class ("Use all screens", `desk.rs`) takes its
//! arguments the same way, read here by [`desk_request`], [`desk_parts`],
//! [`pointer_pixels`] and [`desk_room`], and its errors name the key the
//! same way, starting with `Desk` where `connect`'s start with `connect`.
//! So does its sibling for one window, `OneCanvas` (`canvas.rs`), whose box
//! is read by [`canvas_box`] and its pixels by [`pointer_pixels`]. The
//! controller's `request_monitor_layout` and the page's `layout_desktop`
//! read their layouts with the reader of `connect`'s `monitors`,
//! `monitor_requests`.

use crate::desk::{DeskRequest, DisplayRequest, Rect};
use crate::login::{LoginRequest, MonitorRequest};
use crate::session::Callbacks;
use js_sys::{Array, Reflect, Uint8Array, Uint8ClampedArray, WebAssembly};
use remo_core::display::monitors::DesktopPart;
use remo_core::protocol::rdpecam::MediaType;
use remo_core::protocol::rdpeusb::{UsbCompletion, UsbDeviceInfo};
use remo_core::{
    ClipboardControls, ClipboardDirection, ClipboardFile, ClipboardFileOffer, License,
    LicenseDevice, Program,
};
use wasm_bindgen::{JsCast, JsValue};

/// Whether `n` is a whole number in `min..=max`.
///
/// JS has one number type, so "a `u16`" is a range check rather than a
/// cast: `as` on a NaN, a negative or a 70000 would give 0, 0 and 4464,
/// none of which the caller asked for. `desk.rs` checks the page's
/// measurements by the same rule.
pub(crate) fn whole_in(n: f64, min: f64, max: f64) -> bool {
    n.is_finite() && n.fract() == 0.0 && (min..=max).contains(&n)
}

/// `n`, a FILETIME the page computed (100 ns units since 1601, `fileTimeOf`
/// in `input.mjs`), as the u64 a file descriptor carries, or `None` when it
/// is not a whole number in `0..2^64`. Any date since 1629 is past 2^53,
/// where an f64 no longer holds every whole number, so `whole_u64`'s bound
/// refused every real file's time and with it every paste of files (audit
/// 2026-10-22); an f64 that large is still whole, and exact to 1.6 µs at
/// today's dates, which a write time does not notice.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn filetime_of(n: f64) -> Option<u64> {
    // 2^64 itself would saturate the cast, so the bound is exclusive.
    (whole_in(n, 0.0, f64::MAX) && n < 18_446_744_073_709_551_616.0).then_some(n as u64)
}

/// `n` as the whole percent `scale` and each monitor's `scale` carry, a
/// display's pixel ratio times 100, or `None` when it is not one.
///
/// Any a `u32` holds, with no cap of its own below that. The page passes
/// `devicePixelRatio` as it measured it, and that exceeds 10 on real
/// hardware: Windows at 300% with the page zoomed to 500% is 15.
/// `login_scale` clamps such a percent to 500% rather than refusing it,
/// because MS-RDPBCGR 2.2.1.3.2 has the server ignore a desktopScaleFactor
/// outside 100..=500, and a mid-session `request_desktop_size` takes any
/// `u32` and clamps it the same way; a cap here only made the first login
/// refuse what a resize accepts.
// The same exception to the cast lints as `Fields::integer`: `whole_in`
// bounds `n` to a finite, whole value in `0..=u32::MAX`, so nothing is left
// to truncate or to lose a sign from.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn scale_percent(n: f64) -> Option<u32> {
    if whole_in(n, 0.0, f64::from(u32::MAX)) {
        Some(n as u32)
    } else {
        None
    }
}

/// A JS object whose keys are read, and what an error calls them: the key
/// itself on the options object, `monitors[1].width` on one of its monitors.
struct Fields<'a> {
    obj: &'a JsValue,
    /// What the page called, which every error starts with: `connect`, or
    /// one of the `Desk` class's.
    who: &'static str,
    /// Put in front of every key an error names.
    at: String,
}

impl<'a> Fields<'a> {
    fn of(obj: &'a JsValue, who: &'static str, at: String) -> Self {
        Self { obj, who, at }
    }

    fn name(&self, key: &str) -> String {
        format!("{}{key}", self.at)
    }

    /// Read one property, `None` when it is `undefined` or `null`.
    fn optional(&self, key: &str) -> Result<Option<JsValue>, String> {
        let v = Reflect::get(self.obj, &JsValue::from_str(key)).map_err(|_| {
            format!(
                "{}: cannot read `{}` from the options object",
                self.who,
                self.name(key)
            )
        })?;
        Ok((!v.is_undefined() && !v.is_null()).then_some(v))
    }

    /// Read one property, or say which one was missing.
    fn field(&self, key: &str) -> Result<JsValue, String> {
        self.optional(key)?
            .ok_or_else(|| format!("{}: options object has no `{}`", self.who, self.name(key)))
    }

    fn string(&self, key: &str) -> Result<String, String> {
        self.field(key)?
            .as_string()
            .ok_or_else(|| format!("{}: `{}` must be a string", self.who, self.name(key)))
    }

    fn bool(&self, key: &str) -> Result<bool, String> {
        self.field(key)?
            .as_bool()
            .ok_or_else(|| format!("{}: `{}` must be a boolean", self.who, self.name(key)))
    }

    /// An optional boolean: `false` when the key is absent, `null` or
    /// `undefined`, else the boolean. A non-boolean value is still an error,
    /// so a mistyped value is caught rather than read as `false`.
    fn bool_opt(&self, key: &str) -> Result<bool, String> {
        match self.optional(key)? {
            Some(v) => v
                .as_bool()
                .ok_or_else(|| format!("{}: `{}` must be a boolean", self.who, self.name(key))),
            None => Ok(false),
        }
    }

    /// Any JS number, whole or not, finite or not: what it has to be is the
    /// caller's to check, as [`Desk::new`](crate::desk::Desk::new) does with
    /// the page's measurements.
    fn number(&self, key: &str) -> Result<f64, String> {
        self.field(key)?
            .as_f64()
            .ok_or_else(|| format!("{}: `{}` must be a number", self.who, self.name(key)))
    }

    /// A key whose value is an object, whose own keys are then named under
    /// it.
    fn object(&self, key: &str) -> Result<JsValue, String> {
        let v = self.field(key)?;
        if v.is_object() {
            Ok(v)
        } else {
            Err(format!(
                "{}: `{}` must be an object",
                self.who,
                self.name(key)
            ))
        }
    }

    /// A key whose value is an array.
    fn array(&self, key: &str) -> Result<Array, String> {
        let v = self.field(key)?;
        if Array::is_array(&v) {
            Ok(v.unchecked_into())
        } else {
            Err(format!(
                "{}: `{}` must be an array",
                self.who,
                self.name(key)
            ))
        }
    }

    /// `{ left, top, width, height }` under `key`.
    fn rect(&self, key: &str) -> Result<Rect, String> {
        let v = self.object(key)?;
        Fields::of(&v, self.who, format!("{}.", self.name(key))).as_rect()
    }

    /// This object as `{ left, top, width, height }`, each a number as the
    /// page measured it.
    fn as_rect(&self) -> Result<Rect, String> {
        Ok(Rect {
            left: self.number("left")?,
            top: self.number("top")?,
            width: self.number("width")?,
            height: self.number("height")?,
        })
    }

    /// `v`, the value of `key`, if it is a JS number that is a whole one in
    /// `min..=max` ([`whole_in`]).
    fn whole(&self, key: &str, v: &JsValue, min: f64, max: f64) -> Result<f64, String> {
        let n = v
            .as_f64()
            .ok_or_else(|| format!("{}: `{}` must be a number", self.who, self.name(key)))?;
        if !whole_in(n, min, max) {
            return Err(format!(
                "{}: `{}` must be a whole number in {min}..={max}",
                self.who,
                self.name(key)
            ));
        }
        Ok(n)
    }

    /// `v`, the value of `key`, as a whole number in `0..=2^53`, which an
    /// f64 carries exactly.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn whole_u64(&self, key: &str, v: &JsValue) -> Result<u64, String> {
        Ok(self.whole(key, v, 0.0, 9_007_199_254_740_992.0)? as u64)
    }

    /// `v`, the value of `key`, as a FILETIME ([`filetime_of`]).
    fn filetime(&self, key: &str, v: &JsValue) -> Result<u64, String> {
        let n = v
            .as_f64()
            .ok_or_else(|| format!("{}: `{}` must be a number", self.who, self.name(key)))?;
        filetime_of(n).ok_or_else(|| {
            format!(
                "{}: `{}` must be a whole number of 100 ns units in 0..2^64",
                self.who,
                self.name(key)
            )
        })
    }

    /// A whole number in `0..=max`.
    // The three cast lints stay on for library code because the 2026-09 audit
    // found five real defects in wire arithmetic. This one cast is the
    // exception the lint cannot see through: `whole` bounds `n` to a finite,
    // whole, non-negative value no greater than `max`, which is a `u32`, so
    // nothing is left to truncate or to lose a sign from. std has no
    // `TryFrom<f64>` to say that instead.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn integer(&self, key: &str, max: u32) -> Result<u32, String> {
        let n = self.whole(key, &self.field(key)?, 0.0, f64::from(max))?;
        Ok(n as u32)
    }

    /// `key` as the clipboard's text limit ([`clipboard_text_limit`]),
    /// core's default when the key is absent.
    fn text_limit(&self, key: &str) -> Result<usize, String> {
        let Some(v) = self.optional(key)? else {
            return Ok(remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES);
        };
        let n = v
            .as_f64()
            .ok_or_else(|| format!("{}: `{}` must be a number", self.who, self.name(key)))?;
        clipboard_text_limit(self.who, &self.name(key), n)
    }

    /// `key` as a display's pixel ratio in percent ([`scale_percent`]).
    fn percent(&self, key: &str) -> Result<u32, String> {
        self.as_percent(key, &self.field(key)?)
    }

    /// Like [`percent`](Self::percent), `None` when the key is absent.
    fn optional_percent(&self, key: &str) -> Result<Option<u32>, String> {
        self.optional(key)?
            .map(|v| self.as_percent(key, &v))
            .transpose()
    }

    fn as_percent(&self, key: &str, v: &JsValue) -> Result<u32, String> {
        v.as_f64().and_then(scale_percent).ok_or_else(|| {
            format!(
                "{}: `{}` must be a whole number in 0..={}",
                self.who,
                self.name(key),
                u32::MAX
            )
        })
    }

    /// A whole number that fits an `i32`: a monitor left of or above the
    /// primary has a negative position.
    // The same exception as `integer`: `whole` bounds `n` to a whole value
    // inside `i32`'s own range, so the cast cannot truncate.
    #[allow(clippy::cast_possible_truncation)]
    fn i32(&self, key: &str) -> Result<i32, String> {
        let range = (f64::from(i32::MIN), f64::from(i32::MAX));
        Ok(self.whole(key, &self.field(key)?, range.0, range.1)? as i32)
    }

    /// A field that has to fit the `u16` the wire carries a desktop size in.
    fn u16(&self, key: &str) -> Result<u16, String> {
        let n = self.integer(key, u32::from(u16::MAX))?;
        u16::try_from(n)
            .map_err(|_| format!("{}: `{}` must fit in 16 bits", self.who, self.name(key)))
    }

    /// An optional function: `None` when the key is absent, `null` or
    /// `undefined`; any other value that is not a function is an error.
    fn function_opt(&self, key: &str) -> Result<Option<js_sys::Function>, String> {
        match self.optional(key)? {
            Some(v) => v
                .dyn_into::<js_sys::Function>()
                .map(Some)
                .map_err(|_| format!("{}: `{}` must be a function", self.who, self.name(key))),
            None => Ok(None),
        }
    }

    /// An optional string: `None` when the key is absent, `null` or
    /// `undefined`; any other value that is not a string is an error.
    fn string_opt(&self, key: &str) -> Result<Option<String>, String> {
        match self.optional(key)? {
            Some(v) => v
                .as_string()
                .map(Some)
                .ok_or_else(|| format!("{}: `{}` must be a string", self.who, self.name(key))),
            None => Ok(None),
        }
    }

    fn function(&self, key: &str) -> Result<js_sys::Function, String> {
        self.field(key)?
            .dyn_into::<js_sys::Function>()
            .map_err(|_| format!("{}: `{}` must be a function", self.who, self.name(key)))
    }

    /// `rejoin`: absent, or a `Uint8Array` that [`rejoin_token`] takes.
    fn rejoin(&self) -> Result<Option<Vec<u8>>, String> {
        let key = "rejoin";
        let Some(v) = self.optional(key)? else {
            return Ok(None);
        };
        let bytes = v
            .dyn_ref::<Uint8Array>()
            .map(Uint8Array::to_vec)
            .ok_or_else(|| format!("{}: `{}` must be a Uint8Array", self.who, self.name(key)))?;
        rejoin_token(self.who, &self.name(key), bytes).map(Some)
    }

    /// `monitors`: absent, or an array of `{ left, top, width, height,
    /// primary, scale }` ([`monitor_requests`]).
    fn monitors(&self) -> Result<Option<Vec<MonitorRequest>>, String> {
        let key = "monitors";
        let Some(list) = self.optional(key)? else {
            return Ok(None);
        };
        monitor_requests(&list, self.who, &self.name(key)).map(Some)
    }

    /// `license`: absent, or `{ hardware, name, held }`, what this browser
    /// is to a licence server and the licences it keeps
    /// (docs/design/2026-12-28-remote-desktop-licensing.md): 16 bytes that
    /// are the same at every connection, a name, and an array of the
    /// `Uint8Array`s `onLicense` gave. One of those that is no licence is
    /// left out rather than refused: it came out of a store something else
    /// may have written to, and costs only a licence asked for again.
    fn license(&self) -> Result<(Option<LicenseDevice>, Vec<License>), String> {
        let key = "license";
        if self.optional(key)?.is_none() {
            return Ok((None, Vec::new()));
        }
        let value = self.object(key)?;
        let of = Fields::of(&value, self.who, format!("{}.", self.name(key)));
        let hardware = of
            .field("hardware")?
            .dyn_ref::<Uint8Array>()
            .map(Uint8Array::to_vec)
            .and_then(|bytes| <[u8; 16]>::try_from(bytes).ok())
            .ok_or_else(|| {
                format!(
                    "{}: `{}` must be a Uint8Array of 16 bytes",
                    self.who,
                    of.name("hardware")
                )
            })?;
        let device = LicenseDevice {
            hardware,
            name: of.string("name")?,
        };
        let held = crate::license::licenses_of(&of.array("held")?);
        Ok((Some(device), held))
    }

    /// `program`: absent, or `{ name, arguments }`, the one program to open
    /// in place of a desktop (docs/design/2026-12-28-one-program-in-the-tab.md).
    fn program(&self) -> Result<Option<Program>, String> {
        let key = "program";
        if self.optional(key)?.is_none() {
            return Ok(None);
        }
        let value = self.object(key)?;
        let of = Fields::of(&value, self.who, format!("{}.", self.name(key)));
        Program::new(&of.string("name")?, &of.string("arguments")?)
            .map(Some)
            .map_err(|bad| format!("{}: `{}`: {bad}", self.who, self.name(key)))
    }

    /// `signal`: absent, or an `AbortSignal` (`crate::cancel`).
    fn signal(&self) -> Result<Option<web_sys::AbortSignal>, String> {
        let key = "signal";
        let Some(v) = self.optional(key)? else {
            return Ok(None);
        };
        v.dyn_into::<web_sys::AbortSignal>()
            .map(Some)
            .map_err(|_| format!("{}: `{}` must be an AbortSignal", self.who, self.name(key)))
    }
}

/// `list` as monitors: an array of `{ left, top, width, height, primary,
/// scale }` in device pixels, `scale` optional, as `connect()`'s `monitors`
/// and the controller's `request_monitor_layout` take one. One reader for
/// both, since the page hands the one what the Desk gave it for the other,
/// and two copies of what a monitor's keys are would drift. `who` is what an
/// error starts with and `at` the name of `list` in it. Whether the monitors
/// make a layout is `LoginRequest::layout`'s question at connect and
/// `SessionLogin::relayout`'s mid-session, not this one's.
///
/// # Errors
///
/// A message naming the first key that is not a monitor's, such as
/// `monitors[0].width`, or `list` when it is not an array.
pub(crate) fn monitor_requests(
    list: &JsValue,
    who: &'static str,
    at: &str,
) -> Result<Vec<MonitorRequest>, String> {
    if !Array::is_array(list) {
        return Err(format!("{who}: `{at}` must be an array"));
    }
    list.unchecked_ref::<Array>()
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let at = format!("{at}[{i}]");
            if !entry.is_object() {
                return Err(format!("{who}: `{at}` must be an object"));
            }
            let m = Fields::of(&entry, who, format!("{at}."));
            Ok(MonitorRequest {
                left: m.i32("left")?,
                top: m.i32("top")?,
                width: m.integer("width", u32::MAX)?,
                height: m.integer("height", u32::MAX)?,
                primary: m.bool("primary")?,
                // The same percent as the top-level `scale`, and absent
                // is none, like 0.
                scale: m.optional_percent("scale")?.unwrap_or(0),
            })
        })
        .collect()
}

/// `files` as an offer of files, `RdpController.share_clipboard_files`'s
/// argument (docs/design/2026-10-22-files-through-the-clipboard.md, 10):
/// an array of `{ path, size, directory, modified }`, `path` an array of
/// strings, `size` a whole number or absent, `directory` a boolean or
/// absent (false), `modified` a whole number or absent; then core's
/// `ClipboardFileOffer::new`, which admits only a well-formed list.
///
/// # Errors
///
/// A message naming the first key that is not as above, such as
/// `files[1].path[0]`, or that the list is not a well-formed offer.
pub(crate) fn file_offer(who: &'static str, files: &JsValue) -> Result<ClipboardFileOffer, String> {
    if !Array::is_array(files) {
        return Err(format!("{who}: `files` must be an array"));
    }
    let entries: Vec<ClipboardFile> = files
        .unchecked_ref::<Array>()
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let at = format!("files[{i}]");
            if !entry.is_object() {
                return Err(format!("{who}: `{at}` must be an object"));
            }
            let f = Fields::of(&entry, who, format!("{at}."));
            let path = f
                .array("path")?
                .iter()
                .enumerate()
                .map(|(j, part)| {
                    part.as_string()
                        .ok_or_else(|| format!("{who}: `{at}.path[{j}]` must be a string"))
                })
                .collect::<Result<Vec<String>, String>>()?;
            let size = match f.optional("size")? {
                Some(v) => Some(f.whole_u64("size", &v)?),
                None => None,
            };
            let directory = match f.optional("directory")? {
                Some(v) => v
                    .as_bool()
                    .ok_or_else(|| format!("{who}: `{at}.directory` must be a boolean"))?,
                None => false,
            };
            let modified = match f.optional("modified")? {
                Some(v) => Some(f.filetime("modified", &v)?),
                None => None,
            };
            Ok(ClipboardFile {
                path,
                size,
                directory,
                modified,
            })
        })
        .collect::<Result<_, _>>()?;
    ClipboardFileOffer::new(entries).ok_or_else(|| {
        format!(
            "{who}: `files` is not a well-formed offer: empty, more than {} entries, a path \
             with an empty, dot or unsafe part or over 259 units, a file without a size or \
             over 4 GiB, or a directory with a size",
            remo_core::MAX_CLIPBOARD_FILES
        )
    })
}

/// A file offset as the page passes one, a JS number: a whole non-negative
/// one as it is, anything else as past every file, which core refuses as
/// out of range.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn file_offset(offset: f64) -> u64 {
    // Whole and in 0..=2^53, where an f64 is exact.
    if whole_in(offset, 0.0, 9_007_199_254_740_992.0) {
        offset as u64
    } else {
        u64::MAX
    }
}

/// `value` as `connect()`'s `clipboard`: `off`, which names no `cliprdr`
/// channel at login, or one of core's three directions, which names it and
/// lets text cross that way (`ClipboardDirection`'s `FromStr`, so the wasm
/// has no spelling of its own). `who` and `key` are what an error names.
///
/// # Errors
///
/// Any other string, exactly as the page passed it: no trimming, no case
/// folding.
pub(crate) fn clipboard_setting(
    who: &str,
    key: &str,
    value: &str,
) -> Result<Option<ClipboardDirection>, String> {
    if value == "off" {
        return Ok(None);
    }
    value
        .parse::<ClipboardDirection>()
        .map(Some)
        .map_err(|e| format!("{who}: `{key}` must be off or {e}"))
}

/// `value` as a direction alone, which the controller's
/// `set_clipboard_direction` takes: off is not one, since whether the
/// session has the channel was settled at login.
///
/// # Errors
///
/// Any string but core's three spellings, naming `key` with core's list.
pub(crate) fn clipboard_direction(
    who: &str,
    key: &str,
    value: &str,
) -> Result<ClipboardDirection, String> {
    value
        .parse()
        .map_err(|e| format!("{who}: `{key}` must be {e}"))
}

/// `value` as a control-character mode, `connect()`'s `clipboardControls`
/// and the controller's `set_clipboard_controls`: core's `FromStr`, so only
/// the exact `keep` hands control characters on (CLAUDE.md, "Clipboard
/// contents are the user's").
///
/// # Errors
///
/// Any string but core's three spellings, naming `key` with core's list.
pub(crate) fn clipboard_controls(
    who: &str,
    key: &str,
    value: &str,
) -> Result<ClipboardControls, String> {
    value
        .parse()
        .map_err(|e| format!("{who}: `{key}` must be {e}"))
}

/// `value` as the largest text that crosses either way, in bytes on the
/// wire, `connect()`'s `clipboardTextLimit` and the controller's
/// `set_clipboard_text_limit`: a whole number from 1 to core's ceiling
/// (`MAX_CLIPBOARD_TEXT_BYTES`, 32 MiB). Which sizes a person is offered is
/// the page's; any within the ceiling is a limit.
///
/// # Errors
///
/// Any other number, naming `key` and the range.
// `whole_in` bounds `value` to a whole number no greater than the ceiling,
// which a `usize` holds on every target, so nothing is truncated and no
// sign is lost.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub(crate) fn clipboard_text_limit(who: &str, key: &str, value: f64) -> Result<usize, String> {
    let max = remo_core::MAX_CLIPBOARD_TEXT_BYTES;
    if whole_in(value, 1.0, max as f64) {
        Ok(value as usize)
    } else {
        Err(format!(
            "{who}: `{key}` must be a whole number of bytes from 1 to {max}"
        ))
    }
}

/// `bytes` as the routing token a rejoin's first login carries
/// (`connect()`'s `rejoin`, docs/design/2026-10-21-rejoin-after-a-drop.md):
/// not empty, and within what a Connection Request can carry, by core's own
/// rule (`x224::routing_token_fits`), so that a token the request could not
/// carry is the page's error before a socket opens rather than the login's
/// after one has.
///
/// # Errors
///
/// A message naming `key`, and nothing of the bytes: they are what routes
/// a connection to a session (D6).
pub(crate) fn rejoin_token(who: &str, key: &str, bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    use remo_core::protocol::x224::{routing_token_fits, MAX_CONNECTION_REQUEST_VARIABLE};
    if bytes.is_empty() || !routing_token_fits(&bytes) {
        return Err(format!(
            "{who}: `{key}` must be a Uint8Array of at least one byte that an X.224 Connection \
             Request can carry ({MAX_CONNECTION_REQUEST_VARIABLE} bytes with its CR LF), not {}",
            bytes.len()
        ));
    }
    Ok(bytes)
}

/// Every key `connect` reads, the required and the optional (`monitors`,
/// `rejoin`).
const CONNECT_KEYS: &[&str] = &[
    "url",
    "domain",
    "user",
    "password",
    "width",
    "height",
    "audio",
    "audioOpus",
    "scale",
    "monitors",
    "rejoin",
    "clipboard",
    "clipboardControls",
    "clipboardTextLimit",
    "onBitmap",
    "onH264",
    "onPicture",
    "onAudio",
    "onPointerHide",
    "onPointerCached",
    "onPointerUpdate",
    "onResize",
    "onStatus",
    "onClipboard",
    "camera",
    "microphone",
    "usb",
    "printer",
    "drive",
    "program",
    "onCamera",
    "onMicrophone",
    "onUsb",
    "onPrinter",
    "onDrive",
    "license",
    "onLicense",
    "signal",
];

/// The first of `keys` that `connect` does not read, if any. A required key
/// mistyped is already an error, as missing; an optional one mistyped
/// (`monitor` for `monitors`) would be read as absent and log in as one
/// desktop with nothing said.
fn unknown_key(keys: impl IntoIterator<Item = String>) -> Option<String> {
    keys.into_iter()
        .find(|k| !CONNECT_KEYS.contains(&k.as_str()))
}

/// Everything one `connect` call needs.
pub struct ConnectOptions {
    /// The page's own `ws(s)://.../ws?target=...`.
    pub proxy_url: String,
    /// What the login asks for, which `login.rs` turns into core's options.
    pub login: LoginRequest,
    /// The page's event sinks.
    pub callbacks: Callbacks,
    /// `signal`: the attempt's `AbortSignal`, which the page aborts when a
    /// Cancel or a newer Connect supersedes the attempt (`crate::cancel`).
    pub cancel: Option<web_sys::AbortSignal>,
}

impl ConnectOptions {
    /// Read the object `connect` was handed.
    ///
    /// # Errors
    ///
    /// A message naming the first key it does not take, or the first that
    /// is missing, of the wrong type or out of range — text for the page to
    /// show, like every other error `connect` returns.
    pub fn from_js(value: &JsValue) -> Result<Self, String> {
        if !value.is_object() {
            return Err("connect: expected an options object".into());
        }
        let own = js_sys::Object::keys(value.unchecked_ref::<js_sys::Object>());
        if let Some(key) = unknown_key(own.iter().filter_map(|k| k.as_string())) {
            return Err(format!(
                "connect: options object has a key it does not take, `{key}`"
            ));
        }
        let f = Fields::of(value, "connect", String::new());
        let (license_device, licenses) = f.license()?;
        Ok(Self {
            proxy_url: f.string("url")?,
            login: LoginRequest {
                domain: f.string("domain")?,
                user: f.string("user")?,
                // MS-RDPBCGR carries both as u16; core clamps to what a
                // desktop may actually be.
                width: f.u16("width")?,
                height: f.u16("height")?,
                audio: f.bool("audio")?,
                // Optional (default false), so a page from before Opus, or
                // one whose browser cannot decode it, simply gets PCM. Set
                // from the page's `AudioDecoder` probe.
                audio_opus: f.bool_opt("audioOpus")?,
                // Clamped by `login_scale`, through `DisplayScale::from_ratio`,
                // rather than refused: 0..=100 asks for no scale, and above
                // 500 asks for 500%, because MS-RDPBCGR 2.2.1.3.2 has the
                // server ignore a desktopScaleFactor outside 100..=500.
                scale: f.percent("scale")?,
                // Optional: a page with one display has no layout to give,
                // and a layout replaces the three above.
                monitors: f.monitors()?,
                // Optional: only a reconnect after a lost session has the
                // token of the session it rejoins.
                rejoin: f.rejoin()?,
                // Both required, the mode even with the clipboard off, where
                // it does nothing: the page's one call always says what it
                // wants, so a stored mode is never dropped on the way by a
                // key left out (docs/design/2026-09-28-clipboard.md, "wasm").
                clipboard: clipboard_setting("connect", "clipboard", &f.string("clipboard")?)?,
                clipboard_controls: clipboard_controls(
                    "connect",
                    "clipboardControls",
                    &f.string("clipboardControls")?,
                )?,
                // Optional: core's 2 MiB for a page that names none.
                clipboard_text_limit: f.text_limit("clipboardTextLimit")?,
                // Optional, false for a page from before the devices: each
                // is true where the page can serve the device in this
                // browser (docs/design/2026-12-03-camera-microphone-and-usb.md).
                camera: f.bool_opt("camera")?,
                microphone: f.bool_opt("microphone")?,
                usb: f.bool_opt("usb")?,
                // And whether its session may have a printer
                // (docs/design/2026-12-27-printing-to-this-computer.md).
                printer: f.bool_opt("printer")?,
                // Or a folder of this computer's
                // (docs/design/2026-12-28-a-folder-of-this-computers.md).
                drive: f.bool_opt("drive")?,
                // Optional: the whole desktop without it.
                program: f.program()?,
                // Optional: without it a server that asks for a licence is
                // refused (docs/design/2026-12-28-remote-desktop-licensing.md).
                license_device,
                licenses,
                // Read last, so a key refused after it cannot drop the
                // password before the request that wipes it holds it.
                password: f.string("password")?,
            },
            callbacks: Callbacks {
                on_bitmap: f.function("onBitmap")?,
                on_h264: f.function("onH264")?,
                on_picture: f.function("onPicture")?,
                on_audio: f.function("onAudio")?,
                on_pointer_hide: f.function("onPointerHide")?,
                on_pointer_cached: f.function("onPointerCached")?,
                on_pointer_update: f.function("onPointerUpdate")?,
                on_resize: f.function("onResize")?,
                on_status: f.function("onStatus")?,
                on_clipboard: f.function("onClipboard")?,
                on_camera: f.function_opt("onCamera")?,
                on_microphone: f.function_opt("onMicrophone")?,
                on_usb: f.function_opt("onUsb")?,
                on_printer: f.function_opt("onPrinter")?,
                on_drive: f.function_opt("onDrive")?,
                on_license: f.function_opt("onLicense")?,
            },
            cancel: f.signal()?,
        })
        .and_then(Self::with_device_callbacks)
    }

    /// A device asked for needs its callback: the server's requests for the
    /// camera's samples or a USB device's transfers would otherwise go
    /// nowhere, and the server wait on them.
    fn with_device_callbacks(self) -> Result<Self, String> {
        let pairs = [
            (
                self.login.camera,
                self.callbacks.on_camera.is_some(),
                "camera",
                "onCamera",
            ),
            (
                self.login.microphone,
                self.callbacks.on_microphone.is_some(),
                "microphone",
                "onMicrophone",
            ),
            (
                self.login.usb,
                self.callbacks.on_usb.is_some(),
                "usb",
                "onUsb",
            ),
            (
                self.login.printer,
                self.callbacks.on_printer.is_some(),
                "printer",
                "onPrinter",
            ),
            (
                self.login.drive,
                self.callbacks.on_drive.is_some(),
                "drive",
                "onDrive",
            ),
            // A licence nobody keeps is one the company's licence server
            // counts and this browser cannot give back.
            (
                self.login.license_device.is_some(),
                self.callbacks.on_license.is_some(),
                "license",
                "onLicense",
            ),
        ];
        for (asked, has, key, callback) in pairs {
            if asked && !has {
                return Err(format!(
                    "connect: `{callback}` must be a function when `{key}` is {}",
                    if key == "license" { "given" } else { "true" }
                ));
            }
        }
        Ok(self)
    }
}

/// The most media types a camera offers: MS-RDPECAM's list has no bound of
/// its own, and a page offers a handful.
pub const MAX_CAMERA_MEDIA_TYPES: usize = 64;

/// The media types `add_camera` takes: an array of 1 to
/// [`MAX_CAMERA_MEDIA_TYPES`] objects `{ format, width, height, fpsNumerator,
/// fpsDenominator }`, `format` one of the contract's names, sizes 1 to 8192
/// and the frame rate's parts 1 to 1000; square pixels, and the server asked
/// to decode a compressed format.
///
/// # Errors
///
/// A message naming the first entry and key at fault.
pub fn camera_media_types(who: &'static str, value: &JsValue) -> Result<Vec<MediaType>, String> {
    let list = value
        .dyn_ref::<Array>()
        .ok_or_else(|| format!("{who}: `mediaTypes` must be an array"))?;
    let count = usize::try_from(list.length()).unwrap_or(usize::MAX);
    if count == 0 || count > MAX_CAMERA_MEDIA_TYPES {
        return Err(format!(
            "{who}: `mediaTypes` must hold 1 to {MAX_CAMERA_MEDIA_TYPES} media types, not {count}"
        ));
    }
    let mut out = Vec::with_capacity(count);
    for (i, entry) in list.iter().enumerate() {
        let f = Fields::of(&entry, who, format!("mediaTypes[{i}]."));
        let name = f.string("format")?;
        let format = crate::devices::format_of(&name).ok_or_else(|| {
            format!("{who}: `mediaTypes[{i}].format` names no format this page sends, {name:?}")
        })?;
        out.push(MediaType {
            format,
            width: f
                .integer("width", 8192)
                .and_then(|w| at_least_one(who, &f, "width", w))?,
            height: f
                .integer("height", 8192)
                .and_then(|h| at_least_one(who, &f, "height", h))?,
            frame_rate_numerator: f
                .integer("fpsNumerator", 1000)
                .and_then(|n| at_least_one(who, &f, "fpsNumerator", n))?,
            frame_rate_denominator: f
                .integer("fpsDenominator", 1000)
                .and_then(|n| at_least_one(who, &f, "fpsDenominator", n))?,
            pixel_aspect_ratio_numerator: 1,
            pixel_aspect_ratio_denominator: 1,
            flags: crate::devices::media_flags(format),
        });
    }
    Ok(out)
}

/// `value` when it is not 0, else the error naming `key`.
fn at_least_one(who: &str, f: &Fields<'_>, key: &str, value: u32) -> Result<u32, String> {
    if value == 0 {
        return Err(format!("{who}: `{}` must be at least 1", f.name(key)));
    }
    Ok(value)
}

/// The most configurations a USB device's descriptor may say (USB 2.0
/// 9.6.1's bNumConfigurations is a byte; a page reads what the device has).
const MAX_USB_CONFIGURATIONS: usize = 32;

/// The longest string of a USB device's the page hands on: a string
/// descriptor holds at most 126 UTF-16 units (USB 2.0 9.6.7).
const MAX_USB_STRING: usize = 255;

/// What `usb_add` takes: `{ deviceDescriptor, configurations, product?,
/// manufacturer?, serial?, highSpeed }`, the descriptors `Uint8Array`s.
/// Core reads the descriptors.
///
/// # Errors
///
/// A message naming the key at fault.
pub fn usb_device_info(who: &'static str, value: &JsValue) -> Result<UsbDeviceInfo, String> {
    if !value.is_object() {
        return Err(format!("{who}: `info` must be an object"));
    }
    let f = Fields::of(value, who, "info.".into());
    let device_descriptor = js_bytes(who, "info.deviceDescriptor", &f.field("deviceDescriptor")?)?;
    let list = f.array("configurations")?;
    let count = usize::try_from(list.length()).unwrap_or(usize::MAX);
    if count > MAX_USB_CONFIGURATIONS {
        return Err(format!(
            "{who}: `info.configurations` must hold at most {MAX_USB_CONFIGURATIONS}, not {count}"
        ));
    }
    let mut configurations = Vec::with_capacity(count);
    for (i, entry) in list.iter().enumerate() {
        configurations.push(js_bytes(who, &format!("info.configurations[{i}]"), &entry)?);
    }
    let text = |key: &str| -> Result<Option<String>, String> {
        Ok(f.string_opt(key)?
            .map(|s| s.chars().take(MAX_USB_STRING).collect()))
    };
    Ok(UsbDeviceInfo {
        device_descriptor,
        configurations,
        product: text("product")?,
        manufacturer: text("manufacturer")?,
        serial: text("serial")?,
        high_speed: f.bool("highSpeed")?,
    })
}

/// The most isochronous packets one completion lists (a URB's
/// NumberOfPackets is a 32-bit count, but a transfer of more than a second
/// of packets is none a server asks for).
const MAX_USB_PACKETS: usize = 8192;

/// What `usb_complete` takes: `{ status, data?, written?, packets? }`.
///
/// # Errors
///
/// A message naming the key at fault.
pub fn usb_completion(who: &'static str, value: &JsValue) -> Result<UsbCompletion, String> {
    if !value.is_object() {
        return Err(format!("{who}: `completion` must be an object"));
    }
    let f = Fields::of(value, who, "completion.".into());
    let name = f.string("status")?;
    let status = crate::devices::status_of(&name)
        .ok_or_else(|| format!("{who}: `completion.status` is no status, {name:?}"))?;
    let data = match f.optional("data")? {
        Some(v) => js_bytes(who, "completion.data", &v)?,
        None => Vec::new(),
    };
    let written = match f.optional("written")? {
        Some(_) => f.integer("written", u32::MAX)?,
        None => 0,
    };
    let mut packets = Vec::new();
    if f.optional("packets")?.is_some() {
        let list = f.array("packets")?;
        let count = usize::try_from(list.length()).unwrap_or(usize::MAX);
        if count > MAX_USB_PACKETS {
            return Err(format!(
                "{who}: `completion.packets` must hold at most {MAX_USB_PACKETS}, not {count}"
            ));
        }
        for (i, entry) in list.iter().enumerate() {
            let p = Fields::of(&entry, who, format!("completion.packets[{i}]."));
            let name = p.string("status")?;
            let status = crate::devices::status_of(&name).ok_or_else(|| {
                format!("{who}: `completion.packets[{i}].status` is no status, {name:?}")
            })?;
            packets.push((status, p.integer("length", u32::MAX)?));
        }
    }
    Ok(UsbCompletion {
        status,
        data,
        written,
        packets,
    })
}

/// What the `Desk` class's errors start with, as `connect`'s start with
/// `connect`.
const DESK: &str = "Desk";

/// The object `new Desk({ displays, primary, matchDensity })` takes, read off
/// the JS value: `displays` an array of `{ screen, view, ratio }`, `screen`
/// and `view` each `{ left, top, width, height }`, and the numbers as the
/// page measured them, which [`Desk::new`](crate::desk::Desk::new) checks.
///
/// # Errors
///
/// A message naming the first key that is missing or of the wrong type,
/// such as `displays[1].view.height`.
pub fn desk_request(value: &JsValue) -> Result<DeskRequest, String> {
    if !value.is_object() {
        return Err(format!("{DESK}: expected an options object"));
    }
    let f = Fields::of(value, DESK, String::new());
    let displays = f
        .array("displays")?
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let at = format!("displays[{i}]");
            if !entry.is_object() {
                return Err(format!("{DESK}: `{at}` must be an object"));
            }
            let d = Fields::of(&entry, DESK, format!("{at}."));
            Ok(DisplayRequest {
                screen: d.rect("screen")?,
                view: d.rect("view")?,
                ratio: d.number("ratio")?,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(DeskRequest {
        displays,
        primary: f.number("primary")?,
        match_density: f.bool("matchDensity")?,
    })
}

/// `desk.view_measured(view, room)`'s `room`: `{ left, top, width, height }`,
/// where the view's box can go now that its window has changed, in CSS px on
/// the screens. The numbers are read as the page measured them, and
/// [`Desk::view_measured`](crate::desk::Desk::view_measured) checks them.
///
/// # Errors
///
/// A message naming `room` when it is not an object, or the first key that
/// is missing or not a number, such as `room.width`.
pub fn desk_room(value: &JsValue) -> Result<Rect, String> {
    let who = "Desk.view_measured";
    if !value.is_object() {
        return Err(format!("{who}: `room` must be an object"));
    }
    Fields::of(value, who, "room.".into()).as_rect()
}

/// `canvas.pointer(x, y, box, ratio)`'s `box`, the canvas's
/// `getBoundingClientRect()`: its `width` and `height` in CSS px as the page
/// measured them, which [`OneCanvas::pointer`](crate::canvas::OneCanvas::pointer)
/// takes as they are. Read through the prototype chain, as a `DOMRect`'s
/// are accessors there (Geometry Interfaces 1, `DOMRectReadOnly`).
///
/// # Errors
///
/// A message naming `box` when it is not an object, or `box.width` or
/// `box.height` when it is missing or not a number.
pub fn canvas_box(value: &JsValue) -> Result<(f64, f64), String> {
    let who = "OneCanvas.pointer";
    if !value.is_object() {
        return Err(format!("{who}: `box` must be an object"));
    }
    let f = Fields::of(value, who, "box.".into());
    Ok((f.number("width")?, f.number("height")?))
}

/// `desk.set_parts(parts)`'s argument: `onResize`'s third, an array of
/// `{ x, y, width, height }` ([`part_fields`](crate::events::part_fields))
/// and `null` for a monitor the server did not serve.
///
/// # Errors
///
/// A message naming the entry or key that is not one, such as
/// `parts[1].width` past the `u16` a desktop's size is.
pub fn desk_parts(value: &JsValue) -> Result<Vec<Option<DesktopPart>>, String> {
    let who = "Desk.set_parts";
    if !Array::is_array(value) {
        return Err(format!("{who}: `parts` must be an array"));
    }
    value
        .unchecked_ref::<Array>()
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            if entry.is_null() || entry.is_undefined() {
                return Ok(None);
            }
            let at = format!("parts[{i}]");
            if !entry.is_object() {
                return Err(format!("{who}: `{at}` must be an object or null"));
            }
            let p = Fields::of(&entry, who, format!("{at}."));
            Ok(Some(DesktopPart {
                origin: (p.i32("x")?, p.i32("y")?),
                size: (p.u16("width")?, p.u16("height")?),
            }))
        })
        .collect()
}

/// `pointer_update`'s `rgba`, the `Desk`'s and `OneCanvas`'s, copied into
/// the wasm: a `Uint8ClampedArray` (what `image.data.slice()` gives) or a
/// `Uint8Array` that JavaScript owns. `who` is the method the page called,
/// which every error starts with.
///
/// A view of the wasm's own memory is refused, which is what
/// `onPointerUpdate`'s `ImageData` is (see `deliver_pointer`): copying it
/// in allocates first, the allocation can grow the memory, and growing
/// detaches every view of it (WebAssembly JS API, `grow`), so what was
/// copied would not be the image. The page copies it before the call.
///
/// # Errors
///
/// `rgba` is neither array, or is a view of the wasm's memory.
pub fn pointer_pixels(who: &str, value: &JsValue) -> Result<Vec<u8>, String> {
    js_bytes(who, "rgba", value)
}

/// `value`, an argument `name` of `who`, as bytes copied into the wasm: a
/// `Uint8ClampedArray` or a `Uint8Array` that JavaScript owns, never a view
/// of the wasm's own memory ([`pointer_pixels`] says why), nor one detached
/// when that memory grew.
///
/// # Errors
///
/// `value` is neither array, or is a view of the wasm's memory, or a
/// detached one.
pub fn js_bytes(who: &str, name: &str, value: &JsValue) -> Result<Vec<u8>, String> {
    let clamped = value.dyn_ref::<Uint8ClampedArray>();
    let plain = value.dyn_ref::<Uint8Array>();
    // Read off the array itself: a new view over its buffer would throw if
    // the buffer were detached.
    let (buffer, length) = match (clamped, plain) {
        (Some(a), _) => (a.buffer(), a.length()),
        (None, Some(a)) => (a.buffer(), a.length()),
        (None, None) => {
            return Err(format!(
                "{who}: `{name}` must be a Uint8ClampedArray or a Uint8Array"
            ))
        }
    };
    // A view made over the wasm's memory before it grew holds the old
    // buffer, detached (WebAssembly JS API, `grow`): no longer the memory's,
    // so the check after this passes it, and copying out of it throws. It is
    // refused by ES2024's `ArrayBuffer.prototype.detached`, which the
    // browsers this page runs on have (audit 2026-10-22, WASM-003).
    if js_sys::Reflect::get(&buffer, &JsValue::from_str("detached"))
        .is_ok_and(|detached| detached.as_bool() == Some(true))
    {
        return Err(format!(
            "{who}: `{name}` is a detached view, left behind when the wasm's memory grew; \
             pass a copy (`image.data.slice()`)"
        ));
    }
    let memory = wasm_bindgen::memory().unchecked_into::<WebAssembly::Memory>();
    if JsValue::from(buffer) == memory.buffer() {
        return Err(format!(
            "{who}: `{name}` is a view of the wasm's own memory, which the call can detach; \
             pass a copy (`image.data.slice()`)"
        ));
    }
    let Ok(length) = usize::try_from(length) else {
        return Err(format!(
            "{who}: `{name}` is longer than this build can hold"
        ));
    };
    // Not the wasm's memory, so this allocation cannot detach it, and the
    // lengths `copy_to` checks still agree after it.
    let mut out = vec![0; length];
    if let Some(a) = clamped {
        a.copy_to(&mut out);
    } else if let Some(a) = plain {
        a.copy_to(&mut out);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    /// A file's write time as the page computes it, `fileTimeOf` in
    /// `input.mjs`: 1970 is 116,444,736,000,000,000 and today ~1.34e17,
    /// both past 2^53, and both taken (audit 2026-10-22: every real file was
    /// refused, so no paste of files reached the remote desktop).
    #[test]
    fn a_files_write_time_past_2_to_the_53_is_taken() {
        use super::filetime_of;
        let page = |ms: f64| (ms + 11_644_473_600_000.0) * 10_000.0;
        assert_eq!(filetime_of(page(0.0)), Some(116_444_736_000_000_000));
        // 2026-10-23T00:00:00Z.
        let today = page(1_792_713_600_000.0);
        assert_eq!(filetime_of(today), Some(today as u64));
        assert_eq!(filetime_of(0.0), Some(0));
        for bad in [
            -1.0,
            0.5,
            f64::NAN,
            f64::INFINITY,
            18_446_744_073_709_551_616.0,
        ] {
            assert_eq!(filetime_of(bad), None, "{bad}");
        }
    }

    /// `rejoin`'s bytes: one at least, and no more than core's builder can
    /// carry with the CR LF it adds, and an error names the key and the
    /// length alone.
    #[test]
    fn a_rejoin_token_is_one_a_connection_request_can_carry() {
        use super::rejoin_token;
        let token = b"Cookie: msts=4242\r\n".to_vec();
        assert_eq!(rejoin_token("connect", "rejoin", token.clone()), Ok(token));
        assert_eq!(
            rejoin_token("connect", "rejoin", vec![b'x'; 238]),
            Ok(vec![b'x'; 238])
        );
        for bad in [Vec::new(), vec![b'x'; 239], vec![b'x'; 4096]] {
            let len = bad.len();
            let err = rejoin_token("connect", "rejoin", bad).unwrap_err();
            assert_eq!(
                err,
                format!(
                    "connect: `rejoin` must be a Uint8Array of at least one byte that an X.224 \
                     Connection Request can carry (240 bytes with its CR LF), not {len}"
                )
            );
        }
    }

    use super::{
        clipboard_controls, clipboard_direction, clipboard_setting, scale_percent, unknown_key,
        CONNECT_KEYS,
    };
    use remo_core::{ClipboardControls, ClipboardDirection};

    /// A mistyped key is refused by name (BR-37): `monitor` for `monitors`
    /// would otherwise log in as one desktop with nothing said.
    #[test]
    fn a_key_connect_does_not_take_is_named() {
        let mut keys: Vec<String> = CONNECT_KEYS.iter().map(|k| (*k).to_string()).collect();
        assert_eq!(unknown_key(keys.clone()), None);
        keys.insert(3, "monitor".to_string());
        keys.push("Width".to_string());
        assert_eq!(unknown_key(keys).as_deref(), Some("monitor"));
    }

    /// A direction on its own, as the controller's `set_clipboard_direction`
    /// takes one: off is not one, since whether the session has the channel
    /// was settled at login; paused is, the channel open and nothing
    /// crossing it (docs/design/2026-10-22-clipboard-paused.md).
    #[test]
    fn a_direction_is_one_of_cores_four_and_off_is_not_one() {
        let who = "RdpController.set_clipboard_direction";
        let read = |v: &str| clipboard_direction(who, "direction", v);
        assert_eq!(read("both"), Ok(ClipboardDirection::Both));
        assert_eq!(read("to-remote"), Ok(ClipboardDirection::ToRemote));
        assert_eq!(read("to-local"), Ok(ClipboardDirection::ToLocal));
        assert_eq!(read("paused"), Ok(ClipboardDirection::Paused));
        for bad in ["off", "", "BOTH", "to_local", "Paused"] {
            assert_eq!(
                read(bad),
                Err(format!(
                    "{who}: `direction` must be one of both, to-remote, to-local or paused"
                )),
                "{bad:?}"
            );
        }
    }

    /// `clipboard` is off or a direction, spelled as core spells one, and
    /// nothing else: no trimming, no case folding, since the page's one
    /// call says exactly what it wants.
    #[test]
    fn the_clipboard_key_is_off_or_a_direction_in_cores_spelling() {
        let read = |v: &str| clipboard_setting("connect", "clipboard", v);
        assert_eq!(read("off"), Ok(None));
        assert_eq!(read("both"), Ok(Some(ClipboardDirection::Both)));
        assert_eq!(read("to-remote"), Ok(Some(ClipboardDirection::ToRemote)));
        assert_eq!(read("to-local"), Ok(Some(ClipboardDirection::ToLocal)));
        assert_eq!(
            read("paused"),
            Ok(Some(ClipboardDirection::Paused)),
            "the channel, nothing crossing"
        );
        for bad in [
            "",
            "Off",
            "OFF",
            "on",
            "true",
            "Both",
            " both",
            "to_remote",
            "toLocal",
        ] {
            assert_eq!(
                read(bad),
                Err(
                    "connect: `clipboard` must be off or one of both, to-remote, to-local or paused"
                        .to_string()
                ),
                "{bad:?}"
            );
        }
    }

    /// A text limit is any whole number of bytes from 1 to core's ceiling,
    /// and anything else is an error naming the key and the range.
    #[test]
    fn a_text_limit_is_a_whole_number_of_bytes_within_the_ceiling() {
        let read = |v: f64| super::clipboard_text_limit("connect", "clipboardTextLimit", v);
        let max = remo_core::MAX_CLIPBOARD_TEXT_BYTES;
        assert_eq!(read(1.0), Ok(1));
        assert_eq!(read(2_097_152.0), Ok(2 << 20));
        assert_eq!(read(33_554_432.0), Ok(max));
        for bad in [0.0, -1.0, 0.5, 33_554_433.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                read(bad),
                Err(
                    "connect: `clipboardTextLimit` must be a whole number of bytes from 1 to \
                     33554432"
                        .to_string()
                ),
                "{bad}"
            );
        }
    }

    /// Only the exact `keep` hands control characters on (CLAUDE.md,
    /// "Clipboard contents are the user's"): every other spelling is refused
    /// with core's list, never read as a mode.
    #[test]
    fn the_control_character_mode_is_one_of_cores_three_spellings() {
        let read = |v: &str| clipboard_controls("connect", "clipboardControls", v);
        assert_eq!(read("strip"), Ok(ClipboardControls::Strip));
        assert_eq!(read("strip-bidi"), Ok(ClipboardControls::StripBidi));
        assert_eq!(read("keep"), Ok(ClipboardControls::Keep));
        for bad in [
            "KEEP",
            "Keep",
            "keep ",
            "strip_bidi",
            "stripBidi",
            "",
            "off",
            "true",
        ] {
            assert_eq!(
                read(bad),
                Err(
                    "connect: `clipboardControls` must be one of strip, strip-bidi or keep"
                        .to_string()
                ),
                "{bad:?}"
            );
        }
    }

    /// A `devicePixelRatio` over 10 is a display someone is looking at:
    /// Windows at 300% with the page zoomed to 500% is 15. `login_scale`
    /// clamps it to 500%, as a mid-session resize does, so the connect has
    /// no reason to refuse it, and a `u32` is the only bound.
    #[test]
    fn any_whole_percent_a_u32_holds_is_read() {
        for n in [
            0.0,
            100.0,
            200.0,
            1000.0,
            1001.0,
            1500.0,
            f64::from(u32::MAX),
        ] {
            assert_eq!(scale_percent(n), Some(n as u32), "{n}");
        }
    }

    #[test]
    fn a_percent_that_is_not_a_whole_u32_is_refused() {
        for n in [
            -1.0,
            0.5,
            150.5,
            f64::from(u32::MAX) + 1.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            assert_eq!(scale_percent(n), None, "{n}");
        }
    }
}
