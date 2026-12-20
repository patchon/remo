# Clipboard images: more formats, and transparency both ways

Asked for by the maintainer 2026-10-25 (more image formats and transparency), as the next step after
`docs/design/2026-10-17-clipboard-images.md`, whose "Not in this step" this takes from.
DEC-046.

## What bounds it

- A browser writes `image/png` to the clipboard and nothing else (Clipboard API, the
  mandatory data types; Chrome, Firefox and Safari alike), so an image that arrives in
  another format is transcoded to PNG in the page before it can be put on this
  computer's clipboard. Browsers decode JPEG, GIF (its first frame) and BMP with
  `createImageBitmap`; none decodes TIFF.
- GNOME Remote Desktop (`grd-clipboard-rdp.c`, read 2026-10-17): it advertises the session's `image/jpeg`
  as `0xD012 "image/jpeg"`, `image/gif` as `0xD013 "image/gif"`, `image/tiff` as
  `CF_TIFF`, and passes their bytes through as the application gave them; of our list
  it takes an entry *named* `image/png`, `image/jpeg` or `image/gif` whatever its id, and
  unnamed `CF_DIB`, and logs every other entry, `CF_DIBV5` among them, as unknown and
  ignores it. So with GNOME Remote Desktop, JPEG and GIF go both ways by their names, and transparency
  already goes both ways as PNG; `CF_DIBV5` is for a Windows server, which takes the
  bitmap with its alpha where `CF_DIB` has none.
- Windows applications register `PNG`, `JFIF` and `GIF` as names for the same bytes
  (as `PNG` already is in this client: inferred from public reports, unmeasured here).

## What a person sees

1. **Transparency out.** An image pasted here with transparent parts keeps them on a
   Windows remote whose application takes bitmaps alone, as it already does on GNOME Remote Desktop and on
   any application that takes PNG.
2. **JPEG and GIF in.** A JPEG or GIF copied on the remote desktop (an image viewer, a
   browser) lands on this computer's clipboard as it does today for a PNG: as PNG, since
   that is what a browser can write. A GIF's first frame.
3. **JPEG and GIF out.** A JPEG or GIF pasted here is offered to the remote as itself as
   well as PNG and bitmaps, so an image editor there gets the original bytes, no second
   compression, and a smaller transfer.
4. **Automatic mode reads local images** (Chrome): an image copied here reaches the
   remote without a paste, as text does.

Not taken, and said here: TIFF (no browser decodes it); GIF animation (a clipboard holds
a still image); 1, 4, 8 and 16 bpp and run-length DIBs (nothing modern writes them);
HTML with pictures, which is rich text and a design of its own.

## How

### 1. `CF_DIBV5` with alpha, offered

- `dib.rs` gains `build_dibv5`, beside `build_dib` and proven against `parse_dib`: a
  BitmapV5Header (MS-WMF 2.2.2.5, 124 bytes), 32 bpp, `BI_BITFIELDS`, masks
  `0x00FF0000` red, `0x0000FF00` green, `0x000000FF` blue, `0xFF000000` alpha,
  `bV5CSType` `LCS_sRGB`, rows bottom-up, each pixel `B G R A`, alpha not
  premultiplied, as the page's `createImageBitmap(…, { premultiplyAlpha: 'none' })`
  reads it. A round trip through `parse_dib` gives the pixels back; a property holds
  that for any size under the cap.
- `image_offer_formats` lists `image/png`, `PNG`, `CF_DIBV5`, `CF_DIB`, in that order;
  the handler serves `CF_DIBV5` from the offer's pixels as it serves `CF_DIB`, and the
  offer's size check counts the larger of the three. The constant's comment "Read,
  never offered" goes.
- In: `parse_dib` already takes a `CF_DIBV5`'s alpha mask; a test holds a V5 with alpha
  to its pixels, alpha kept.

### 2 and 3. JPEG and GIF, in and out

- `pdu.rs`: the names `image/jpeg` and `JFIF`, `image/gif` and `GIF`; the ids this
  client lists them under, GNOME Remote Desktop's own for the mime names (`0xD012`, `0xD013`, so a dump
  reads the same both ways) and `0xD021`, `0xD022` for the Windows names, beside
  `PNG_ID`'s `0xD020`. `ReceivedList` gains `jpeg` and `gif`, the id of the first entry
  by either name, as `png` is; `other` no longer counts them.
- The handler's preference for a list with images: PNG, then `CF_DIBV5`, then `CF_DIB`,
  then JPEG, then GIF: lossless and alpha-carrying first, and an application that
  copies an image lists the formats it has, so the first found is the best it offers.
- Two header readers beside `png.rs`, each reading the dimensions and nothing else, for
  the cap on `width × height × 4` and the frontend's words: `jpeg.rs` walks the marker
  segments (ITU-T T.81, B.1.1.2 and B.2.2) from SOI to the first SOF (SOF0 to SOF15 but
  DHT, JPG and DAC), reading the frame's height and width; `gif.rs` reads the header
  `GIF87a` or `GIF89a` and the logical screen descriptor, steps over the global colour
  table and every extension to the first image descriptor, and answers the union of the
  two, `max(screen width, left + width)` by `max(screen height, top + height)` (GIF89a
  specification, 17, 18 and 20), since a browser decodes a GIF at that union: a first
  frame placed past the logical screen is the picture's size. Measured on 2026-11-06 in
  headless Chrome 158 and Firefox 159: a 1x1 screen with a 300x200 frame at (50, 40)
  decoded at 350x240 in Chrome and 300x200 in Firefox, both within the union. Until
  then the reader took the screen alone, so a 347 KB GIF of a 1x1 screen and a
  16000x16000 frame was held to the cap as 4 bytes and the page decoded it at
  16000x16000 (R3-01 in `docs/audit/2026-11-06-release-review/`). A stream that reaches
  its trailer with no image is the screen's size, since the browser renders no frame;
  one malformed before an image or the trailer has no size, so the reader never bounds
  less than the browser decodes; a 0x0 screen with a frame, which browsers show at the
  frame's size, is taken. Untrusted bytes: no index without a check, nothing allocated,
  a property that any bytes neither panic nor allocate, and one that a GIF's size is
  never less than its first frame's right and bottom edges.
- `ClipboardImage` gains `Jpeg` and `Gif`, the bytes as the remote sent them with the
  dimensions read; the wasm hands them as `{ kind: 'image', format: 'jpeg' | 'gif',
  bytes, width, height }`, and the page's write transcodes them to PNG through the
  decoder `decodePastedImage` already uses, in the view's realm, before the one image
  write; a browser that cannot decode the bytes writes nothing and the status line says
  the image could not be read. Automatic mode writes them as it writes a PNG.
- Out: `decodePastedImage` keeps the pasted file's own bytes when its type is
  `image/jpeg` or `image/gif` (`original: { format, bytes }`), held to the cap as the
  file's size already is; `share_clipboard_image` takes them as a fifth and sixth
  argument, optional; `ClipboardImageOffer` carries them; the offer lists the original's
  two names first (its bytes are what the application that copied it had), then PNG's
  two, then the bitmaps, and the handler serves the original for its ids.

### 4. Automatic mode and the page's own writes

- Chrome's web custom clipboard formats (`ClipboardItem` keys starting `web `,
  `ClipboardItem.supports()` true for them, Chromium 104 and later): every
  `ClipboardItem` write the page makes, the copy chord's text and the image's, carries
  beside its data a `web application/x-remo` entry holding a nonce made for that
  write (`writeText` has no second format; its text is told by the digest). An
  automatic-mode read whose first item carries a nonce the page made is the page's own
  write and is not offered; another application's mark is no mark of ours, and the item
  is read for what else it holds. The text digest rule stays, for a browser without
  custom formats and as the second guard.
- With that, automatic mode reads an image item as it reads text: the `image/png` blob
  through `decodePastedImage`, then the offer; the A2 reason (Chrome re-encodes the PNG
  it writes, so the digest could not see the page's own write) no longer applies.

## Tests

- Core: `build_dibv5` round trips and its property; `jpeg_size` and `gif_size` on
  examples and properties (arbitrary bytes, the dimensions of a built header, a SOF past
  other segments, a truncated one, a GIF's first frame past its screen); the list parse
  with the new names and the `other` flag; the preference order; serving each format for
  its ids; a session test through `recv_event` for a JPEG delivered and one offered and
  requested.
- The wasm: `share_clipboard_image` with and without the original; the event's `format`.
- Page: a pasted JPEG offered with its original; a remote JPEG written as PNG through
  the fake decoder; automatic mode's nonce, in a run with `ClipboardItem.supports` true
  and one with it false; the clipboard privacy guards as before (no pixel or byte in a
  line).

## Desk checks (the maintainer, on GNOME Remote Desktop)

1. Paste a transparent PNG here into GIMP on the remote desktop: transparent, as before.
2. Copy a JPEG in the remote's image viewer, paste here: the picture arrives (as PNG).
   The same with a GIF.
3. Paste a JPEG here into GIMP on the remote desktop: the file's own bytes arrive (its
   size in GIMP's image properties matches the file).
4. With automatic mode, copy a screenshot here: it is on the remote clipboard without a
   paste; copy text on the remote desktop and back: no loop.
5. A Windows server, when one is at hand: a transparent image pasted into Paint keeps
   its transparency (the `CF_DIBV5` path), which GNOME Remote Desktop cannot show.

## Desk checks run (2026-10-25, the maintainer, Chrome on a Mac)

1 passes (a PNG pasted here arrives as PNG). 2 passes: a JPEG and a GIF copied on the
remote desktop arrive, as PNG, which is what Preview is handed. 4 passes: a screenshot
copied here is on the remote clipboard without a paste, text copied on either side
arrives, nothing loops.

3 failed as written: after a JPEG's picture was copied in Preview and pasted on the
remote desktop, `wl-paste --list-types` named `image/png` and `image/bmp` alone. The
check's premise was wrong, not the remote: Chrome hands a copied picture to the page's
paste event as one `image/png` item whatever a Mac's clipboard held (Chromium reads the
clipboard's bitmap and encodes a PNG for the data store), and a JPEG *file* copied in
Finder comes with a file-system entry and goes as a file (A1 of the files design). So no
path measured hands the page a JPEG or GIF to offer as itself, and section 3's "a pasted
JPEG or GIF goes out as itself" has no producer in Chrome. The names and the pass-through
stay in the code, offered only when the page has such an item, tested in the page's fake
DOM; whether to keep them for a browser that hands the original, or take them out, is the
maintainer's call (TODO). What would settle whether any browser hands one: a paste
listener logging `clipboardData.items[i].type` for a copied JPEG, in Safari and Firefox.

5 needs a Windows server.
