# Design: images on the clipboard, for the browser client

Date: 2026-10-17
Status: decided on 2026-10-17, in the maintainer's absence
(decisions D1 to D10 below; the maintainer may overturn any). Built and checked: tasks 09
to 11 of the implementation plan built it ("Build plan"), and
`make live_clipboard` passed every check against GNOME Remote Desktop 51.0 on testhost on 2026-10-18, the
two image checks included ("Desk checks"); the browser's checks at the desk on a Mac
are still to be made. Two choices
this text adds to the decisions, A1 and A2, are marked as such and listed again under
"Open questions".
Scope: `remo-core` (`protocol/cliprdr`: the image formats, a DIB codec, the handler's
fetch, offer and echo rules for images, one login option, one event variant, one
session method; `client/channel.rs`: a reassembly cap that follows the request),
`remo-wasm` (one controller method, one exported cap, the `onClipboard` image
report), `static/` (the paste route and the writes, for images), and the live check
`remo-live/tests/live_clipboard.rs`, as the file is named today: when this was built it
lived in the crate of a client since removed.
Specs: [MS-RDPECLIP] v20240423 as the text design reads it; [MS-WMF] for the
device-independent bitmap; the PNG Specification (Third Edition, W3C Recommendation 24
June 2025); the W3C Clipboard API and events Editor's Draft of 24 June 2026 ("the ED");
HTML (WHATWG, read 2026-10-17). `CF_DIB` (8) and `CF_DIBV5` (17) are Win32's "Standard
Clipboard Formats", which MS-RDPECLIP names (4.1.5's list carries both) but does not
define. `PNG` as a registered format name has no specification: it is what Windows
applications register (inferred from FreeRDP's and Windows applications' behaviour
reported publicly, unmeasured here).
Evidence is tagged **source** (read in the named file at the named lines), **measured**
(seen on testhost or a Mac), or **inferred** (reasoned, to be checked at the desk).

This text builds on `docs/design/2026-09-28-clipboard.md` ("the text design") and
changes none of its rules for text. Where it says "as for text", the text design's rule
holds unchanged for images.

## Who it is for

Anyone using the browser client who copies a screenshot, a picture from a web page or a
diagram between the machine in front of them and the remote desktop. The maintainer
asked on 2026-10-17: copying images between this computer and the remote desktop, if possible. It is: GNOME Remote Desktop exchanges PNG bytes under
a format named `image/png` and bitmaps under `CF_DIB` (below), and every browser this
client supports reads and writes `image/png` (the ED 6.4.1 and 6.4.2 make it mandatory).

## What GNOME Remote Desktop does

**Source**: GNOME Remote Desktop 51.0, `src/grd-clipboard-rdp.c`, fetched from
`https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/raw/51.0/src/grd-clipboard-rdp.c`
on 2026-10-17 (2,677 lines).

- **Its names and ids** (`:34-44`): `GRD_CFSTR_MIME_HTML "HTML Format"`,
  `GRD_CFSTR_MIME_PNG "image/png"`, `GRD_CFSTR_MIME_JPEG "image/jpeg"`,
  `GRD_CFSTR_MIME_GIF "image/gif"`; the ids it gives them are its own,
  `GRD_CF_HTML 0xD010`, `GRD_CF_PNG 0xD011`, `GRD_CF_JPEG 0xD012`, `GRD_CF_GIF 0xD013`,
  `GRD_CF_TEXT_URILIST 0xD014`.
- **Advertising the remote clipboard to us** (`:301-353`, the switch over Mutter's mime
  types): `image/bmp` → `CF_DIB` unnamed (`:319-321`); `image/tiff` → `CF_TIFF`
  (`:322-324`); `image/gif`, `image/jpeg`, `image/png` → `0xD013`, `0xD012`, `0xD011`
  named `"image/gif"`, `"image/jpeg"`, `"image/png"` (`:325-336`); `text/html` →
  `0xD010 "HTML Format"` (`:314-318`); text → `CF_UNICODETEXT` and `CF_TEXT`
  (`:306-313`); `text/uri-list` → `0xD014 "FileGroupDescriptorW"` (`:337-350`). So a
  GNOME screenshot copied in the session reaches us as one entry, `0xD011 "image/png"`
  (inferred: Mutter offers what the application offered, and GNOME Screenshot offers
  `image/png`; task 11 measures it).
- **Reading our Format List** (`cliprdr_client_format_list`, `:1064`; the names at
  `:1146-1169`, the ids at `:1170-1209`): an entry *named* `"image/png"`, `"image/jpeg"`
  or `"image/gif"` becomes that mime type, whatever its id; `"HTML Format"` becomes
  `text/html`; unnamed `CF_DIB` becomes `image/bmp`, `CF_TIFF` `image/tiff`;
  CF_UNICODETEXT is preferred over CF_TEXT (`:1081-1110`). Any other entry is logged at
  `debug` as unknown (`:1206-1208`) and ignored, so our `PNG` entry costs GNOME Remote Desktop nothing.
- **Asking us for our data** (`:678`): `requestedFormatId` is the id *we* listed for that
  mime type, so a named format is requested by the id its sender chose.
- **Serving our Format Data Request** (`cliprdr_client_format_data_request`, `:1591`;
  the switch at `:1603-1655`): `CF_DIB` is read from Mutter as `image/bmp` and converted
  by WinPR (`:1629-1634`, `needs_conversion`); `0xD011`, `0xD012`, `0xD013` and
  `CF_TIFF` are passed through as the application gave them (`:1635-1646`).
- **Taking our answer** (`:2033-2049`): text, HTML, `image/bmp` and file lists go
  through `convert_client_content_for_server` (`:1809`), where our `CF_DIB` becomes
  `image/bmp` by WinPR (`:1841-1843`); every other type, `image/png` among them, is
  handed to Mutter as the bytes we sent (`:2046-2049`).

So the exchange with GNOME Remote Desktop is PNG bytes under the name `image/png`, each way, with
`CF_DIB` beside it where an application offers a BMP.

## Decisions (taken 2026-10-17 in the maintainer's absence)

- **D1. Images follow the clipboard's switch, with no control of their own.** Core
  fetches and offers images only when `LoginOptions::clipboard_images` is true: a new
  field, `false` by default, cloned by `follow()`, read only when `clipboard` is `Some`.
  The wasm sets it whenever the connection shares the clipboard, and the live harness
  whenever its run does. A client that cannot put an image on the local clipboard leaves
  it false, so nothing crosses the link it cannot use.
- **D2. Formats.** Receiving, in this order of preference when a server list offers
  several: an entry named `image/png` or `PNG` (the bytes are a PNG and pass through as
  they are), else `CF_DIBV5` (17), else `CF_DIB` (8), both decoded by core to RGBA.
  Offering: three entries, `image/png` (for GNOME Remote Desktop), `PNG` (for Windows applications) and
  `CF_DIB` (understood everywhere; built by core from the pixels the page decoded:
  32 bpp, BI_RGB, bottom-up, alpha dropped). No JPEG, GIF or TIFF either way: the
  browser writes `image/png` only (the ED 6.4.2). The DIB is [MS-WMF]'s
  DeviceIndependentBitmap without a file header (2.2.2.9): a BitmapInfoHeader (40
  bytes, 2.2.2.3), BitmapV4Header (108, 2.2.2.4) or BitmapV5Header (124, 2.2.2.5), then
  the bits. `Compression` (2.1.1.7) BI_RGB (0) or BI_BITFIELDS (3) with three or four
  masks; `BitCount` (2.1.1.3) 24 or 32 only, anything else `NotCopied::Unsupported`; a
  negative height is top-down; rows padded to 4 bytes.
- **D3. An image wins a server list.** A list that offers an image format fetches the
  image and nothing else from it: an application that copies an image lists its markup
  as text too, and the image is what was copied. A list without one is text, as today.
  One request at a time stays the rule.
- **D4. Caps.** `MAX_CLIPBOARD_IMAGE_BYTES = 32 MiB` on the wire each way (a 3840 × 2160
  32 bpp DIB is 33,177,640 bytes, 31.6 MiB). The clipboard channel's reassembly cap
  follows the request in flight: `MAX_CLIPRDR_MESSAGE_LEN` (the text cap plus 12) when a
  text or nothing is awaited, the image cap plus 12 when an image is, so a text answer
  past 1 MiB is still dropped unread and `tests/cliprdr_allocs.rs` keeps its guarantees.
  The handler says which cap it expects; the session sets it on the `Reassembly` before
  each push (a new `Reassembly::set_cap`, which never lowers the cap below the length an
  open chain announced). A DIB's pixels, `width × height × 4`, are held to the cap
  before anything is allocated for them.
- **D5. Types and privacy.** `ClipboardImage` is `#[non_exhaustive] enum { Png(ClipboardBytes),
  Rgba { width: u32, height: u32, pixels: ClipboardBytes } }`, whose `Debug` prints the
  kind, the dimensions and the byte length only. `ClipboardEvent` gains
  `RemoteImage(ClipboardImage)`; `NotCopied` gains `Unsupported` (a DIB this client
  cannot decode); `TooLarge` keeps its `bytes`. `ClipboardBytes` becomes public (its
  `Debug` already prints its length only). Nothing logs a byte of an image: counts,
  dimensions, format ids and outcomes only. The echo rule for images is the text's, by
  the SHA-256 of the delivered PNG's bytes or of the delivered pixels; text and image
  deliveries share one `delivered` slot.
- **D6. The wasm.** `RdpController.share_clipboard_image(png: Uint8Array, width, height,
  rgba: Uint8Array)` queues the offer on the one input queue, as text does.
  `onClipboard` gets `{ kind: 'image', png: Uint8Array }` or `{ kind: 'image', width,
  height, rgba: Uint8ClampedArray }`, fresh copies and never views of wasm memory;
  `max_clipboard_image_bytes()` sits beside the text one; a DIB core cannot read is
  `{ kind: 'not-copied', reason: 'unsupported' }`. `clipboard_fields` lists the keys
  without the data, as it does for text.
- **D7. The page.** Receiving: a PNG becomes `new Blob([png], { type: 'image/png' })`,
  pixels become an `ImageData` drawn into an `OffscreenCanvas` and
  `convertToBlob({ type: 'image/png' })`; either is written as `new ClipboardItem({
  'image/png': blob })` through `remoteWrites`, generalised from text to content with a
  kind. Its promise route stays text only: an image arriving while a copy chord's
  promise waits rejects the promise and takes the activation or gesture route.
  Offering: the paste event's `clipboardData.items` entry of kind `file` with an
  `image/*` type is read as a Blob, decoded with `createImageBitmap` into an
  `OffscreenCanvas` for the RGBA and, if its type is not `image/png`, re-encoded as PNG
  the same way; `pasteHold` waits for the decode up to `PASTE_IMAGE_WAIT_MS`, 2,000 ms,
  instead of 250 ms, the keys still going after the offer. The page refuses before the
  wasm an image whose PNG or `width × height × 4` exceeds `max_clipboard_image_bytes()`.
  Status lines name dimensions and sizes only (`clipboard: image 1280×800 (312 KiB)
  copied here`). The overlay counts images apart from texts. Nothing of an image is
  stored or logged. *Amended 2026-11-06* (R2-11, docs/audit/2026-11-06-release-review/):
  that line was said as the image arrived, before any write, so an image held for a
  gesture or dropped was said copied here too; the page now names a remote image only
  by what became of it ("What the page shows").
- **D8. Direction and controls.** The direction applies to images as to text. The
  control-character mode does not apply: an image has no text.
- **D9. The live check** gains two checks, both read back as text through the clipboard
  as the others are ("Desk checks").
- **D10. Citations beside the code**: MS-RDPECLIP 2.2.3.1.1.1 and 2.2.3.1.2.1 (format
  names), 2.2.5.1 and 2.2.5.2 (request and response), 3.1.5.4.2 and 3.1.5.4.3 (answering
  a request); MS-WMF for the DIB (the sections in D2); the ED for `ClipboardItem` (7.2),
  `write()` (7.3.3), the mandatory data types (6.4) and transcoding (10.3); HTML 6.4
  (transient activation), 4.12.5.3 (`OffscreenCanvas`), 8.11.2 (`ImageBitmap`) and
  6.11.3.2 (`DataTransferItem`); PNG 5.2 (the signature) and 11.2.1 (IHDR). For `PNG` as
  a name, a comment saying it has no specification.

### Two choices this text adds

- **A1. Local text wins a paste.** D3 is about server lists. For the page's paste event
  this text takes the other side: a paste whose `clipboardData` holds non-empty
  `text/plain` offers the text, as today, and only a paste without text offers an image.
  Office and LibreOffice put a picture of copied text beside the text (inferred), so an
  image-first paste would turn every copied paragraph into a picture in the session; a
  copied picture from a browser or a screenshot tool carries no `text/plain` (inferred,
  checked at the desk). The asymmetry with D3 is an open question.
- **A2. Automatic mode reads no images in this step.** D7 asks for `read()` of
  `image/png` in Chrome's automatic mode "if cheap". It is not: Chrome transcodes an
  image it writes (the ED 10.3 allows it), so the page's own write of a remote PNG comes
  back through `clipboardchange` as different bytes, which the echo digest cannot match,
  and it would be offered back to the remote, replacing the richer remote clipboard
  with a re-encoded copy. Automatic mode still *writes* remote images with no gesture,
  as it writes text, and its read still finds no text in an image and offers nothing.

## The protocol as used

Every step of the text design's sequence holds. What images add:

1. **Login.** Nothing new on the wire: `cliprdr` is named as before. Images change no
   capability bit (`CB_USE_LONG_FORMAT_NAMES` alone, as before).
2. **Remote to local.** When a server list offers an image format (`D2`'s order), the
   direction lets data come here, the channel is answered and there is copy intent (the
   text design's conditions, unchanged), core sends a Format Data Request (2.2.5.1) for
   the id *the server listed* for the chosen entry (`0xD011` from GNOME Remote Desktop, whatever id a
   Windows application registered for `PNG`, or 17 or 8), and delivers the response
   (2.2.5.2) as `RemoteImage`.
3. **Local to remote.** When the page offers an image and the direction lets it go,
   core sends a Format List of three entries, below. GNOME Remote Desktop asks at once for `0xD011`
   (it maps the name to `image/png`, `:1158-1162`) and, when an application in the
   session asks Mutter for `image/bmp`, for `CF_DIB` (`:1200-1201`). Core answers from
   the PNG for either of our two named ids and builds the DIB on request from the
   pixels (3.1.5.4.2, 3.1.5.4.3). A request for 13, or for anything else, is FAIL.

### The bytes this client sends

| When | Message | Bytes (CLIPRDR_HEADER first) |
|---|---|---|
| An image offer, long names (2.2.3.1.2.1) | Format List `[0xD011 "image/png", 0xD020 "PNG", 8 ""]` | `02 00 00 00 2a 00 00 00` `11 d0 00 00` `69 00 6d 00 61 00 67 00 65 00 2f 00 70 00 6e 00 67 00 00 00` `20 d0 00 00` `50 00 4e 00 47 00 00 00` `08 00 00 00 00 00` |
| An image offer, short names (2.2.3.1.1.1) | the same three | `02 00 00 00 6c 00 00 00`, then each id and its 32-byte name block, the name in UTF-16LE padded with zeros |
| GNOME Remote Desktop lists `0xD011 "image/png"` | Format Data Request | `04 00 00 00 04 00 00 00 11 d0 00 00` |
| A list with CF_DIBV5 and no PNG | Format Data Request | `04 00 00 00 04 00 00 00 11 00 00 00` |
| A list with CF_DIB alone | Format Data Request | `04 00 00 00 04 00 00 00 08 00 00 00` |
| GNOME Remote Desktop asks for `0xD011` or `0xD020` | Format Data Response OK | `05 00 01 00` dataLen, then the PNG as the page gave it |
| GNOME Remote Desktop asks for 8 | Format Data Response OK | `05 00 01 00` dataLen, then a BitmapInfoHeader and the bits |

**Our ids** (a choice): `0xD011` for `image/png`, the id GNOME Remote Desktop uses for the same name,
which makes a dump read the same both ways, and `0xD020` for `PNG`. A named format's id
is the sender's own (MS-RDPECLIP 1.3.1.2 has registered formats identified by name; GNOME Remote Desktop
requests by the id we listed, `:678`), so these collide with nothing; both are in Win32's
range for registered formats, `0xC000` to `0xFFFF` (inferred from `RegisterClipboardFormat`,
which MS-RDPECLIP does not define).

**The DIB we build** for a `w × h` image: BitmapInfoHeader `biSize` 40, `biWidth` w,
`biHeight` h (positive: bottom-up), `biPlanes` 1, `biBitCount` 32, `biCompression`
BI_RGB (0), `biSizeImage` `w × h × 4`, both resolutions 0, `biClrUsed` and
`biClrImportant` 0; then the rows, bottom row first, each pixel `B G R 00`. MS-WMF
2.1.1.3 has the fourth byte of a 32 bpp BI_RGB pixel unused; it is written 0, as GDI's
`GetDIBits` leaves it (inferred). Rows of 32 bpp need no padding. A 2 × 2 image is
`28 00 00 00 02 00 00 00 02 00 00 00 01 00 20 00 00 00 00 00 10 00 00 00` then eight
zero bytes for the two resolutions, eight for the two colour counts, and 16 bytes of
pixels.

### Reading a server list

The parse stays one pass of the one entry walker (the text design's "`protocol/cliprdr`")
and keeps nothing it did not keep before but what the rules read. `ReceivedList` gains:

- `png: Option<u32>`: the id of the first entry whose name is `image/png` or `PNG`,
  compared ASCII-case-insensitively (Win32's registered names are case-insensitive,
  inferred), at any position in the list, not only in the first 16. The comparison is
  of the raw UTF-16LE (or, for short names, the 32-byte block) against the two encoded
  constants, so no name past the 16th is decoded or kept.
- `dibv5: bool` and `dib: bool`: an entry with id 17 or 8.

`has_unicode_text` and `first` stay. The allocation guarantee holds: a list at the cap
costs what it costs now.

### Reading a DIB

A new crate-private `protocol/cliprdr/dib.rs`, the one reader and writer of a DIB in the
tree, pure, no allocation before every bound is checked:

- `biSize` 40, 108 or 124; anything else (12, BitmapCoreHeader, 2.2.2.2; the
  undocumented 52 and 56) is `Unsupported`.
- `biPlanes` 1; `biWidth` > 0; `biHeight` ≠ 0 and not `i32::MIN`; `biBitCount` 24 or
  32; `biCompression` BI_RGB, or BI_BITFIELDS with 32 bpp. Every other combination,
  BI_RLE8, BI_RLE4, BI_JPEG and BI_PNG included, is `Unsupported`.
- Masks: in the header for V4 and V5 (red, green, blue, alpha); after a 40-byte header
  with BI_BITFIELDS, three DWORDs (MS-WMF 2.2.2.9's `Colors`), and a fourth taken as
  alpha when the data has room for it before the bits and it is one whole byte none of
  the three uses (narrowed 2026-10-23, audit BUG-005: "room" alone read a padded
  buffer's first pixel as the mask). Each mask must be one whole byte
  (`0xFF` shifted by 0, 8, 16 or 24); any other is `Unsupported`. The residual: a
  padded three-mask DIB whose first pixel is `0xFF000000` under the usual masks still
  reads as four; reading exactly three (MS-WMF's layout) would instead misread a
  producer that writes the fourth after a 40-byte header. Which producer to serve is
  the maintainer's call, open with question 2 below.
- A colour table of `biClrUsed` entries of 4 bytes, legal but meaningless at 24 and 32
  bpp, is skipped, its length bounded by the data.
- The stride is `((w × bpp + 31) / 32) × 4`, computed in `u64` with checked arithmetic;
  `stride × |h|` must fit in the data after the header, masks and table, or the answer
  is `Unsupported`; `w × |h| × 4` must be within `MAX_CLIPBOARD_IMAGE_BYTES`, or it is
  `TooLarge` with that size. Only then is the RGBA buffer allocated, once, at its size.
- Out: RGBA, top row first. Alpha: from the alpha mask where there is one; 255 for
  BI_RGB and for masks without alpha; and 255 throughout when every alpha byte in the
  image is 0, since applications write 0 there for an opaque image (inferred; the
  choice is an open question).
- Trap, not handled until seen: some writers put BI_BITFIELDS masks after a V5 header as
  well as in it, which moves the bits 12 bytes. Core reads the bits where MS-WMF puts
  them; a desk check against a Windows server says whether this matters.

## Core

### Public API

- `LoginOptions::clipboard_images: bool` (D1).
- `ClipboardImage` (D5) and `ClipboardEvent::RemoteImage`; `NotCopied::Unsupported`;
  `ClipboardBytes` public, with `as_slice`, `len`, `into_vec` and `From<Vec<u8>>`.
- `ClipboardImageOffer::new(png: Vec<u8>, width: u32, height: u32, rgba: Vec<u8>)`,
  `Option<Self>`: `None` when `rgba.len() != width × height × 4` or a side is 0, so a
  malformed offer is never built. Its `Debug` prints the dimensions and two lengths.
- `RdpSession::share_clipboard_image(ClipboardImageOffer) -> Result<ClipboardOffer,
  RdpError>`, beside `share_clipboard_text`. `ClipboardOffer` gains nothing: `NotShared`
  when the direction does not let data go to the remote *or* the login did not ask for
  images; `NoChannel`, `NotReady`, `AlreadyThere` as for text; `TooLarge { bytes }` when
  the PNG or the DIB it would build (`40 + w × h × 4`) is past the cap, `bytes` the
  larger.
- `MAX_CLIPBOARD_IMAGE_BYTES` and `MAX_CLIPRDR_IMAGE_MESSAGE_LEN`
  (`MAX_CLIPBOARD_IMAGE_BYTES + 8 + 4`, product note <1> as for text).

### The handler

What changes in `CliprdrHandler`, every other rule of the text design's "The handler"
standing:

- **Construction** takes `images: bool`. With `false` the handler behaves exactly as it
  does today, byte for byte, which a test pins against the text design's fixtures.
- **On a server Format List**, the conditions and their order (direction, answer,
  intent) are the text's. Then, with images on: an image entry fetches by D2's order;
  else 13 fetches text; else `NotCopied::NoText`. With images off, as today.
- **The fetch remembers its kind**, text or image, and so does every request abandoned
  and still owed its answer: the owed count becomes a queue of kinds, in order, since
  2.2.5.2 has no request id and the answers come in order.
- **The cap it expects** (`expected_cap()`) is the image message cap when the request
  in flight or any owed answer is an image's, else `MAX_CLIPRDR_MESSAGE_LEN`. The
  session calls `reassembly.set_cap(handler.expected_cap())` before each push, so a
  text-only state drops a 2 MiB chain at its FIRST as today.
- **On a Format Data Response** for an image request: OK with data past
  `MAX_CLIPBOARD_IMAGE_BYTES` is `TooLarge { bytes: dataLen }`; a PNG request's data is
  `RemoteImage(Png)` with the message's own buffer (the 8 header bytes drained, no
  copy); a DIB request's data is decoded (`dib.rs`) into `RemoteImage(Rgba)`, or
  `Unsupported`, or `TooLarge`. Empty data is `NotCopied::Failed` (inferred: GNOME Remote Desktop sends
  FAIL for an empty selection, as for text). FAIL, a short response, a lost or dropped
  chain and the timeout end it as for text.
- **Delivered** keeps one digest and its kind: SHA-256 of the PNG's bytes, or of `w`,
  `h` (each `u32` LE) and the pixels. A text delivery replaces an image's and the
  reverse. "Moved on" and `ECHO_WINDOW` are the text's.
- **The offer** is text or image, never both. An image offer is `AlreadyThere` when the
  digest of its PNG matches a delivered PNG's, or that of its `w`, `h` and pixels a
  delivered RGBA's, under the text's conditions. Otherwise the three-entry list goes
  and the offer is kept: the PNG and the pixels, not the DIB.
- **On a Format Data Request**: `0xD011` or `0xD020` with an image offer, the PNG; 8 with
  an image offer, the DIB built then (`dib::encode`), its size checked at offer time;
  13 with an image offer, or any image id with a text offer, FAIL.
- **Direction**: as for text, for both kinds. **Controls**: never applied to an image.

### Channel plumbing

`Reassembly::set_cap(cap)` sets the cap for the next FIRST. While a chain is open it
never lowers the cap below that chain's announced total (the chain was admitted under
the cap in force at its FIRST, and the buffer is already that size). The property
`the_buffer_never_grows_past_the_cap` gains a version that changes the cap between
pushes and asserts the buffer never exceeds the larger of the cap at the FIRST and the
cap now.

### Logging

One `debug` line per list names the image formats it found (ids and the two name
matches, never other names past the first 16), the one chosen, and the fetch; one per
delivery names the kind, dimensions and bytes; refusals name the field (`biBitCount 16`,
`biCompression 1`), never the data. A PNG delivered is `[cliprdr] image/png of
<n> bytes delivered`; pixels `[cliprdr] DIB <w>x<h> (<n> bytes) delivered`. The
transport's trace dumps already print no cliprdr payload (the text design's "The
transport's trace dumps").

## Browser

### wasm

- `login.rs` sets `clipboard_images: options.clipboard.is_some()`; a test pins it, a
  redirected login's included.
- `InputEvent::ClipboardImage { offer: ClipboardImageOffer }`, queued by
  `share_clipboard_image`, whose `Debug` prints sizes only. A `rgba` whose length is not
  `width × height × 4` builds no offer and is reported as `{ kind: 'offer', outcome:
  'empty', bytes: 0 }` (the method does not throw: CLAUDE.md keeps throwing to three
  methods).
- `ClipboardReport::Image(ClipboardImage)`; `clipboard_fields` gives `kind: 'image'`,
  `format: 'png' | 'rgba'`, `bytes`, and for RGBA `width` and `height`; `NotCopied`'s
  `'unsupported'`. `deliver_clipboard` sets `png` as `Uint8Array::from(slice)` or `rgba`
  as a new `Uint8ClampedArray` copied from the slice: JS-heap copies, so the page never
  holds a view that a later wasm call could detach (CLAUDE.md's `ImageData` rule).
- `max_clipboard_image_bytes()` returns core's constant.
- Offers of images report `{ kind: 'offer', outcome, bytes, image: true }`, so the page
  counts them apart.

### The page

#### From this computer to the remote: the paste event

- `pasteArrived(e)`: non-empty `text/plain` takes the text route (A1). Otherwise the
  first `e.clipboardData.items` entry with `kind === 'file'` and a `type` starting
  `image/` is taken with `getAsFile()` (HTML 6.11.3.2), and `pasteKeys.pasteImage(blob)`
  is called; with neither, the keys go as today.
- `pasteHold` gains `pasteImage(promise)`: the hold's timer is replaced by one of
  `PASTE_IMAGE_WAIT_MS` (2,000 ms) from the paste event; the decode resolves to
  `{ png, width, height, rgba }` or a refusal; on time, a refusal says why and lets the
  keys go or keeps V back as for an over-cap text; a decode after the wait is dropped
  and the keys have gone already. The cost is typing held up to 2 s behind a large
  image's decode; the alternative, the remote pasting its old clipboard, is worse.
- `decodePastedImage(blob, max)` (a pure helper taking `createImageBitmap` and
  `OffscreenCanvas` injected, so node tests it): refuse at once when `blob.size > max`;
  `createImageBitmap(blob, { premultiplyAlpha: 'none', colorSpaceConversion: 'none' })`
  so the pixels are the file's; refuse when `width × height × 4 > max` before any pixel
  is read; draw into an `OffscreenCanvas` (HTML 4.12.5.3), `getImageData` for the RGBA
  (4.12.5.1.16); the PNG is the blob's bytes when its type is `image/png`, else
  `convertToBlob({ type: 'image/png' })` (4.12.5.5). Then `share_clipboard_image`, ahead
  of the held keys.
- The ED 6.4.1 makes `image/png` mandatory for paste events where the OS clipboard has
  a native image, so a macOS screenshot (`public.png`) or Chrome's "Copy image" arrive
  as PNG and are not re-encoded (inferred; the desk checks it).

#### From the remote to this computer: writes

- `remoteWrites` takes content `{ kind: 'text', text }` or `{ kind: 'image', png }` or
  `{ kind: 'image', width, height, rgba }`; its actions carry it. Its rules hold for both
  kinds; the one difference is the copy chord's promise, which is `text/plain` and is
  rejected by an image (D7), which then goes by activation if the window still has it
  (the copy chord's keydown gave it; HTML 6.4), else is held for the next gesture.
- `writeClipboardImage(c, view, id, content)` builds the Blob *promise* (`Promise.resolve`
  of the PNG Blob, or `convertToBlob` of an `OffscreenCanvas` holding the `ImageData`)
  and calls `write([new ClipboardItem({ 'image/png': promise })])` at once, in the same
  task, so the window's activation is read when `write()` is called (the text design's
  reading of WebKit and Chromium) and not after the encode. Same activation and
  automatic-mode conditions as `writeClipboardText`. A browser without `ClipboardItem`
  makes no image write (`unmade`), and the status line says the browser cannot take
  images.
- Chrome transcodes the PNG it writes (ED 10.3 allows it; inferred for Chrome), so
  what lands locally is a re-encoding of the remote's pixels without its ancillary
  chunks; Safari's behaviour is read at the desk.

#### What the page shows

- `clipboardEventText` gains: `clipboard: image <w>×<h> (<size>) copied here` for RGBA,
  `clipboard: image (<size>) copied here` for a PNG (core does not read a PNG's size;
  see the open questions); `clipboard: the remote copied an image this client cannot
  read; not copied here`; over the cap, `clipboard: the remote copied <size>, over the
  32 MiB limit; not copied here`; a pasted image over the cap, `clipboard: image
  <w>×<h> (<size>) is over the 32 MiB limit; not pasted`; a decode that failed,
  `clipboard: the pasted image could not be read; not pasted`. Sizes go through
  `formatBytes`.
- *Amended 2026-11-06* (R2-11, docs/audit/2026-11-06-release-review/): the two
  copied-here lines above were said as the image arrived, before `remoteWrites` decided
  anything. `clipboardEventText` now names no arriving image; `remoteImageText`
  (`input.mjs`) words it by what became of it, from `remoteWrites`' own decision:
  `clipboard: image <w>×<h> (<size>) copied here` once its write landed, and while it is
  held for a gesture, the window having had no activation when it came, `clipboard:
  image <w>×<h> (<size>) waits for a key or a click in the session to be copied here`,
  both said as news, ringing no dot; nothing as it arrives, nothing when it is dropped,
  as for a text, and a write refused or never made keeps its own line. Every image the
  wasm reports carries its dimensions, a PNG's included, so the PNG line without them is
  gone. The bar and the session's activity show each line through `barWords`, without
  the `clipboard: ` prefix and with a capital (R4-09).
- The overlay's clipboard group counts images in and out, and their bytes, apart from
  texts.
- Nothing about an image is stored: `remo.connections` keeps no new key, since images
  follow the clipboard switch (D1).

## Security

Everything in the text design's "Security" holds; images add:

- **What a server can now put here.** Under the same copy-intent rule, a hostile server
  can write any image up to 32 MiB to the local clipboard. A PNG passes from the server
  to the browser untouched by core; the browser decodes it to write it (Chrome
  transcodes), and every application that pastes it decodes it again. Image decoders
  are an attack surface; this client adds no decoder of its own for PNG and offers the
  browser's own sanitising write as the only route. A DIB is decoded by core, with every
  bound checked before allocation, and fuzzed (below).
- **A small PNG can decode large.** A 32 MiB cap bounds the bytes, not the pixels: a
  PNG of a few hundred kilobytes can declare 20,000 × 20,000 pixels, which the
  browser's decoder would expand to 1.6 GB while writing it, which could kill the tab
  and the session. Reading IHDR's width and height in core (PNG 11.2.1) and holding
  `w × h × 4` to the cap closes it; this is the first open question, and task 09 does it
  unless the maintainer says no.
- **Images carry metadata.** A PNG's ancillary chunks (`tEXt`, `iTXt`, `eXIf`, possibly
  a location) pass through each way as they are: from the remote into the browser
  (where Chrome's transcoding drops them, inferred), and from a local PNG paste to the
  remote, where the page sends the blob's bytes unchanged. The image is what the user
  pasted, its metadata with it; re-encoding every pasted PNG would strip it at the cost
  of time and fidelity, and is not done.
- **Memory.** wasm memory grows and never shrinks: one image at the cap through the
  channel holds its reassembled message (32 MiB) and, for a DIB, its pixels (32 MiB);
  an image offer holds its PNG and its pixels. A session that moved a 4K image each way
  keeps about 128 MiB of linear memory. `cliprdr_allocs.rs` holds the receiving side
  to about 1.05 times the cap for a PNG and 2.05 times for a DIB (targets for task 09 to
  measure, not measurements).
- **Privacy rules unchanged**: no byte of an image in any log, overlay, status line or
  store; `ClipboardImage`, `ClipboardImageOffer`, `ClipboardBytes` and the wasm's
  report print sizes only; the page's clipboard functions hold no `console.*`
  (`clipboardGuard`).
- **Control characters**: not applicable; an image cannot carry a bracketed-paste
  escape to a terminal.

## Tests

Test-first throughout; a builder's test uses literal bytes.

**Core** (task 09):
- `pdu.rs`: the offer list's bytes above, long and short; 4.1.5's dump (`0xC004
  "Native"`, 3, 8, 17) reads `dib` and `dibv5`; GNOME Remote Desktop's `0xD011 "image/png"` list; a `PNG`
  name at entry 17 of a long list is found; `Png` and `IMAGE/PNG` match, `image/pngx`
  does not; the short-name form of each; the allocation property unchanged.
- `dib.rs`: decode 24 bpp with an odd width (padding), 32 bpp BI_RGB bottom-up and
  top-down, BI_BITFIELDS with three and four masks, V4 and V5 with an alpha mask, an
  all-zero alpha made opaque, a colour table skipped; each refusal named in "Reading a
  DIB" as `Unsupported` or `TooLarge`; `encode` of a 2 × 2 image is the bytes above;
  properties: decode of arbitrary bytes never panics and allocates at most
  `MAX_CLIPBOARD_IMAGE_BYTES`; `decode(encode(w, h, rgba))` is `rgba` with alpha 255.
- `handler.rs`: the preference order (PNG over DIBV5 over DIB over 13); an image list
  fetches the image only; images off behaves as today on the text design's whole list;
  the expected cap follows the request in flight and every owed kind; an image answer
  past the cap; an owed text answer settled before an image request's; the echo rule
  for both kinds and the shared slot; requests for each of our ids against each offer
  kind; direction; controls never touch an image.
- `channel.rs`: `set_cap` never lowers below an open chain; the property with a moving
  cap.
- `tests/cliprdr_allocs.rs`: a PNG and a DIB response at the image cap through
  `recv_event`, to the targets above; a text answer past the text cap dropped unread
  while no image is awaited.
- `tests/core_channels_cliprdr.rs`: a remote image copy and a local image offer end to
  end over the scripted server; a session test at `trace` whose image bytes hold every
  form of `testing::marker_forms` finds none in the log, after showing the capture is
  live.

**wasm** (task 10): `clipboard_fields` for each image report (no data key, `format`,
dimensions); `outgoing` routes `RemoteImage`; `share_clipboard_image` queues one event
whose `Debug` holds none of the marker's bytes, and a bad length reports `empty`;
`login.rs` sets `clipboard_images` for the first login and a redirected one;
`max_clipboard_image_bytes()` is core's; a `wasm-bindgen-test` in a browser that
`png.buffer` and `rgba.buffer` are not `wasm.memory.buffer`.

**Page** (task 10, `make test_js`): `pasteHold.pasteImage` with fake timers (keys wait,
a decode inside 2,000 ms offers first, a late decode is dropped, an over-cap image keeps
V back); `decodePastedImage` with fakes (size refusals before pixels are read, PNG passed
through, another type re-encoded); `remoteWrites` with image content (promise rejected,
activation route, held for a gesture, dropped by `offered()` and `away()`);
`clipboardEventText`'s new lines; the tally's image counts; `store.test.mjs` finds no new
stored key; `clipboardGuard` covers the new functions; `wiringGuard` lists
`writeClipboardImage` and the paste route's image branch.

**Fuzz**: `dib.rs`'s no-panic property stands in for now. The `cliprdr` target drives
the handler through `recv_event`; turning `clipboard_images` on from a byte of its input,
and a DIB seed, touch `fuzz/`, which no task here owns, and are named under "Not in this
step".

## Desk checks

**Automated, headless on testhost** (task 11, `make live_clipboard`), driven from the test
account's terminal as checks 1 to 10 are. The harness drives `RdpSession` itself and
sets `clipboard_images`. The fixture is
`/usr/share/icons/hicolor/48x48/apps/fedora-logo-icon.png` (48 × 48 RGBA, owned by
`fedora-logos`, so present on the server and readable by the harness, which runs on the
same host):

- **Remote to local**: type `wl-copy --type image/png < <fixture>` and Enter; expect
  `RemoteImage(Png)` whose SHA-256 is the file's.
- **Local to remote**: offer the fixture's bytes with its pixels (decoded in the test
  with a dev-dependency, or a pixel buffer of the right size: GNOME Remote Desktop asks for the PNG, not
  the DIB); then type `wl-paste --list-types | wl-copy` and read back text that holds
  `image/png`, then `wl-paste --type image/png | sha256sum | wl-copy` and read back
  the file's digest.

As built (task 11): the harness's `login_options` sets `clipboard_images` whenever the
run shares the clipboard, at every login of the run, redirected ones included. The two
checks run after check 8, in its terminal, 13 before 12, so the image delivered is never
the one last offered. 13 offers the fixture's PNG with zero pixels of its IHDR's size and
reads both answers back in one copy, `(wl-paste --list-types; wl-paste --type image/png
| sha256sum) | wl-copy`, since a first copy of the types alone would replace the image
on the remote clipboard before its digest was read. 12 compares the delivered PNG with
the fixture byte for byte and its IHDR's size with the fixture's. The digest is
`sha256sum`'s on the host, so the crate takes no hash dependency.

**Run of 2026-10-18**, testhost, Fedora 45, GNOME Remote Desktop 51.0-1.fc45,
Mutter 51.1-1.fc45, wl-clipboard 2.3.0-2.fc45, the build of task 11 with task 10 in it,
157 s, `test result: ok`. Every check's line, verbatim:

```
check 1 greeter, offer: passed: Sent
check 1 greeter, copied back: passed: Some(RemoteText(ClipboardText(28 bytes)))
check 2 the user's session is ready again: passed: 2 inits and 2 empty Format Lists in the run; on the new connection 1 init(s), 1 empty Format List(s), 0 offer(s) sent and 0 request(s) from GNOME Remote Desktop
check 3 5 kB through Text Editor: passed: Some(RemoteText(ClipboardText(5008 bytes)))
check 3 100 kB through Text Editor: passed: Some(RemoteText(ClipboardText(100008 bytes)))
check 5 the received text offered back: passed: AlreadyThere
check 4 an offer one character past the cap: passed: TooLarge { bytes: 1048578 }, 1048578 bytes against the 1048576-byte cap
check 4 a 1.6 MB copy: passed: Some(NotCopied(TooLarge { bytes: 1632650 })), one warning: true
check 4 the copy after it: passed: Some(RemoteText(ClipboardText(31 bytes)))
check 6 to the remote only: passed: None
check 6 to this computer only: passed: NotShared
check 11 keep: passed: equal
check 11 strip-bidi: passed: equal
check 11 strip: passed: equal
check 8 a copy with no key in the last 2 s: passed: a server Format List came: true; delivered: None
check 13 an image offered: passed: Sent
check 13 the session lists image/png: passed: the session's types: image/png, image/bmp
check 13 the session's image/png is the fixture: passed: the fixture's SHA-256 read back: true
check 12 an image from the remote: passed: Some(RemoteImage(Png(48x48, 1704 bytes))), the fixture is 48x48, 1704 bytes
check 7 after a reconnect: passed: before the first press: 1 server list(s) and [] delivered; pasted back: Some(RemoteText(ClipboardText(31 bytes)))
check the test account logged out: passed: no session left
check 9 GNOME Remote Desktop's journal: passed: no [RDP.CLIPRDR] line, no CheckEventHandle failure
check 10 no marker in the log: passed: 248 [cliprdr] lines and 12148 [TPKT] dumps captured; no marker in any record
```

What it measured: our three-entry list (`image/png`, `PNG`, CF_DIB) reaches the
session as `image/png` and `image/bmp`, `PNG` ignored, as "What GNOME Remote Desktop does" read in the
source; GNOME Remote Desktop fetched `image/png` by our id and handed Mutter our bytes unchanged; and a
`wl-copy --type image/png` in the session reached core as one PNG, passed through
unchanged (the inference under "What GNOME Remote Desktop does" about a GNOME application's
`image/png`, measured for `wl-copy`, not for GNOME Screenshot). Check 10's needles are
the text markers only: no form of the fixture's bytes is searched for in the log, as
the fixture is a public file and core's dumps of `cliprdr` print no user data.

**On a Mac, through the browser** (by hand, after task 10; `docs/test-server.md`'s
loop): in Chrome, Safari and Firefox, each in one window and in Use all screens:
- a GNOME screenshot (Print Screen, copy) in the session, then Cmd+V into Preview's
  "New from Clipboard": the picture arrives, the status line names its size;
- the same with Ctrl+C in GIMP on a selection (a list with `image/png` and perhaps
  `image/bmp`: which GNOME Remote Desktop lists, and which core fetched, read from the `debug` log);
- Ctrl+Shift+Cmd+4 on a Mac, then Cmd+V into GIMP's "Paste as New Image" in the
  session; and Chrome's "Copy image" on a JPEG in a web page, likewise;
- text copied from LibreOffice Writer in the session: does GNOME Remote Desktop's list carry an image
  beside the text, and does D3 then fetch a picture of the paragraph? (the open
  question below);
- a 3840 × 2160 screenshot each way (near the cap), timing the paste's hold;
- automatic mode in Chrome: a remote image written with no gesture; a local image copy
  not offered (A2).

## Not in this step

- Files (`FileGroupDescriptorW`, File Contents, GNOME Remote Desktop's FUSE mount): browsers cannot put
  files on the local clipboard.
- HTML (`"HTML Format"`, GNOME Remote Desktop's `0xD010`), in either direction.
- Other image formats: JPEG, GIF, TIFF, CF_BITMAP, metafiles; DIBs of 1, 4, 8 or 16 bpp
  and compressed DIBs.
- Automatic mode reading local images (A2).
- The `cliprdr` fuzz target with `clipboard_images` on, and a DIB seed for `fuzz/seeds/`
  and `make fuzz_seed`.
- Offering `CF_DIBV5` with alpha (an open question).
- A Windows server; Edge; Linux and Windows desktops at the desk.

## Build plan

The text design's parallel-agent rules apply: one worktree each, disjoint files, no
`git stash`, signed commits, `make check` before done.

- **Task 09, `remo-core` only.** `protocol/cliprdr/{mod,pdu,handler}.rs`, a new
  `protocol/cliprdr/dib.rs`, `client/{mod,channel,options}.rs`, the crate's tests
  (`tests/cliprdr_allocs.rs`, `tests/core_channels_cliprdr.rs`) and `lib.rs`'s
  re-exports. Order: `Reassembly::set_cap`; the list's image fields; `dib.rs` with its
  properties; the handler; the session method and the login option. `remo-core`'s
  public API grows.
- **Task 10, `remo-wasm` and `static/`**, after 09 merges. `remo-wasm/src/`
  (`events.rs`, `deliver.rs`, `input.rs`, `login.rs`, `lib.rs`, the session loop) and its
  tests; `static/input.mjs`, `static/index.html`, `static/store.mjs` (the tally) and
  their `*.test.mjs`. The desk check of the page through `docs/test-server.md`'s loop
  before it is done.
- **Task 11, the live check and the docs**, after 09 merges.
  `remo-live/tests/live_clipboard.rs` (the two checks; then in the removed client's
  crate), `docs/test-server.md` (the fixture and what the checks need), `CLAUDE.md` (the
  clipboard paragraphs: images in the browser, `clipboard_images`, the image cap,
  `ClipboardImage` among the types that cannot print content) and the text design's "Not
  in this step" list (images move out, pointing here).

## Open questions

For the maintainer; the build goes ahead on the answer written after each.

1. **Read a PNG's IHDR in core?** It bounds the decoded size of a remote PNG (the
   decompression risk in "Security") and gives the status line its dimensions, at the
   cost of a small parser (signature and IHDR only, with its proptest). `ClipboardImage::Png`
   would carry `width` and `height`, an amendment of D5. Built (task 09); check 12 of
   the live run read 48 × 48 from the fixture's IHDR.
2. **The DIB's alpha.** Offered: the fourth byte 0 per MS-WMF, alpha lost. Received: an
   all-zero alpha taken as opaque. Alternatives: offer `CF_DIBV5` with an alpha mask as
   a fourth entry; write `FF` as the fourth byte. Built as written; `CF_DIBV5` with
   alpha is offered since 2026-10-25 (DEC-046). The received side's all-zero alpha was
   checked at the test desk on 2026-11-02: a 32 bpp BMP with a V5 header, an
   alpha mask and every alpha byte 0, put on the session's clipboard alone with
   `wl-copy --type image/bmp`, came as CF_DIB and was pasted on a Mac opaque.
3. **JPEG passthrough.** GNOME Remote Desktop lists `image/jpeg` for an application that copies JPEG;
   core could fetch it and the page decode and re-encode it as PNG. Not built.
4. **Automatic mode** reading local images (A2), which needs an echo rule that survives
   Chrome's transcoding (a pixel digest computed by the page). Not built.
5. **D3 against copied text that carries a picture** (A1's reason, in the other
   direction): if LibreOffice or Office in a session lists an image beside copied text,
   D3 fetches a picture of the paragraph. The desk check says whether GNOME Remote Desktop's lists do;
   if they do, text first when both are listed may be the better rule. Built as D3.
   Answered 2026-10-25 at the test desk (Chrome on a Mac): text copied in
   LibreOffice Writer on the remote desktop arrives here as text, so D3 stands.
