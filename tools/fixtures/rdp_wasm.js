/* @ts-self-types="./rdp_wasm.d.ts" */

/**
 * "Use all screens" (C): the page's handle on [`desk::Desk`], its windows
 * as core's display geometry (item 5 of
 * `docs/design/2026-09-25-browser-multi-monitor.md`, and item 6's window
 * mode, `docs/design/2026-09-28-use-all-screens-window.md`, where the tab
 * is an ordinary window rather than fullscreen).
 *
 * From JavaScript: `const desk = new Desk({ displays: [{ screen: { left,
 * top, width, height }, view: { ... }, ratio }, ...], primary, matchDensity
 * })`, one display per window in the order the page numbers its views, the
 * tab's first; then `connect({ ..., monitors: desk.monitors() })`, and
 * `desk.set_parts(parts)` from each `onResize`. In the window mode the page
 * calls `desk.view_measured(0, room)` whenever the tab's window has moved,
 * resized or changed inside, and, in item 7
 * (`docs/design/2026-09-29-use-all-screens-follow.md`), `desk.follow(0)`
 * once the window has stopped changing, handing a layout it answers to
 * `controller.request_monitor_layout`; `desk.view_scaled(0)` for its scaled
 * line and `desk.carry(i, width, height)` for where a resized store's old
 * picture goes. Views are numbered as the displays were. The page frees it
 * with `desk.free()` when the session's windows close; every method throws
 * after that, as `RdpController`'s do.
 *
 * Every number the page passes is read as it gave it and checked by
 * [`desk::Desk`], and every answer is a fresh object the page owns: the
 * keys are listed by [`desk::monitor_fields`] (`monitors` and `follow`),
 * [`desk::point_fields`], [`cursors::cursor_fields`] and [`desk::rect_fields`]
 * (`view_measured` and `carry`). A `view` argument that is not the index of
 * one of the views throws, naming `view`.
 */
export class Desk {
    __destroy_into_raw() {
        const ptr = this.__wbg_ptr;
        this.__wbg_ptr = 0;
        DeskFinalization.unregister(this);
        return ptr;
    }
    free() {
        const ptr = this.__destroy_into_raw();
        wasm.__wbg_desk_free(ptr, 0);
    }
    /**
     * Where view `view`'s old picture, `width` x `height`, goes in its store
     * once the store is its part: `{ left, top, width, height }` in the
     * part's pixels, or `undefined` for a view with no part and a store of
     * 0 x 0 ([`desk::Desk::carry`]). `width` and `height` are taken as
     * wasm-bindgen integers, which wrap rather than fail (BR-43); the page
     * passes its store's own `width` and `height`, which a canvas holds as
     * unsigned longs set from the wasm's sizes.
     *
     * # Errors
     *
     * A string naming `view` when it is not the index of one of the views.
     * @param {any} view
     * @param {number} width
     * @param {number} height
     * @returns {object | undefined}
     */
    carry(view, width, height) {
        const ret = wasm.desk_carry(this.__wbg_ptr, view, width, height);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * Forget every pointer image, at `onStatus('redirecting')`.
     */
    clear_pointers() {
        wasm.desk_clear_pointers(this.__wbg_ptr);
    }
    /**
     * View `view`'s cursor for pointer image `index`: `{ key, width, height,
     * hotX, hotY, rgba, sharp }` in CSS px, `rgba` a `Uint8ClampedArray` the
     * page owns and `sharp` the server's own pixels or `null`
     * ([`cursors::sharp_fields`]), or `undefined` for an image never sent.
     * `key` changes only when the cursor was made anew, so the page makes
     * one CSS value per key ([`desk::Desk::cursor`]).
     *
     * # Errors
     *
     * A string naming `view` when it is not the index of one of the views.
     * @param {any} view
     * @param {number} index
     * @returns {object | undefined}
     */
    cursor(view, index) {
        const ret = wasm.desk_cursor(this.__wbg_ptr, view, index);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * Item 7: the layout the views' rooms ask for, an array like
     * [`monitors`](Self::monitors)'s, which the page hands the
     * controller's `request_monitor_layout`; or `undefined` for nothing to
     * ask: the tab gone, rooms that make no layout, or no monitor whose
     * size would change ([`desk::Desk::follow`]). A layout answered is the
     * layout last asked for from then on.
     *
     * # Errors
     *
     * A string naming `view` when it is not the index of one of the views
     * ([`desk::Desk::view_index`]); nothing changes.
     * @param {any} view
     * @returns {Array<any> | undefined}
     */
    follow(view) {
        const ret = wasm.desk_follow(this.__wbg_ptr, view);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * The layout last asked for, an array of `{ left, top, width, height,
     * primary, scale }`, scale a percent and 0 for none: `connect()`'s
     * `monitors` at login, then each layout [`follow`](Self::follow) has
     * answered.
     * @returns {Array<any>}
     */
    monitors() {
        const ret = wasm.desk_monitors(this.__wbg_ptr);
        return ret;
    }
    /**
     * `new Desk({ displays, primary, matchDensity })`: the layout of the
     * desk the page measured once both windows had settled.
     *
     * # Errors
     *
     * A string for the page's status line, starting `Desk: ` and naming the
     * key at fault (`displays[1].view.height`) or the layout rule broken:
     * a key missing or of the wrong type ([`options::desk_request`]), or a
     * measurement [`desk::Desk::new`] refuses.
     * @param {any} options
     */
    constructor(options) {
        const ret = wasm.desk_new(options);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        this.__wbg_ptr = ret[0];
        DeskFinalization.register(this, this.__wbg_ptr, this);
        return this;
    }
    /**
     * Where a pointer event at CSS position `(x, y)` from view `view`'s
     * top-left corner lands: `{ view, x, y }`, the view the pointer is over
     * and the desktop pixel to send, or `undefined` for nowhere
     * ([`desk::Desk::pointer`]).
     *
     * # Errors
     *
     * A string naming `view` when it is not the index of one of the views
     * ([`desk::Desk::view_index`]).
     * @param {any} view
     * @param {number} x
     * @param {number} y
     * @returns {object | undefined}
     */
    pointer(view, x, y) {
        const ret = wasm.desk_pointer(this.__wbg_ptr, view, x, y);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * `onPointerUpdate(index, hotX, hotY, image)`'s image, kept for every
     * view: `rgba` is the image's pixels, copied by the page with
     * `image.data.slice()` before this call, since `image` is a view of the
     * wasm's memory ([`options::pointer_pixels`]).
     *
     * # Errors
     *
     * A string naming `rgba` when it is not a copy of a `width` x `height`
     * image; nothing is kept. The integers are taken as wasm-bindgen
     * integers, which wrap rather than fail (BR-43): the page passes on
     * exactly what the wasm's `onPointerUpdate` gave it, and a hotspot
     * outside the image is held inside it further down (BR-7).
     * @param {number} index
     * @param {number} hot_x
     * @param {number} hot_y
     * @param {number} width
     * @param {number} height
     * @param {any} rgba
     */
    pointer_update(index, hot_x, hot_y, width, height, rgba) {
        const ret = wasm.desk_pointer_update(this.__wbg_ptr, index, hot_x, hot_y, width, height, rgba);
        if (ret[1]) {
            throw takeFromExternrefTable0(ret[0]);
        }
    }
    /**
     * Each view's part of the desktop: `onResize`'s `parts`, as they came.
     *
     * # Errors
     *
     * A string naming the entry or key that is not a part
     * ([`options::desk_parts`]); the parts the Desk had are kept.
     * @param {any} parts
     */
    set_parts(parts) {
        const ret = wasm.desk_set_parts(this.__wbg_ptr, parts);
        if (ret[1]) {
            throw takeFromExternrefTable0(ret[0]);
        }
    }
    /**
     * The view that draws a picture whose origin on the desktop is `(x, y)`,
     * or `undefined` ([`desk::Desk::view_at`]).
     * @param {number} x
     * @param {number} y
     * @returns {number | undefined}
     */
    view_at(x, y) {
        const ret = wasm.desk_view_at(this.__wbg_ptr, x, y);
        return ret === Number.MAX_SAFE_INTEGER ? undefined : ret;
    }
    /**
     * View `view` settled again where the Desk last placed it, at login or
     * by [`view_measured`](Self::view_measured).
     *
     * # Errors
     *
     * A string naming `view` when it is not the index of one of the views.
     * @param {any} view
     */
    view_back(view) {
        const ret = wasm.desk_view_back(this.__wbg_ptr, view);
        if (ret[1]) {
            throw takeFromExternrefTable0(ret[0]);
        }
    }
    /**
     * View `view` closed, left fullscreen, or in the window mode cannot be
     * shown in its window as it is: no target for the pointer until
     * [`view_back`](Self::view_back), or until
     * [`view_measured`](Self::view_measured) places it again.
     *
     * # Errors
     *
     * A string naming `view` when it is not the index of one of the views;
     * no view is marked gone.
     * @param {any} view
     */
    view_gone(view) {
        const ret = wasm.desk_view_gone(this.__wbg_ptr, view);
        if (ret[1]) {
            throw takeFromExternrefTable0(ret[0]);
        }
    }
    /**
     * Item 6's window mode: view `view`'s window was moved, resized or
     * changed inside, and `room`, `{ left, top, width, height }` in CSS px
     * on the screens, is where its box can go now. The answer is `{ left,
     * top, width, height }`, the view placed there with its proportions at
     * login kept, which the page sizes the box by and makes the box's
     * margins from; or `undefined` for a room it does not fit at 200 CSS
     * px, after which the view is gone ([`desk::Desk::view_measured`]).
     *
     * # Errors
     *
     * A string starting `Desk.view_measured: `. Naming `view` when it is
     * not the index of one of the views, and nothing changes. Otherwise
     * the view is gone, since its window has changed: naming `room` when it
     * is not an object, or `room.width` or another of its keys when it is
     * missing or not a number ([`options::desk_room`]), or not a whole
     * number of CSS px or a negative side (the `Desk`'s own check of a
     * rectangle); or saying which rule the view placed there breaks.
     * @param {any} view
     * @param {any} room
     * @returns {object | undefined}
     */
    view_measured(view, room) {
        const ret = wasm.desk_view_measured(this.__wbg_ptr, view, room);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * Whether view `view` shows its part at another size than the part's
     * own, which the page's scaled line asks; `false` for a view with no
     * part or gone ([`desk::Desk::view_scaled`]).
     *
     * # Errors
     *
     * A string naming `view` when it is not the index of one of the views.
     * @param {any} view
     * @returns {boolean}
     */
    view_scaled(view) {
        const ret = wasm.desk_view_scaled(this.__wbg_ptr, view);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return ret[0] !== 0;
    }
}
if (Symbol.dispose) Desk.prototype[Symbol.dispose] = Desk.prototype.free;

/**
 * One window and A: the page's handle on [`canvas::OneCanvas`], the one
 * canvas's desktop as core's display geometry, the `Desk`'s sibling for a
 * window with no screens to measure (R1 of
 * `docs/design/2026-10-02-page-geometry-onto-core.md`).
 *
 * From JavaScript: `const oneCanvas = new OneCanvas()` at Connect; then
 * `oneCanvas.desktop_shown(canvas.width, canvas.height, desktopRatio)` on
 * every path that leaves the canvas at a size, which answers the CSS size
 * to give its box, and on a touch screen `oneCanvas.fitted(width, height)`
 * with the stage's size, which answers the box that shows it whole;
 * `oneCanvas.pointer(x, y, box, devicePixelRatio)` for
 * each pointer event, `x` and `y` from the box's corner and `box` its
 * `getBoundingClientRect()`; `oneCanvas.pointer_update(...)` from each
 * `onPointerUpdate`, after copying its pixels, and `oneCanvas.cursor(i)`
 * for the cursor to show; and `oneCanvas.clear_pointers()` at a redirect.
 * The page frees it with `oneCanvas.free()` as it frees the `Desk`; every
 * method throws after that.
 *
 * Every number the page passes is read as it gave it and checked, and
 * every answer is a fresh object the page owns: the keys are listed by
 * [`canvas::shown_fields`], [`canvas::pixel_fields`] and
 * [`cursors::cursor_fields`].
 */
export class OneCanvas {
    __destroy_into_raw() {
        const ptr = this.__wbg_ptr;
        this.__wbg_ptr = 0;
        OneCanvasFinalization.unregister(this);
        return ptr;
    }
    free() {
        const ptr = this.__destroy_into_raw();
        wasm.__wbg_onecanvas_free(ptr, 0);
    }
    /**
     * Forget every pointer image, at `onStatus('redirecting')`.
     */
    clear_pointers() {
        wasm.onecanvas_clear_pointers(this.__wbg_ptr);
    }
    /**
     * The cursor for pointer image `index`: `{ key, width, height, hotX,
     * hotY, rgba, sharp }` in CSS px, `rgba` a `Uint8ClampedArray` the page
     * owns and `sharp` the server's own pixels or `null`
     * ([`cursors::sharp_fields`]), or `undefined` for an image never sent.
     * `key` changes only when the cursor was made anew, so the page makes
     * one CSS value per key ([`canvas::OneCanvas::cursor`]).
     * @param {number} index
     * @returns {object | undefined}
     */
    cursor(index) {
        const ret = wasm.onecanvas_cursor(this.__wbg_ptr, index);
        return ret;
    }
    /**
     * The canvas's store is a `width` x `height` desktop asked at `ratio`,
     * the `devicePixelRatio` it was asked at: `{ width, height }`, the CSS
     * size to give the canvas's box, with its fraction
     * ([`canvas::OneCanvas::desktop_shown`]).
     *
     * # Errors
     *
     * A string naming `width` or `height` when it is not a whole number of
     * device pixels a desktop can be ([`canvas::store_side`]); nothing
     * changes.
     * @param {number} width
     * @param {number} height
     * @param {number} ratio
     * @returns {object}
     */
    desktop_shown(width, height, ratio) {
        const ret = wasm.onecanvas_desktop_shown(this.__wbg_ptr, width, height, ratio);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * The CSS size `{ width, height }` of a box showing the canvas's whole
     * desktop in a `room_width` x `room_height` CSS px room, its
     * proportions kept, or `undefined` before
     * [`desktop_shown`](Self::desktop_shown) ([`canvas::OneCanvas::fitted`]):
     * one window on a touch screen.
     *
     * # Errors
     *
     * A string naming `room_width` or `room_height` when it is negative or
     * not a finite number ([`canvas::room_side`]).
     * @param {number} room_width
     * @param {number} room_height
     * @returns {object | undefined}
     */
    fitted(room_width, room_height) {
        const ret = wasm.onecanvas_fitted(this.__wbg_ptr, room_width, room_height);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * `new OneCanvas()`: a canvas with no desktop on it yet.
     */
    constructor() {
        const ret = wasm.onecanvas_new();
        this.__wbg_ptr = ret;
        OneCanvasFinalization.register(this, this.__wbg_ptr, this);
        return this;
    }
    /**
     * Where a pointer event at CSS position `(x, y)` from the canvas box's
     * corner lands: `{ x, y }`, the desktop pixel to send, or `undefined`
     * before [`desktop_shown`](Self::desktop_shown)
     * ([`canvas::OneCanvas::pointer`]). `rect` is the box's
     * `getBoundingClientRect()`, and `ratio` the window's
     * `devicePixelRatio`.
     *
     * # Errors
     *
     * A string naming `box`, `box.width` or `box.height` when it is not an
     * object or the key is missing or not a number
     * ([`options::canvas_box`]).
     * @param {number} x
     * @param {number} y
     * @param {any} rect
     * @param {number} ratio
     * @returns {object | undefined}
     */
    pointer(x, y, rect, ratio) {
        const ret = wasm.onecanvas_pointer(this.__wbg_ptr, x, y, rect, ratio);
        if (ret[2]) {
            throw takeFromExternrefTable0(ret[1]);
        }
        return takeFromExternrefTable0(ret[0]);
    }
    /**
     * `onPointerUpdate(index, hotX, hotY, image)`'s image, kept as it was
     * sent: `rgba` is the image's pixels, copied by the page with
     * `image.data.slice()` before this call, since `image` is a view of the
     * wasm's memory ([`options::pointer_pixels`]).
     *
     * # Errors
     *
     * A string naming `rgba` when it is not a copy of a `width` x `height`
     * image; nothing is kept. The integers are taken as wasm-bindgen
     * integers, which wrap rather than fail (BR-43): the page passes on
     * exactly what the wasm's `onPointerUpdate` gave it, and a hotspot
     * outside the image is held inside it further down (BR-7).
     * @param {number} index
     * @param {number} hot_x
     * @param {number} hot_y
     * @param {number} width
     * @param {number} height
     * @param {any} rgba
     */
    pointer_update(index, hot_x, hot_y, width, height, rgba) {
        const ret = wasm.onecanvas_pointer_update(this.__wbg_ptr, index, hot_x, hot_y, width, height, rgba);
        if (ret[1]) {
            throw takeFromExternrefTable0(ret[0]);
        }
    }
}
if (Symbol.dispose) OneCanvas.prototype[Symbol.dispose] = OneCanvas.prototype.free;

/**
 * JavaScript-facing handle for an RDP session: what `connect()` resolves
 * to, and the only way the page reaches a live session.
 *
 * Its methods are exported under their Rust names, so JS calls
 * `controller.key_down(flags, scancode)` and the rest. None of them can
 * fail for a session's sake: an event for a session that has ended is
 * dropped, so the page has no error path to write for a race it cannot
 * avoid. The ones that read a value the page spells throw for one that is
 * not what they take, naming it as `connect()` does, since that is a
 * programming error in the page, never a race:
 * [`request_monitor_layout`](RdpController::request_monitor_layout), for a
 * value that is not a layout's array, and
 * [`set_clipboard_direction`](RdpController::set_clipboard_direction) and
 * [`set_clipboard_controls`](RdpController::set_clipboard_controls), for a
 * direction or a mode core does not spell.
 *
 * Dropping it from JS is `controller.free()`, and that is the user
 * disconnect: freeing closes the input queue, the session task ends, and
 * `WsTransport`'s `Drop` closes the WebSocket rather than leaving the
 * server to time it out. Every method throws after `free()`, which is
 * wasm-bindgen's null-pointer check and not something this type can
 * soften; the page guards the polling one with a try/catch for exactly
 * that.
 */
export class RdpController {
    static __wrap(ptr) {
        const obj = Object.create(RdpController.prototype);
        obj.__wbg_ptr = ptr;
        RdpControllerFinalization.register(obj, obj.__wbg_ptr, obj);
        return obj;
    }
    __destroy_into_raw() {
        const ptr = this.__wbg_ptr;
        this.__wbg_ptr = 0;
        RdpControllerFinalization.unregister(this);
        return ptr;
    }
    free() {
        const ptr = this.__destroy_into_raw();
        wasm.__wbg_rdpcontroller_free(ptr, 0);
    }
    /**
     * Every stream byte this session has received, for the life of the
     * controller and across any redirect. The queue gauge above counts
     * what is pending; this counts what has arrived, which is what the
     * page's debug overlay shows. `u64` reaches JS as a `BigInt`.
     * @returns {bigint}
     */
    bytes_in() {
        const ret = wasm.rdpcontroller_bytes_in(this.__wbg_ptr);
        return BigInt.asUintN(64, ret);
    }
    /**
     * Every byte this session has handed to a socket, counted like
     * [`RdpController::bytes_in`].
     * @returns {bigint}
     */
    bytes_out() {
        const ret = wasm.rdpcontroller_bytes_out(this.__wbg_ptr);
        return BigInt.asUintN(64, ret);
    }
    /**
     * Empty the remote clipboard, so a paste on the remote desktop inserts
     * nothing: the box's cross, and Save or a drag-out with Clear files
     * once saved or dragged out on
     * (docs/design/2026-10-24-file-transfer-settings.md, 4). Core offers
     * the empty text, a Format List of CF_UNICODETEXT alone whose request
     * it answers with the closing NUL alone, since gnome-remote-desktop
     * keeps the remote copy for an empty Format List. An offer of the page's
     * in every other respect: it replaces the page's last offer, failing
     * every range of its files still waiting, and drops the remote's file
     * list.
     *
     * Queued on the one queue, as a text's offer is, and reported the same
     * way, as `{ kind: 'offer', outcome, bytes: 0, image: false, files:
     * false, clear: true }`: `sent`, or `not-ready`, `not-shared` or
     * `no-channel` where any offer is refused, and then `{ kind:
     * 'offer-answered', ok }` for the server's answer to its list. Never
     * `empty`: `share_clipboard_text('')` is still refused as `empty`, so
     * that no empty paste clears by accident. The method never throws.
     */
    clear_remote_clipboard() {
        wasm.rdpcontroller_clear_remote_clipboard(this.__wbg_ptr);
    }
    /**
     * Send the proxy one of the page's debug lines, which a proxy started
     * with `--log-browser-debug` writes to its journal at `info`
     * (docs/design/2026-10-28-debug-lines-to-the-proxy.md): one websocket
     * Text message `DEBUG: <text>`, cut and sent as [`note`](Self::note)
     * is. With no open socket it does nothing, and it never throws.
     *
     * The page sends its layout lines (`windowLine`, `dropLine`,
     * `barShowsLine` in `input.mjs`) while Logs' Send to the server's log
     * is on, and Statistics as lines (`statisticsLines` in `store.mjs`) at
     * its own Send, then one a stream tick (`streamLine`) while its Stream
     * is on: numbers, edges, the bar's controls' names, counts and sizes,
     * nothing of the user, the address or what crossed.
     * @param {string} text
     */
    debug_line(text) {
        const ptr0 = passStringToWasm0(text, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        wasm.rdpcontroller_debug_line(this.__wbg_ptr, ptr0, len0);
    }
    /**
     * Ask the remote for `length` bytes from `offset` of entry `index` of
     * the files it last delivered (`{ kind: 'files' }`): one range at a
     * time, at most `max_file_range_bytes()`, within the file's size. What
     * became of it comes back as `{ kind: 'fetch', outcome, streamId,
     * index, offset, length }`, and the bytes, when it was sent, as `{
     * kind: 'file-data', streamId, ..., data }` or `{ kind: 'file-failed'
     * }`. An `offset` that is not a whole non-negative number is asked as
     * past every file, and refused as out of range.
     * @param {number} index
     * @param {number} offset
     * @param {number} length
     */
    fetch_file_range(index, offset, length) {
        wasm.rdpcontroller_fetch_file_range(this.__wbg_ptr, index, offset, length);
    }
    /**
     * Ask the remote for the size of entry `index`, for an entry the list
     * gave no size for; answered as `{ kind: 'file-size' }` or `{ kind:
     * 'file-failed' }` after `{ kind: 'fetch' }`.
     * @param {number} index
     */
    fetch_file_size(index) {
        wasm.rdpcontroller_fetch_file_size(this.__wbg_ptr, index);
    }
    /**
     * Answer the server's request `streamId` for a range of an offered
     * file (`{ kind: 'file-range' }`) with `bytes`, a `Uint8Array` of at
     * most the length asked for, fewer at the file's end. A value that is
     * not one, or a view of the wasm's memory, answers FAIL with a warning;
     * the method never throws.
     * @param {number} stream_id
     * @param {any} bytes
     */
    file_range(stream_id, bytes) {
        wasm.rdpcontroller_file_range(this.__wbg_ptr, stream_id, bytes);
    }
    /**
     * Tell the server its request `streamId` for a range cannot be
     * answered: the file could not be read, or is gone.
     * @param {number} stream_id
     */
    file_range_failed(stream_id) {
        wasm.rdpcontroller_file_range_failed(this.__wbg_ptr, stream_id);
    }
    /**
     * The page is done with one H.264 chunk of frame `frame_id`, the
     * `frameId` of the object `onH264` gave it: its `VideoDecoder` output the picture, or
     * the chunk was dropped, rejected or lost to a decoder reset. Every
     * chunk has to be reported one way or another: a frame with a chunk
     * never reported is never acknowledged, and the server stops sending.
     * @param {number} frame_id
     */
    frame_decoded(frame_id) {
        wasm.rdpcontroller_frame_decoded(this.__wbg_ptr, frame_id);
    }
    /**
     * Tell the session that a `width` x `height` desktop at `scale` percent,
     * as [`request_desktop_size`](Self::request_desktop_size) takes them, is
     * the one the page wants, and that it is already running: the page's
     * request that finds the desktop already there, which asks the server
     * for nothing, since no resize would follow a size that did not change.
     *
     * Nothing is sent. In a one-desktop session it is what every redirected
     * login asks for from then on, as a size asked with
     * `request_desktop_size` is, sent or not: without it, a size asked
     * earlier and never sent, a Fit resize held at grd's greeter, which
     * opens no display control, would be the one the account's session
     * logs in at, after the window had gone back to the running size. `scale` becomes
     * that login's Client Core Data scale (MS-RDPBCGR 2.2.1.3.2) as
     * `connect()`'s does, none for 0 or 100.
     *
     * Returns nothing and cannot fail here: like every other input event
     * this is queued for the session task, in order, so it replaces what a
     * `request_desktop_size` queued before it asked for and not what one
     * queued after it asks for, and a request held until display control is
     * ready is not sent. A session that asked for two monitors or
     * more keeps its layout, and logs at `warn` as `desktop size request
     * for WxH not kept for a redirected login`, as for a size it is asked
     * for.
     * @param {number} width
     * @param {number} height
     * @param {number} scale
     */
    keep_desktop_size(width, height, scale) {
        wasm.rdpcontroller_keep_desktop_size(this.__wbg_ptr, width, height, scale);
    }
    /**
     * Press a key. `flags` and `scancode` are what
     * `InputEvent::KeyDown` describes: set 1 make code without its E0
     * prefix, and the `KBDFLAGS_*` bits that say the prefix was there.
     * The page must pass the same pair to `key_up`, so it keeps them
     * together in its held-key set rather than deriving them twice.
     * @param {number} flags
     * @param {number} scancode
     */
    key_down(flags, scancode) {
        wasm.rdpcontroller_key_down(this.__wbg_ptr, flags, scancode);
    }
    /**
     * Press and release a key in one Input PDU, `flags` and `scancode` as
     * `key_down` takes them: a tap the network cannot part, which a remote
     * desktop repeating a held key would otherwise type again while the
     * release was held up on the way.
     * @param {number} flags
     * @param {number} scancode
     */
    key_tap(flags, scancode) {
        wasm.rdpcontroller_key_tap(this.__wbg_ptr, flags, scancode);
    }
    /**
     * Release a key; `flags` must be what `key_down` was given for it.
     * @param {number} flags
     * @param {number} scancode
     */
    key_up(flags, scancode) {
        wasm.rdpcontroller_key_up(this.__wbg_ptr, flags, scancode);
    }
    /**
     * Press or release a mouse button at a position in desktop pixels.
     * `button` is the RDP number (1 left, 2 right, 3 middle, 4 and 5 the
     * side buttons), not `MouseEvent.button`. Any other number is
     * ignored further down rather than reported here.
     *
     * A press the page never releases stays held on the server, so the
     * page releases its pressed buttons when the canvas loses focus.
     * @param {number} button
     * @param {boolean} down
     * @param {number} x
     * @param {number} y
     */
    mouse_button(button, down, x, y) {
        wasm.rdpcontroller_mouse_button(this.__wbg_ptr, button, down, x, y);
    }
    /**
     * Horizontal wheel, 120 units per notch, negative is left.
     * @param {number} delta
     */
    mouse_hwheel(delta) {
        wasm.rdpcontroller_mouse_hwheel(this.__wbg_ptr, delta);
    }
    /**
     * Move the pointer to a position in desktop pixels, as the wasm's
     * pointer mapping (core's `Viewport`) answered the page. Cheap to call on every `mousemove`:
     * a burst that queues up while the task is busy is collapsed to its
     * last position before anything is sent.
     * @param {number} x
     * @param {number} y
     */
    mouse_move(x, y) {
        wasm.rdpcontroller_mouse_move(this.__wbg_ptr, x, y);
    }
    /**
     * Vertical wheel, 120 units per notch, negative is down.
     * @param {number} delta
     */
    mouse_wheel(delta) {
        wasm.rdpcontroller_mouse_wheel(this.__wbg_ptr, delta);
    }
    /**
     * Send the proxy a note, which it writes to its journal at `info`
     * beside the session's other lines (docs/design/2026-10-21-end-reports.md):
     * one websocket Text message `NOTE: <text>` on the session's current
     * socket, `text` cut to `NOTE_MAX_BYTES` (300) at a character boundary.
     * It is not RDP and not counted in [`bytes_out`](Self::bytes_out). With
     * no open socket it does nothing, and it never throws.
     *
     * The page builds the text from known parts only (`endNote` in
     * `input.mjs`): never a password, clipboard content, the user name or
     * anything the server sent.
     * @param {string} text
     */
    note(text) {
        const ptr0 = passStringToWasm0(text, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        wasm.rdpcontroller_note(this.__wbg_ptr, ptr0, len0);
    }
    /**
     * How many bytes the proxy has delivered that the session task has not
     * read yet. The queue is unbounded on purpose (dropping a message
     * would desync the TPKT stream), so a page that decodes slower than
     * the server sends can only watch this grow; the wasm side logs a
     * warning past its own threshold, and the page polls this to show the
     * backlog while it lasts (WASM-06).
     * @returns {number}
     */
    queued_bytes() {
        const ret = wasm.rdpcontroller_queued_bytes(this.__wbg_ptr);
        return ret >>> 0;
    }
    /**
     * The routing token of the session's last login, which `connect()`
     * takes back as `rejoin` to put the person back into that session after
     * a drop (docs/design/2026-10-21-rejoin-after-a-drop.md, D4): after a
     * followed redirect, its LoadBalanceInfo; after a rejoin, the rejoin's
     * own token; for a plain first login, none. A `Uint8Array` the page
     * owns, a fresh copy each call, or `undefined`.
     *
     * It still answers once the session has ended, so the page reads it on
     * `onStatus('closed', …)`, before it frees the controller. The page
     * keeps it in memory only, and nothing logs it (D6).
     * @returns {Uint8Array | undefined}
     */
    rejoin_token() {
        const ret = wasm.rdpcontroller_rejoin_token(this.__wbg_ptr);
        let v1;
        if (ret[0] !== 0) {
            v1 = getArrayU8FromWasm0(ret[0], ret[1]).slice();
            wasm.__wbindgen_free(ret[0], ret[1] * 1, 1);
        }
        return v1;
    }
    /**
     * Ask the server for a `width` x `height` desktop (MS-RDPEDISP) at
     * `scale` percent, which is `devicePixelRatio * 100` -- 200 on a Retina
     * display, 100 on an ordinary one, and 0 to say nothing.
     *
     * The scale pair the request carries (2.2.2.2.1) is core's
     * `PixelRatio::scale_to_ask` of that percent, given the scale the
     * session's desktop was last asked for: the login's own, then that of
     * each request the task sent, one it did not send changing nothing.
     * A percent past 100 asks for its own scale. One from 1 to 100 asks for
     * none, a zero pair the server MUST ignore, unless the desktop was last
     * asked for a scale over 100%, which is asked back to 100% once. 0 asks
     * for none whatever the desktop has.
     *
     * Returns nothing and cannot fail here: like every other input event
     * this is queued for the session task, which is where the request is
     * built, checked and sent. In a one-desktop session a request display
     * control cannot take yet -- its channel not opened, or its caps not
     * come, as at grd's greeter, which never opens it -- is held, as a
     * layout is, logged at `debug` as `desktop size request for WxH held
     * until display control is ready`, and sent once it is; a newer request
     * or a [`keep_desktop_size`](Self::keep_desktop_size) replaces it, and a
     * redirect drops it, since the redirected login asks for it. A request
     * the task cannot send -- a session with no dynamic channels, a size
     * MS-RDPEDISP or the server's caps will not take (an odd width, say,
     * which 2.2.2.2.1 forbids whatever the caps), whether asked or held, a
     * socket that failed under it, or any size asked of a session of
     * several monitors, which keeps its layout -- is logged at `warn` as
     * `desktop size request for WxH not sent` and is not held; it does not by itself end
     * the session. The page learns whether a request worked the only way
     * there is, by whether a resize comes back.
     * @param {number} width
     * @param {number} height
     * @param {number} scale
     */
    request_desktop_size(width, height, scale) {
        wasm.rdpcontroller_request_desktop_size(this.__wbg_ptr, width, height, scale);
    }
    /**
     * Ask the server for a fresh keyframe (rate-limited in the core); the
     * page calls this after restarting a failed VideoDecoder.
     */
    request_keyframe() {
        wasm.rdpcontroller_request_keyframe(this.__wbg_ptr);
    }
    /**
     * Ask the server for the layout `monitors` (MS-RDPEDISP 2.2.2.2): Use
     * all screens' window mode, with what `desk.follow(0)` answered, an
     * array of `{ left, top, width, height, primary, scale }` read as
     * `connect()` reads its `monitors` (item 7 of the browser
     * multi-monitor design).
     *
     * Queued for the session task like every other event. The task makes
     * it the session's layout, the one every redirected login asks for from
     * then on, and sends it once display control is ready; or it refuses
     * it and changes nothing, when it is no layout MS-RDPBCGR 2.2.1.3.6
     * allows or the session asked for one desktop. A layout the task took
     * but cannot send -- one the server's caps refuse, or a session with no
     * dynamic channels -- stays the layout redirected logins ask for. Each
     * of those four is logged at `warn` as `monitor layout request … not
     * sent` and does not end the session. As for a desktop size, the page
     * learns whether it landed only by whether a resize comes back.
     *
     * # Errors
     *
     * A string naming the key at fault, as `connect()`'s errors do
     * (``RdpController.request_monitor_layout: `monitors[0].width` must be a
     * number``), when `monitors` is not an array of monitors: a mistake in
     * the page, never a race. Nothing is queued then.
     * @param {any} monitors
     */
    request_monitor_layout(monitors) {
        const ret = wasm.rdpcontroller_request_monitor_layout(this.__wbg_ptr, monitors);
        if (ret[1]) {
            throw takeFromExternrefTable0(ret[0]);
        }
    }
    /**
     * The average round trip, in milliseconds, of the server's latest
     * Network Characteristics Result (MS-RDPBCGR 2.2.14.1.5), or
     * `undefined` before the current login's first and from a server that
     * sends none. The page's Automatic typing sends whole key presses from
     * the first of 300 ms or more (docs/design/2026-11-04-typing-modes.md).
     * @returns {number | undefined}
     */
    round_trip_ms() {
        const ret = wasm.rdpcontroller_round_trip_ms(this.__wbg_ptr);
        return ret === Number.MAX_SAFE_INTEGER ? undefined : ret;
    }
    /**
     * How many Network Characteristics Results the current login has had,
     * so the page tells a fresh round trip from the last it read: grd
     * sends none while nothing on the desktop changes. Held to `u32::MAX`.
     * @returns {number}
     */
    round_trip_reports() {
        const ret = wasm.rdpcontroller_round_trip_reports(this.__wbg_ptr);
        return ret >>> 0;
    }
    /**
     * How many RTT Measure Requests the current login has had: the server
     * asks as long as it measures, and goes on asking while what it measured
     * does not come back, so requests with no new report say the round trip
     * is long now (Monitor's Round trip). Held to `u32::MAX`.
     * @returns {number}
     */
    round_trip_requests() {
        const ret = wasm.rdpcontroller_round_trip_requests(this.__wbg_ptr);
        return ret >>> 0;
    }
    /**
     * Which control characters remote text loses from now on, before the
     * page sees it: `'strip'`, `'strip-bidi'` or `'keep'`, core's
     * spellings, as `connect()`'s `clipboardControls` takes them. A filter
     * core applies, so it can change mid-session; it is also what every
     * redirected login cleans under, in a session that started with the
     * clipboard. Only the exact `'keep'` hands control characters on.
     *
     * Queued for the session task on the one input queue, so a text
     * already asked for is cleaned under the mode set before it. The new
     * mode is logged at `info` (`clipboard control characters: keep`); a
     * session with no clipboard channel changes nothing and logs a warning.
     *
     * # Errors
     *
     * A string naming the argument, as `connect()`'s errors name a key
     * (``RdpController.set_clipboard_controls: `controls` must be one of
     * strip, strip-bidi or keep``), for any other value: a mistake in the
     * page, never a race. Nothing is queued then.
     * @param {string} controls
     */
    set_clipboard_controls(controls) {
        const ptr0 = passStringToWasm0(controls, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.rdpcontroller_set_clipboard_controls(this.__wbg_ptr, ptr0, len0);
        if (ret[1]) {
            throw takeFromExternrefTable0(ret[0]);
        }
    }
    /**
     * Which way clipboard text may cross from now on: `'both'`,
     * `'to-remote'`, `'to-local'` or `'paused'` (neither way, the channel
     * open), core's spellings, as `connect()`'s `clipboard` takes them
     * less `'off'`, since whether the session has the channel was settled
     * at login. A filter this client applies, so it can change
     * mid-session; it is also what every redirected login asks for, in a
     * session that started with the clipboard.
     *
     * Queued for the session task on the one input queue. A session with
     * no clipboard channel changes nothing and logs a warning, `clipboard
     * direction not changed: the session has no clipboard channel`.
     *
     * # Errors
     *
     * A string naming the argument, as `connect()`'s errors name a key
     * (``RdpController.set_clipboard_direction: `direction` must be one of
     * both, to-remote, to-local or paused``), for any other value: a mistake in
     * the page, never a race. Nothing is queued then.
     * @param {string} direction
     */
    set_clipboard_direction(direction) {
        const ptr0 = passStringToWasm0(direction, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.rdpcontroller_set_clipboard_direction(this.__wbg_ptr, ptr0, len0);
        if (ret[1]) {
            throw takeFromExternrefTable0(ret[0]);
        }
    }
    /**
     * Offer files, this computer's, to the remote: the page's paste or
     * drop of files (docs/design/2026-10-22-files-through-the-clipboard.md,
     * 9). `files` is an array of `{ path, size, directory, modified }`:
     * `path` an array of parts (no `..`, `.`, empty part, control
     * character, `/` or `\`), `size` a whole number of bytes (a file's,
     * under 4 GiB), `directory` a boolean, `modified` a number in 100 ns
     * units since 1601 or absent. Core answers the list and the sizes
     * itself and hands each range request to the page as `{ kind:
     * 'file-range', streamId, index, offset, length }`, which
     * [`file_range`](Self::file_range) answers. A server whose clipboard
     * starts over, sending Monitor Ready again, has the offer and the
     * requests waiting on the page forgotten, reported as `{ kind:
     * 'offer-dropped' }`, after which an answer to one of them sends
     * nothing.
     *
     * Queued on the one queue, as a text's offer is, and reported the same
     * way: `{ kind: 'offer', outcome, bytes, files: true }`. A list that is
     * not a well-formed offer builds none and reports `outcome: 'empty'`
     * with `bytes: 0` and a warning naming the fault; the method never
     * throws.
     *
     * Answers whether the list built an offer, at once: core's rule runs
     * here, before anything is queued, so the answer is what the empty
     * offer's report says later. `false`, for any list core refuses, a file
     * of 4 GiB or more among them, is the page's cue to keep a paste's V
     * back, as it does for a text over the cap, since a V let go would paste
     * the remote desktop's own clipboard instead (R2-09 in
     * docs/audit/2026-11-06-release-review/).
     * @param {any} files
     * @returns {boolean}
     */
    share_clipboard_files(files) {
        const ret = wasm.rdpcontroller_share_clipboard_files(this.__wbg_ptr, files);
        return ret !== 0;
    }
    /**
     * Offer an image, the local clipboard's, to the remote: the page's
     * paste event of an image, before the paste chord's keys go (D6 and
     * D7 of docs/design/2026-10-17-clipboard-images.md). `png` is the PNG
     * the page has (the pasted file's bytes, or its re-encoding), `rgba`
     * the same image's pixels, `width × height × 4` bytes, the top row
     * first, from which core builds the CF_DIB it offers beside the PNG.
     *
     * Queued on the one queue, as a text's offer is, and reported the same
     * way: `{ kind: 'offer', outcome, bytes, image: true }`. Pixels of
     * another length, or a side of 0, build no offer and report `outcome:
     * 'empty'` with `bytes: 0`; the method never throws. Both arrays are
     * copied into the wasm's memory, which never shrinks, so the page holds
     * an image to `max_clipboard_image_bytes()` before it calls this; core
     * holds it to the cap again.
     *
     * `original_type` and `original`, both optional, are the pasted file's
     * own type and bytes when it was a JPEG (`image/jpeg`) or a GIF
     * (`image/gif`), which core offers as themselves ahead of the PNG and
     * the bitmaps (docs/design/2026-10-25-clipboard-image-formats.md, 3);
     * any other type, or one without the other, adds nothing.
     * @param {Uint8Array} png
     * @param {number} width
     * @param {number} height
     * @param {Uint8Array} rgba
     * @param {string | null} [original_type]
     * @param {Uint8Array | null} [original]
     */
    share_clipboard_image(png, width, height, rgba, original_type, original) {
        const ptr0 = passArray8ToWasm0(png, wasm.__wbindgen_malloc);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passArray8ToWasm0(rgba, wasm.__wbindgen_malloc);
        const len1 = WASM_VECTOR_LEN;
        var ptr2 = isLikeNone(original_type) ? 0 : passStringToWasm0(original_type, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        var len2 = WASM_VECTOR_LEN;
        var ptr3 = isLikeNone(original) ? 0 : passArray8ToWasm0(original, wasm.__wbindgen_malloc);
        var len3 = WASM_VECTOR_LEN;
        wasm.rdpcontroller_share_clipboard_image(this.__wbg_ptr, ptr0, len0, width, height, ptr1, len1, ptr2, len2, ptr3, len3);
    }
    /**
     * Offer `text`, the local clipboard's, to the remote: the page's paste
     * event, before the paste chord's keys go (docs/design/2026-09-28-clipboard.md,
     * "From this computer to the remote"). **Offering is sending**: grd
     * fetches an offered text as soon as its list arrives, not at a paste,
     * so the page offers only what the user pasted.
     *
     * Queued for the session task like every other event, on the one queue,
     * so an offer queued before a key reaches the wire before it. The text
     * is a `ClipboardText` from here on, which prints its length and never
     * itself. What became of it, `sent` or why not, comes back through
     * `onClipboard` as `{ kind: 'offer', outcome, bytes }`, and a refusal
     * never ends the session. wasm-bindgen copies the string into the
     * wasm's memory, which never shrinks, so the page holds a text to
     * `max_clipboard_text_bytes()` before it calls this (its `2 x (length +
     * 1)` bound); core holds it to the cap again, by its own rule.
     * @param {string} text
     */
    share_clipboard_text(text) {
        const ptr0 = passStringToWasm0(text, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
        const len0 = WASM_VECTOR_LEN;
        wasm.rdpcontroller_share_clipboard_text(this.__wbg_ptr, ptr0, len0);
    }
    /**
     * Tell the server the client's lock-key state: bit 0 Scroll Lock,
     * bit 1 Num Lock, bit 2 Caps Lock (`TS_SYNC_EVENT`).
     * @param {number} flags
     */
    sync(flags) {
        wasm.rdpcontroller_sync(this.__wbg_ptr, flags);
    }
    /**
     * Press (`down`) or release a character, one UTF-16 code unit, as a
     * Unicode keyboard event: a phone's keyboard's characters, whose keys
     * the page cannot know. A server that takes none is sent nothing, and
     * the session says so once in its log.
     * @param {number} code
     * @param {boolean} down
     */
    unicode_key(code, down) {
        wasm.rdpcontroller_unicode_key(this.__wbg_ptr, code, down);
    }
}
if (Symbol.dispose) RdpController.prototype[Symbol.dispose] = RdpController.prototype.free;

/**
 * The size of `text` as the clipboard's CF_UNICODETEXT carries it, which
 * is what [`max_clipboard_text_bytes`] holds a text to: core's rule,
 * `unicode_text_len`, so the page measures an offer as core will and keeps
 * no size rule of its own (CLAUDE.md, "A parser of wire data exists
 * once"). UTF-16, a CR before every LF not already after one, the text cut
 * at its first U+0000, and the closing NUL. The page calls it only for a
 * text within its `2 x (length + 1)` bound, since the string is copied
 * into the wasm's memory, which never shrinks.
 * @param {string} text
 * @returns {number}
 */
export function clipboard_text_bytes(text) {
    const ptr0 = passStringToWasm0(text, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
    const len0 = WASM_VECTOR_LEN;
    const ret = wasm.clipboard_text_bytes(ptr0, len0);
    return ret >>> 0;
}

/**
 * Connect to an RDP host through the proxy.
 *
 * Waits for the first login sequence to complete before resolving. If the
 * server later sends a Server Redirection PDU, the spawned task follows it
 * internally (a new WebSocket to the same proxy URL, a fresh login with the
 * redirect's credentials and routing token) while keeping the same input
 * channel and JS callbacks, and reports the transitions through `on_status`.
 * `on_resize(width, height, parts)` reports a server-side desktop size
 * change (ResetGraphics) before the first frame at the new size, so the page
 * sets the canvas size and restarts its decoder; `parts` is each monitor's
 * part of that desktop. Without `monitors` those are the server's monitors,
 * one each and never `null`; with them, one per monitor asked for, `null`
 * for one the server did not serve (see [`session::Callbacks::on_resize`]).
 * `on_status(state, detail)` is called with ("connected", ""),
 * ("redirecting", host), ("stage", name), ("audio", "agreed") and ("audio",
 * "none"), and ("closed", reason, status). The audio pair says whether an
 * audio format is agreed with the server now (core's
 * `RdpEvent::AudioAgreed`, [`events::audio_status`]), only when that
 * changes: each login, a redirect's included, starts with none agreed and
 * unsaid, so the page draws its speaker on only after "agreed", never from
 * `audio` alone (R3-11). `reason` is empty only when the returned
 * `RdpController` was freed (a user disconnect) and every other end of the
 * task names its cause (see `TaskEnd::reason`), and `status` is `{ kind,
 * code, reason }`, the kind of end the page reads its reconnect rule from
 * (`deliver::notify_closed`, `events::EndStatus`; D-7 in
 * docs/audit/2026-10-30-full-review/).
 *
 * From JavaScript this is `await connect({ url, domain, user, password,
 * width, height, audio, scale, monitors, rejoin, clipboard,
 * clipboardControls, onBitmap, onH264, onAudio, onPointerHide,
 * onPointerCached, onPointerUpdate, onResize, onStatus, onClipboard })` —
 * one object, every key but `monitors` and `rejoin` required, read by
 * [`options::ConnectOptions::from_js`]. It was
 * sixteen positional arguments until 2026-09-22, eight of them functions in
 * a row that nothing could tell apart: names make a swapped pair impossible
 * rather than merely unlikely. The nine callbacks are the fields of
 * [`session::Callbacks`], each documented there with the arguments it is
 * called with. `url` is the page's own
 * `ws(s)://…/ws?target=host:port`; `width` and `height` are the desktop
 * size to ask the server for, in the display's own pixels. `scale` is that
 * display's pixel ratio as a percentage -- 200 on a Retina screen, 100 or 0
 * on an ordinary one, any whole number a `u32` holds, and above 500 asks
 * for 500% (see [`login::login_scale`]) -- and is what stops a desktop of
 * twice the pixels arriving at half the apparent size. It goes out in the
 * login block, so the first frame is already right; the same pair can be
 * changed later over MS-RDPEDISP. `audio` decides whether the session asks for
 * sound at all: `false` names neither audio channel, which is what stops a
 * server capturing the session's audio for a page that will not play it
 * (see `LoginOptions::audio`). It cannot be changed once the session is up,
 * because the channels are negotiated during login. `password` stays in wasm memory for the
 * life of the session, since a redirected reconnect logs in again.
 *
 * `clipboard` is `'off'`, which names no clipboard channel at all, or the
 * way text may cross, `'both'`, `'to-remote'`, `'to-local'` or `'paused'`
 * (the channel, nothing crossing it); like `audio`
 * it is fixed at login, though the direction can change mid-session
 * (`RdpController.set_clipboard_direction`). `clipboardControls` is which
 * control characters a remote text loses before `onClipboard` sees it,
 * `'strip'`, `'strip-bidi'` or `'keep'`, spelled as core's
 * `ClipboardControls` spells them, and is required with the clipboard off
 * too, where it does nothing, so a stored mode is never dropped by a key
 * left out (docs/design/2026-09-28-clipboard.md, "wasm"). Images cross
 * under the same switch and direction, never the control characters: a
 * session sharing the clipboard asks core for them, `onClipboard` gets a
 * remote image as `{ kind: 'image', format, bytes, width, height }` with
 * `png`, `rgba`, `jpeg` or `gif` as fresh JS arrays, and the page offers
 * one with `RdpController.share_clipboard_image`, with the pasted file's
 * own type and bytes when it was a JPEG or GIF, held to
 * [`max_clipboard_image_bytes`] (docs/design/2026-10-17-clipboard-images.md,
 * D6). What the remote clipboard holds reaches `onClipboard` too, as `{
 * kind: 'remote-copy', text, image, files, other }` for every list the
 * server announces, fetched or not, and the server's answer to the page's
 * latest offer as `{ kind: 'offer-answered', ok }`, booleans all
 * (docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 3). A
 * server clipboard that starts over, Monitor Ready again as a restarted
 * rdpclip.exe sends it, forgets that offer and the requests for its files
 * waiting on the page, and says so as `{ kind: 'offer-dropped' }` (Q2-10 of
 * docs/audit/2026-11-06-release-review/). The page empties the remote
 * clipboard with `RdpController.clear_remote_clipboard()`, an offer of the
 * empty text reported as `{ kind: 'offer', outcome, ..., clear: true }`
 * (docs/design/2026-10-24-file-transfer-settings.md, 4).
 *
 * `rejoin`, when given (`null` and `undefined` are absent), is a
 * `Uint8Array`: the routing token of a session the page lost, as
 * `RdpController.rejoin_token()` handed it over when that session ended.
 * The first login then carries it in place of the user's cookie, with the
 * person's own credential over CredSSP and no RDSTLS (`LoginOptions::rejoin`),
 * and grd hands that session straight back, with no greeter
 * (docs/design/2026-10-21-rejoin-after-a-drop.md, D4). It must be at least
 * one byte and no more than an X.224 Connection Request can carry; anything
 * else is a connect-time error naming `rejoin`. The console's opening line
 * says the connect rejoins, never the token.
 *
 * `monitors`, when given, is an array of `{ left, top, width, height,
 * primary, scale }`: where each remote monitor is relative to the primary's
 * corner and how big, in device pixels, and its display's ratio as a percent
 * like `scale` (0 or absent for none). It goes out at login, and again at
 * every redirected login, and it replaces `width`, `height` and `scale`,
 * which are still required and are not used: the desktop asked for is the
 * monitors' union, at the primary's scale. Two or more are sent as Client
 * Monitor Data only to a server whose RDP_NEG_RSP has
 * EXTENDED_CLIENT_DATA_SUPPORTED, since that block "MUST NOT be sent"
 * otherwise (MS-RDPBCGR 2.2.1.3.6); any other server is asked for the
 * primary alone. One is sent as the single desktop it is, so its login
 * block is the one that desktop always sent. See
 * [`login::LoginRequest::session_login`].
 *
 * The promise resolves once the *first* login has finished and the session
 * is waiting on the server or the page, not once the session ends:
 * everything after that is reported through `on_status`. A session that
 * ends before it ever waits, its end in the same websocket message as the
 * login's last PDU, is no live session: the promise rejects with the end's
 * text, the one `on_status("closed", ..)` has just given, as for a login
 * that failed (`session::run`, R2-01 in
 * docs/audit/2026-11-06-release-review/). The
 * `RdpController` it resolves to must be freed (`controller.free()`) to
 * end the session; dropping the reference without freeing it leaves the
 * task running and the WebSocket open.
 *
 * `signal`, when given (`null` and `undefined` are absent), is the
 * attempt's `AbortSignal`: aborted, by the page's Cancel or a newer
 * Connect, it ends the attempt wherever it is, the socket's open or the
 * first login, closing the socket, and the promise rejects with
 * [`CANCELLED`] once the socket is closed (`cancel`, COR-002). Without
 * one the attempt runs to its end, as every attempt did before the key.
 *
 * No example here: every line of this crosses into JS, and a `js_sys` call
 * on a native target aborts the process, so a doctest could not run.
 * `static/index.html` is the worked example.
 *
 * # Errors
 *
 * A string `JsValue` for the page to show, except where noted: the options
 * object was missing a key, or had one of the wrong type or out of range,
 * and the message names it; `monitors` was not a layout MS-RDPBCGR
 * 2.2.1.3.6 allows, which is found before any socket opens; the
 * WebSocket would not open inside [`remo_core::CONNECT_TIMEOUT`] or failed
 * before it opened (a `DOMException` here, when the URL itself is the
 * problem); the login failed, with core's own message; the session ended
 * before it ever waited, with the end's text; the page aborted
 * `signal` ([`CANCELLED`]); or the session task was dropped before it
 * answered, which should not happen and is reported rather than hidden.
 * A `connect` that returns an error has already closed its socket.
 * @param {any} options
 * @returns {Promise<RdpController>}
 */
export function connect(options) {
    const ret = wasm.connect(options);
    return ret;
}

/**
 * The console's level, as `?log=` set it at start-up: `"off"`, `"error"`,
 * `"warn"`, `"info"`, `"debug"` or `"trace"`. The page writes its own lines
 * to the console at that level too, and to Debug whatever it is
 * (`docs/design/2026-10-29-one-log.md`), so `?log=` is read once, here.
 * @returns {string}
 */
export function console_level() {
    let deferred1_0;
    let deferred1_1;
    try {
        const ret = wasm.console_level();
        deferred1_0 = ret[0];
        deferred1_1 = ret[1];
        return getStringFromWasm0(ret[0], ret[1]);
    } finally {
        wasm.__wbindgen_free(deferred1_0, deferred1_1, 1);
    }
}

/**
 * The desktop, in device pixels, that a `width` x `height` desktop in CSS
 * px is at `ratio`, the page's `devicePixelRatio` as it reads it: `{ width,
 * height, scale }`, `scale` a percent and 100 for none, as `connect()`'s
 * `scale` and `request_desktop_size`'s third argument take one. Core's
 * rule, rounded to the nearest device pixel; the page's floor, ceiling and
 * even sides go on top of it ([`canvas::desktop_pixels`]; R2 and R4 of
 * `docs/design/2026-10-02-page-geometry-onto-core.md`).
 *
 * # Errors
 *
 * A string naming `width` or `height` when it is not a whole number of CSS
 * px.
 * @param {number} width
 * @param {number} height
 * @param {number} ratio
 * @returns {object}
 */
export function desktop_pixels(width, height, ratio) {
    const ret = wasm.desktop_pixels(width, height, ratio);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * The desktop the layout `monitors` makes, `{ width, height, parts }`: the
 * union's size, and each monitor's part of it as a server that honours the
 * layout serves it, an array in `onResize`'s shape
 * ([`canvas::layout_desktop`]). `monitors` is an array like `connect()`'s,
 * read by the same reader.
 *
 * # Errors
 *
 * A string naming `monitors`, or the entry or key of it, that is not a
 * monitor (`options::monitor_requests`), or saying which rule of
 * MS-RDPBCGR 2.2.1.3.6 the layout breaks.
 * @param {any} monitors
 * @returns {object}
 */
export function layout_desktop(monitors) {
    const ret = wasm.layout_desktop(monitors);
    if (ret[2]) {
        throw takeFromExternrefTable0(ret[1]);
    }
    return takeFromExternrefTable0(ret[0]);
}

/**
 * The most files one clipboard list may hold either way, core's
 * `MAX_CLIPBOARD_FILES` (1024): the page refuses a larger paste or drop
 * before the wasm sees it (docs/design/2026-10-22-files-through-the-clipboard.md, 4).
 * @returns {number}
 */
export function max_clipboard_files() {
    const ret = wasm.max_clipboard_files();
    return ret >>> 0;
}

/**
 * The image clipboard's cap each way, core's `MAX_CLIPBOARD_IMAGE_BYTES`
 * (32 MiB): the page refuses a pasted image whose PNG or `width × height ×
 * 4` pixels exceed it before the wasm sees it, and a remote image past it
 * is not copied (D4 and D7 of docs/design/2026-10-17-clipboard-images.md).
 * @returns {number}
 */
export function max_clipboard_image_bytes() {
    const ret = wasm.max_clipboard_image_bytes();
    return ret >>> 0;
}

/**
 * The clipboard's cap each way, core's `MAX_CLIPBOARD_TEXT_BYTES` (1 MiB):
 * an offer past it is refused as too large, and a remote copy past it is
 * not copied.
 * @returns {number}
 */
export function max_clipboard_text_bytes() {
    const ret = wasm.max_clipboard_text_bytes();
    return ret >>> 0;
}

/**
 * The most bytes one range of a file carries either way, core's
 * `MAX_FILE_RANGE_BYTES` (1 MiB): what `RdpController.fetch_file_range`'s
 * `length` is held to (decision 5), and the most a `file-range` event
 * ever asks the page for, since core FAILs a server's request for more.
 * @returns {number}
 */
export function max_file_range_bytes() {
    const ret = wasm.max_file_range_bytes();
    return ret >>> 0;
}

/**
 * Hands the page every log record of `remo_core`, `remo_tls` and
 * `remo_wasm` at `debug` or above, and the proxy's step lines, for the
 * card's Details (`docs/design/2026-10-19-connect-details.md`). Called once,
 * at start-up.
 *
 * `sink` is called as `sink(level, source, text)`: `level` is `"error"`,
 * `"warn"`, `"info"` or `"debug"`, never `trace`; `source` is `"core"`,
 * `"tls"`, `"wasm"` or `"proxy"`; `text` is the record's message, its
 * control characters but LF and TAB escaped. A sink that throws is
 * ignored. While one is set the log facade formats `debug` records
 * whatever `?log=` says; the console still shows only what `?log=` asks
 * for.
 *
 * # Errors
 *
 * A string when `sink` is neither a function nor `null` or `undefined`,
 * which remove the sink.
 * @param {any} sink
 */
export function set_step_sink(sink) {
    const ret = wasm.set_step_sink(sink);
    if (ret[1]) {
        throw takeFromExternrefTable0(ret[0]);
    }
}

/**
 * Runs once, from the page's `init()`, before anything calls [`connect`].
 *
 * Not named `main`: `#[wasm_bindgen(start)]` exports the function under its
 * Rust name, and a `main` export from this rlib collides with the one every
 * `wasm-bindgen-test` harness exports, which made the crate impossible to
 * test in a browser. The page never names it -- `init()` calls the start
 * function for you -- so the name is ours to choose.
 *
 * The panic hook goes in first, so a panic anywhere after it closes every
 * socket and says where it happened ([`panic_hook`], R1-56);
 * `tests/panic_hook.rs` holds it there.
 */
export function start() {
    wasm.start();
}
function __wbg_get_imports() {
    const import0 = {
        __proto__: null,
        __wbg___wbindgen_boolean_get_5b446f51afd21013: function(arg0) {
            const v = arg0;
            const ret = typeof(v) === 'boolean' ? v : undefined;
            return isLikeNone(ret) ? 0xFFFFFF : ret ? 1 : 0;
        },
        __wbg___wbindgen_debug_string_4687d8d8c2017d52: function(arg0, arg1) {
            const ret = debugString(arg1);
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg___wbindgen_is_function_1f9d30630b8b1d3d: function(arg0) {
            const ret = typeof(arg0) === 'function';
            return ret;
        },
        __wbg___wbindgen_is_null_e343b7d08827ba72: function(arg0) {
            const ret = arg0 === null;
            return ret;
        },
        __wbg___wbindgen_is_object_3c45d4f2dde4e749: function(arg0) {
            const val = arg0;
            const ret = typeof(val) === 'object' && val !== null;
            return ret;
        },
        __wbg___wbindgen_is_string_90b56bc79aad6f6c: function(arg0) {
            const ret = typeof(arg0) === 'string';
            return ret;
        },
        __wbg___wbindgen_is_undefined_8865fb403f8fe9d8: function(arg0) {
            const ret = arg0 === undefined;
            return ret;
        },
        __wbg___wbindgen_jsval_eq_02babf21faa37971: function(arg0, arg1) {
            const ret = arg0 === arg1;
            return ret;
        },
        __wbg___wbindgen_memory_caa4a6165639c8b5: function() {
            const ret = wasm.memory;
            return ret;
        },
        __wbg___wbindgen_number_get_2e0e7dee9f701a71: function(arg0, arg1) {
            const obj = arg1;
            const ret = typeof(obj) === 'number' ? obj : undefined;
            getDataViewMemory0().setFloat64(arg0 + 8 * 1, isLikeNone(ret) ? 0 : ret, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, !isLikeNone(ret), true);
        },
        __wbg___wbindgen_string_get_0380ccaa2f57f0d9: function(arg0, arg1) {
            const obj = arg1;
            const ret = typeof(obj) === 'string' ? obj : undefined;
            var ptr1 = isLikeNone(ret) ? 0 : passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            var len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg___wbindgen_throw_41e9ee4f547fc59a: function(arg0, arg1) {
            throw new Error(getStringFromWasm0(arg0, arg1));
        },
        __wbg__wbg_cb_unref_dcc1a90847f04c41: function(arg0) {
            arg0._wbg_cb_unref();
        },
        __wbg_aborted_5b2b5f06b5e59fde: function(arg0) {
            const ret = arg0.aborted;
            return ret;
        },
        __wbg_buffer_56ec2905a66f58b9: function(arg0) {
            const ret = arg0.buffer;
            return ret;
        },
        __wbg_buffer_7afc7cca4d0cf036: function(arg0) {
            const ret = arg0.buffer;
            return ret;
        },
        __wbg_buffer_f5b59f50eaf8375a: function(arg0) {
            const ret = arg0.buffer;
            return ret;
        },
        __wbg_call_01721c8c75200a10: function() { return handleError(function (arg0, arg1, arg2, arg3, arg4, arg5) {
            const ret = arg0.call(arg1, arg2, arg3, arg4, arg5);
            return ret;
        }, arguments); },
        __wbg_call_1875a20c43a36133: function() { return handleError(function (arg0, arg1, arg2, arg3) {
            const ret = arg0.call(arg1, arg2, arg3);
            return ret;
        }, arguments); },
        __wbg_call_187d372bd5fdd4aa: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = arg0.call(arg1, arg2);
            return ret;
        }, arguments); },
        __wbg_call_3f6c483e120545d4: function() { return handleError(function (arg0, arg1, arg2, arg3, arg4, arg5, arg6) {
            const ret = arg0.call(arg1, arg2, arg3, arg4, arg5, arg6);
            return ret;
        }, arguments); },
        __wbg_call_6137034ef55c9d0f: function() { return handleError(function (arg0, arg1) {
            const ret = arg0.call(arg1);
            return ret;
        }, arguments); },
        __wbg_call_939a2607c4484b0b: function() { return handleError(function (arg0, arg1, arg2, arg3, arg4) {
            const ret = arg0.call(arg1, arg2, arg3, arg4);
            return ret;
        }, arguments); },
        __wbg_close_d3ed56b5763be5ae: function() { return handleError(function (arg0) {
            arg0.close();
        }, arguments); },
        __wbg_code_4cb6dbcfceec1eac: function(arg0) {
            const ret = arg0.code;
            return ret;
        },
        __wbg_crypto_38df2bab126b63dc: function(arg0) {
            const ret = arg0.crypto;
            return ret;
        },
        __wbg_data_522f7abc70721269: function(arg0) {
            const ret = arg0.data;
            return ret;
        },
        __wbg_debug_52bda05ddf50b736: function(arg0) {
            console.debug(arg0);
        },
        __wbg_error_c9cf3fc2064683a9: function(arg0) {
            console.error(arg0);
        },
        __wbg_getRandomValues_436a51d0629d84e1: function() { return handleError(function (arg0, arg1) {
            globalThis.crypto.getRandomValues(getArrayU8FromWasm0(arg0, arg1));
        }, arguments); },
        __wbg_getRandomValues_c44a50d8cfdaebeb: function() { return handleError(function (arg0, arg1) {
            arg0.getRandomValues(arg1);
        }, arguments); },
        __wbg_get_31af05bd4842a84f: function() { return handleError(function (arg0, arg1) {
            const ret = Reflect.get(arg0, arg1);
            return ret;
        }, arguments); },
        __wbg_get_unchecked_288889d017702237: function(arg0, arg1) {
            const ret = arg0[arg1 >>> 0];
            return ret;
        },
        __wbg_info_26925f73a2eee895: function(arg0) {
            console.info(arg0);
        },
        __wbg_instanceof_AbortSignal_9e9027d7779780f0: function(arg0) {
            let result;
            try {
                result = arg0 instanceof AbortSignal;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_ArrayBuffer_a99f175873e5d9b8: function(arg0) {
            let result;
            try {
                result = arg0 instanceof ArrayBuffer;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_Error_80a725f81f2e102d: function(arg0) {
            let result;
            try {
                result = arg0 instanceof Error;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_Uint8Array_828cef2aaacafc31: function(arg0) {
            let result;
            try {
                result = arg0 instanceof Uint8Array;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_Uint8ClampedArray_ae70cf3ae1cd285f: function(arg0) {
            let result;
            try {
                result = arg0 instanceof Uint8ClampedArray;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_Window_82d71df4eddf88bc: function(arg0) {
            let result;
            try {
                result = arg0 instanceof Window;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_isArray_e15a2ff68ffdbef2: function(arg0) {
            const ret = Array.isArray(arg0);
            return ret;
        },
        __wbg_keys_440be172f17c0265: function(arg0) {
            const ret = Object.keys(arg0);
            return ret;
        },
        __wbg_length_7f3c00c40364105e: function(arg0) {
            const ret = arg0.length;
            return ret;
        },
        __wbg_length_b5d0ffc9b832763b: function(arg0) {
            const ret = arg0.length;
            return ret;
        },
        __wbg_length_d4bdea10311bd9cf: function(arg0) {
            const ret = arg0.length;
            return ret;
        },
        __wbg_location_9c46e8ada95d3174: function(arg0) {
            const ret = arg0.location;
            return ret;
        },
        __wbg_log_17c30ef363c61cf4: function(arg0) {
            console.log(arg0);
        },
        __wbg_message_5f8387f0c32b90a7: function(arg0) {
            const ret = arg0.message;
            return ret;
        },
        __wbg_msCrypto_bd5a034af96bcba6: function(arg0) {
            const ret = arg0.msCrypto;
            return ret;
        },
        __wbg_name_e2eac7cdfa054f65: function(arg0) {
            const ret = arg0.name;
            return ret;
        },
        __wbg_new_1dbf7428bba60a42: function(arg0) {
            const ret = new Uint8Array(arg0);
            return ret;
        },
        __wbg_new_4059fb0406225e04: function() { return handleError(function (arg0, arg1) {
            const ret = new WebSocket(getStringFromWasm0(arg0, arg1));
            return ret;
        }, arguments); },
        __wbg_new_5502aad30c185fc8: function(arg0, arg1) {
            try {
                var state0 = {a: arg0, b: arg1};
                var cb0 = (arg0, arg1) => {
                    const a = state0.a;
                    state0.a = 0;
                    try {
                        return wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___js_sys_786615d7daaf6773___Function_fn_wasm_bindgen_171bff34c7c988dc___JsValue_____wasm_bindgen_171bff34c7c988dc___sys__Undefined___js_sys_786615d7daaf6773___Function_fn_wasm_bindgen_171bff34c7c988dc___JsValue_____wasm_bindgen_171bff34c7c988dc___sys__Undefined_______true_(a, state0.b, arg0, arg1);
                    } finally {
                        state0.a = a;
                    }
                };
                const ret = new Promise(cb0);
                return ret;
            } finally {
                state0.a = 0;
            }
        },
        __wbg_new_617a8cdb8bb1130e: function() {
            const ret = new Object();
            return ret;
        },
        __wbg_new_ee2291f50781bf1d: function() {
            const ret = new Array();
            return ret;
        },
        __wbg_new_from_slice_9a868026ffa4208a: function(arg0, arg1) {
            const ret = new Uint8Array(getArrayU8FromWasm0(arg0, arg1));
            return ret;
        },
        __wbg_new_from_slice_f3c12fffea516829: function(arg0, arg1) {
            const ret = new Uint8ClampedArray(getArrayU8FromWasm0(arg0, arg1));
            return ret;
        },
        __wbg_new_typed_b01cb72a8af741a3: function(arg0, arg1) {
            try {
                var state0 = {a: arg0, b: arg1};
                var cb0 = (arg0, arg1) => {
                    const a = state0.a;
                    state0.a = 0;
                    try {
                        return wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___js_sys_786615d7daaf6773___Function_fn_wasm_bindgen_171bff34c7c988dc___JsValue_____wasm_bindgen_171bff34c7c988dc___sys__Undefined___js_sys_786615d7daaf6773___Function_fn_wasm_bindgen_171bff34c7c988dc___JsValue_____wasm_bindgen_171bff34c7c988dc___sys__Undefined_______true_(a, state0.b, arg0, arg1);
                    } finally {
                        state0.a = a;
                    }
                };
                const ret = new Promise(cb0);
                return ret;
            } finally {
                state0.a = 0;
            }
        },
        __wbg_new_with_length_3da0ad195f6f63ba: function(arg0) {
            const ret = new Uint8Array(arg0 >>> 0);
            return ret;
        },
        __wbg_new_with_u8_clamped_array_and_sh_af3f0dee40638e18: function() { return handleError(function (arg0, arg1, arg2, arg3) {
            const ret = new ImageData(getClampedArrayU8FromWasm0(arg0, arg1), arg2 >>> 0, arg3 >>> 0);
            return ret;
        }, arguments); },
        __wbg_node_84ea875411254db1: function(arg0) {
            const ret = arg0.node;
            return ret;
        },
        __wbg_now_aa4ccb83129e9e55: function() {
            const ret = Date.now();
            return ret;
        },
        __wbg_now_e7c6795a7f81e10f: function(arg0) {
            const ret = arg0.now();
            return ret;
        },
        __wbg_performance_3fcf6e32a7e1ed0a: function(arg0) {
            const ret = arg0.performance;
            return ret;
        },
        __wbg_process_44c7a14e11e9f69e: function(arg0) {
            const ret = arg0.process;
            return ret;
        },
        __wbg_prototypesetcall_0e2bc23e51b9fbd2: function(arg0, arg1, arg2) {
            Uint8ClampedArray.prototype.set.call(getArrayU8FromWasm0(arg0, arg1), arg2);
        },
        __wbg_prototypesetcall_bc27214492979395: function(arg0, arg1, arg2) {
            Uint8Array.prototype.set.call(getArrayU8FromWasm0(arg0, arg1), arg2);
        },
        __wbg_push_2baf45db356cf468: function(arg0, arg1) {
            const ret = arg0.push(arg1);
            return ret;
        },
        __wbg_queueMicrotask_9833f9a49df95a49: function(arg0) {
            const ret = arg0.queueMicrotask;
            return ret;
        },
        __wbg_queueMicrotask_a72f977e97f23c5f: function(arg0) {
            queueMicrotask(arg0);
        },
        __wbg_randomFillSync_6c25eac9869eb53c: function() { return handleError(function (arg0, arg1) {
            arg0.randomFillSync(arg1);
        }, arguments); },
        __wbg_rdpcontroller_new: function(arg0) {
            const ret = RdpController.__wrap(arg0);
            return ret;
        },
        __wbg_readyState_d8514376867e415b: function(arg0) {
            const ret = arg0.readyState;
            return ret;
        },
        __wbg_reason_832acaf5f4083b7b: function(arg0, arg1) {
            const ret = arg1.reason;
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg_require_b4edbdcf3e2a1ef0: function() { return handleError(function () {
            const ret = module.require;
            return ret;
        }, arguments); },
        __wbg_resolve_0076e10020304ede: function(arg0) {
            const ret = Promise.resolve(arg0);
            return ret;
        },
        __wbg_search_31c06ba77ebf51f4: function() { return handleError(function (arg0, arg1) {
            const ret = arg1.search;
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_malloc, wasm.__wbindgen_realloc);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        }, arguments); },
        __wbg_send_797960c7a6a0270d: function() { return handleError(function (arg0, arg1) {
            arg0.send(arg1);
        }, arguments); },
        __wbg_send_b5bdd806efe4baf6: function() { return handleError(function (arg0, arg1, arg2) {
            arg0.send(getStringFromWasm0(arg1, arg2));
        }, arguments); },
        __wbg_setTimeout_db7bbc18a17e152a: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = arg0.setTimeout(arg1, arg2);
            return ret;
        }, arguments); },
        __wbg_set_145a351398b48c65: function() { return handleError(function (arg0, arg1, arg2) {
            const ret = Reflect.set(arg0, arg1, arg2);
            return ret;
        }, arguments); },
        __wbg_set_binaryType_21835bf0df8f70aa: function(arg0, arg1) {
            arg0.binaryType = __wbindgen_enum_BinaryType[arg1];
        },
        __wbg_set_onabort_4012eb80a4981aea: function(arg0, arg1) {
            arg0.onabort = arg1;
        },
        __wbg_set_onclose_a84370531f3d2948: function(arg0, arg1) {
            arg0.onclose = arg1;
        },
        __wbg_set_onerror_94ee307653399172: function(arg0, arg1) {
            arg0.onerror = arg1;
        },
        __wbg_set_onmessage_cb6f77d2d8e0402a: function(arg0, arg1) {
            arg0.onmessage = arg1;
        },
        __wbg_set_onopen_c914147e8a2db4b0: function(arg0, arg1) {
            arg0.onopen = arg1;
        },
        __wbg_static_accessor_GLOBAL_266715b9d96ba635: function() {
            const ret = typeof global === 'undefined' ? null : global;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_static_accessor_GLOBAL_THIS_10fb7dc1ae063179: function() {
            const ret = typeof globalThis === 'undefined' ? null : globalThis;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_static_accessor_SELF_0b583911f537483a: function() {
            const ret = typeof self === 'undefined' ? null : self;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_static_accessor_WINDOW_d7f903d1508cbdc4: function() {
            const ret = typeof window === 'undefined' ? null : window;
            return isLikeNone(ret) ? 0 : addToExternrefTable0(ret);
        },
        __wbg_subarray_002b94d5e13d1411: function(arg0, arg1, arg2) {
            const ret = arg0.subarray(arg1 >>> 0, arg2 >>> 0);
            return ret;
        },
        __wbg_then_c949d5a25a4e78f8: function(arg0, arg1, arg2) {
            const ret = arg0.then(arg1, arg2);
            return ret;
        },
        __wbg_then_e71170d78fcf8954: function(arg0, arg1) {
            const ret = arg0.then(arg1);
            return ret;
        },
        __wbg_toString_0a6162345e699dea: function(arg0) {
            const ret = arg0.toString();
            return ret;
        },
        __wbg_versions_276b2795b1c6a219: function(arg0) {
            const ret = arg0.versions;
            return ret;
        },
        __wbg_warn_13abc63e0d4b3527: function(arg0) {
            console.warn(arg0);
        },
        __wbindgen_generic_0000000000000001: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [Externref], shim_idx: 120, ret: Unit, inner_ret: Some(Unit) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___wasm_bindgen_171bff34c7c988dc___JsValue______true_);
            return ret;
        },
        __wbindgen_generic_0000000000000002: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [Externref], shim_idx: 947, ret: Result(Unit), inner_ret: Some(Result(Unit)) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___wasm_bindgen_171bff34c7c988dc___JsValue__core_8e59e602a7da242___result__Result_____wasm_bindgen_171bff34c7c988dc___JsError___true_);
            return ret;
        },
        __wbindgen_generic_0000000000000003: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [NamedExternref("CloseEvent")], shim_idx: 120, ret: Unit, inner_ret: Some(Unit) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___wasm_bindgen_171bff34c7c988dc___JsValue______true__68);
            return ret;
        },
        __wbindgen_generic_0000000000000004: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [NamedExternref("MessageEvent")], shim_idx: 120, ret: Unit, inner_ret: Some(Unit) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___wasm_bindgen_171bff34c7c988dc___JsValue______true__69);
            return ret;
        },
        __wbindgen_generic_0000000000000005: function(arg0, arg1) {
            // Cast intrinsic for `Closure(Closure { owned: true, function: Function { arguments: [], shim_idx: 124, ret: Unit, inner_ret: Some(Unit) }, mutable: true }) -> Externref`.
            const ret = makeMutClosure(arg0, arg1, wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke_______true_);
            return ret;
        },
        __wbindgen_generic_0000000000000006: function(arg0) {
            // Cast intrinsic for `F64 -> Externref`.
            const ret = arg0;
            return ret;
        },
        __wbindgen_generic_0000000000000007: function(arg0, arg1) {
            // Cast intrinsic for `Ref(Slice(U8)) -> NamedExternref("Uint8Array")`.
            const ret = getArrayU8FromWasm0(arg0, arg1);
            return ret;
        },
        __wbindgen_generic_0000000000000008: function(arg0, arg1) {
            // Cast intrinsic for `Ref(String) -> Externref`.
            const ret = getStringFromWasm0(arg0, arg1);
            return ret;
        },
        __wbindgen_init_externref_table: function() {
            const table = wasm.__wbindgen_externrefs;
            const offset = table.grow(4);
            table.set(0, undefined);
            table.set(offset + 0, undefined);
            table.set(offset + 1, null);
            table.set(offset + 2, true);
            table.set(offset + 3, false);
        },
    };
    return {
        __proto__: null,
        "./rdp_wasm_bg.js": import0,
    };
}

function wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke_______true_(arg0, arg1) {
    wasm.wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke_______true_(arg0, arg1);
}

function wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___wasm_bindgen_171bff34c7c988dc___JsValue______true_(arg0, arg1, arg2) {
    wasm.wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___wasm_bindgen_171bff34c7c988dc___JsValue______true_(arg0, arg1, arg2);
}

function wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___wasm_bindgen_171bff34c7c988dc___JsValue______true__68(arg0, arg1, arg2) {
    wasm.wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___wasm_bindgen_171bff34c7c988dc___JsValue______true__68(arg0, arg1, arg2);
}

function wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___wasm_bindgen_171bff34c7c988dc___JsValue______true__69(arg0, arg1, arg2) {
    wasm.wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___wasm_bindgen_171bff34c7c988dc___JsValue______true__69(arg0, arg1, arg2);
}

function wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___wasm_bindgen_171bff34c7c988dc___JsValue__core_8e59e602a7da242___result__Result_____wasm_bindgen_171bff34c7c988dc___JsError___true_(arg0, arg1, arg2) {
    const ret = wasm.wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___wasm_bindgen_171bff34c7c988dc___JsValue__core_8e59e602a7da242___result__Result_____wasm_bindgen_171bff34c7c988dc___JsError___true_(arg0, arg1, arg2);
    if (ret[1]) {
        throw takeFromExternrefTable0(ret[0]);
    }
}

function wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___js_sys_786615d7daaf6773___Function_fn_wasm_bindgen_171bff34c7c988dc___JsValue_____wasm_bindgen_171bff34c7c988dc___sys__Undefined___js_sys_786615d7daaf6773___Function_fn_wasm_bindgen_171bff34c7c988dc___JsValue_____wasm_bindgen_171bff34c7c988dc___sys__Undefined_______true_(arg0, arg1, arg2, arg3) {
    wasm.wasm_bindgen_171bff34c7c988dc___convert__closures_____invoke___js_sys_786615d7daaf6773___Function_fn_wasm_bindgen_171bff34c7c988dc___JsValue_____wasm_bindgen_171bff34c7c988dc___sys__Undefined___js_sys_786615d7daaf6773___Function_fn_wasm_bindgen_171bff34c7c988dc___JsValue_____wasm_bindgen_171bff34c7c988dc___sys__Undefined_______true_(arg0, arg1, arg2, arg3);
}


const __wbindgen_enum_BinaryType = ["blob", "arraybuffer"];
const DeskFinalization = (typeof FinalizationRegistry === 'undefined')
    ? { register: () => {}, unregister: () => {} }
    : new FinalizationRegistry(ptr => wasm.__wbg_desk_free(ptr, 1));
const OneCanvasFinalization = (typeof FinalizationRegistry === 'undefined')
    ? { register: () => {}, unregister: () => {} }
    : new FinalizationRegistry(ptr => wasm.__wbg_onecanvas_free(ptr, 1));
const RdpControllerFinalization = (typeof FinalizationRegistry === 'undefined')
    ? { register: () => {}, unregister: () => {} }
    : new FinalizationRegistry(ptr => wasm.__wbg_rdpcontroller_free(ptr, 1));

function addToExternrefTable0(obj) {
    const idx = wasm.__externref_table_alloc();
    wasm.__wbindgen_externrefs.set(idx, obj);
    return idx;
}

const CLOSURE_DTORS = (typeof FinalizationRegistry === 'undefined')
    ? { register: () => {}, unregister: () => {} }
    : new FinalizationRegistry(state => wasm.__wbindgen_destroy_closure(state.a, state.b));

function debugString(val) {
    // primitive types
    const type = typeof val;
    if (type == 'number' || type == 'boolean' || val == null) {
        return  `${val}`;
    }
    if (type == 'string') {
        return `"${val}"`;
    }
    if (type == 'symbol') {
        const description = val.description;
        if (description == null) {
            return 'Symbol';
        } else {
            return `Symbol(${description})`;
        }
    }
    if (type == 'function') {
        const name = val.name;
        if (typeof name == 'string' && name.length > 0) {
            return `Function(${name})`;
        } else {
            return 'Function';
        }
    }
    // objects
    if (Array.isArray(val)) {
        const length = val.length;
        let debug = '[';
        if (length > 0) {
            debug += debugString(val[0]);
        }
        for(let i = 1; i < length; i++) {
            debug += ', ' + debugString(val[i]);
        }
        debug += ']';
        return debug;
    }
    // Test for built-in
    const builtInMatches = /\[object ([^\]]+)\]/.exec(toString.call(val));
    let className;
    if (builtInMatches && builtInMatches.length > 1) {
        className = builtInMatches[1];
    } else {
        // Failed to match the standard '[object ClassName]'
        return toString.call(val);
    }
    if (className == 'Object') {
        // we're a user defined class or Object
        // JSON.stringify avoids problems with cycles, and is generally much
        // easier than looping through ownProperties of `val`.
        try {
            return 'Object(' + JSON.stringify(val) + ')';
        } catch (_) {
            return 'Object';
        }
    }
    // errors
    if (val instanceof Error) {
        return `${val.name}: ${val.message}\n${val.stack}`;
    }
    // TODO we could test for more things here, like `Set`s and `Map`s.
    return className;
}

function getArrayU8FromWasm0(ptr, len) {
    ptr = ptr >>> 0;
    return getUint8ArrayMemory0().subarray(ptr / 1, ptr / 1 + len);
}

function getClampedArrayU8FromWasm0(ptr, len) {
    ptr = ptr >>> 0;
    return getUint8ClampedArrayMemory0().subarray(ptr / 1, ptr / 1 + len);
}

let cachedDataViewMemory0 = null;
function getDataViewMemory0() {
    if (cachedDataViewMemory0 === null || cachedDataViewMemory0.buffer.detached === true || (cachedDataViewMemory0.buffer.detached === undefined && cachedDataViewMemory0.buffer !== wasm.memory.buffer)) {
        cachedDataViewMemory0 = new DataView(wasm.memory.buffer);
    }
    return cachedDataViewMemory0;
}

function getStringFromWasm0(ptr, len) {
    return decodeText(ptr >>> 0, len);
}

let cachedUint8ArrayMemory0 = null;
function getUint8ArrayMemory0() {
    if (cachedUint8ArrayMemory0 === null || cachedUint8ArrayMemory0.byteLength === 0) {
        cachedUint8ArrayMemory0 = new Uint8Array(wasm.memory.buffer);
    }
    return cachedUint8ArrayMemory0;
}

let cachedUint8ClampedArrayMemory0 = null;
function getUint8ClampedArrayMemory0() {
    if (cachedUint8ClampedArrayMemory0 === null || cachedUint8ClampedArrayMemory0.byteLength === 0) {
        cachedUint8ClampedArrayMemory0 = new Uint8ClampedArray(wasm.memory.buffer);
    }
    return cachedUint8ClampedArrayMemory0;
}

function handleError(f, args) {
    try {
        return f.apply(this, args);
    } catch (e) {
        const idx = addToExternrefTable0(e);
        wasm.__wbindgen_exn_store(idx);
    }
}

function isLikeNone(x) {
    return x === undefined || x === null;
}

function makeMutClosure(arg0, arg1, f) {
    const state = { a: arg0, b: arg1, cnt: 1 };
    const real = (...args) => {

        // First up with a closure we increment the internal reference
        // count. This ensures that the Rust closure environment won't
        // be deallocated while we're invoking it.
        state.cnt++;
        const a = state.a;
        state.a = 0;
        try {
            return f(a, state.b, ...args);
        } finally {
            state.a = a;
            real._wbg_cb_unref();
        }
    };
    real._wbg_cb_unref = () => {
        if (--state.cnt === 0) {
            wasm.__wbindgen_destroy_closure(state.a, state.b);
            state.a = 0;
            CLOSURE_DTORS.unregister(state);
        }
    };
    CLOSURE_DTORS.register(real, state, state);
    return real;
}

function passArray8ToWasm0(arg, malloc) {
    const ptr = malloc(arg.length * 1, 1) >>> 0;
    getUint8ArrayMemory0().set(arg, ptr / 1);
    WASM_VECTOR_LEN = arg.length;
    return ptr;
}

function passStringToWasm0(arg, malloc, realloc) {
    if (realloc === undefined) {
        const buf = cachedTextEncoder.encode(arg);
        const ptr = malloc(buf.length, 1) >>> 0;
        getUint8ArrayMemory0().subarray(ptr, ptr + buf.length).set(buf);
        WASM_VECTOR_LEN = buf.length;
        return ptr;
    }

    let len = arg.length;
    let ptr = malloc(len, 1) >>> 0;

    const mem = getUint8ArrayMemory0();

    let offset = 0;

    for (; offset < len; offset++) {
        const code = arg.charCodeAt(offset);
        if (code > 0x7F) break;
        mem[ptr + offset] = code;
    }
    if (offset !== len) {
        if (offset !== 0) {
            arg = arg.slice(offset);
        }
        ptr = realloc(ptr, len, len = offset + arg.length * 3, 1) >>> 0;
        const view = getUint8ArrayMemory0().subarray(ptr + offset, ptr + len);
        const ret = cachedTextEncoder.encodeInto(arg, view);

        offset += ret.written;
        ptr = realloc(ptr, len, offset, 1) >>> 0;
    }

    WASM_VECTOR_LEN = offset;
    return ptr;
}

function takeFromExternrefTable0(idx) {
    const value = wasm.__wbindgen_externrefs.get(idx);
    wasm.__externref_table_dealloc(idx);
    return value;
}

let cachedTextDecoder = new TextDecoder('utf-8', { ignoreBOM: true, fatal: true });
cachedTextDecoder.decode();
const MAX_SAFARI_DECODE_BYTES = 2146435072;
let numBytesDecoded = 0;
function decodeText(ptr, len) {
    numBytesDecoded += len;
    if (numBytesDecoded >= MAX_SAFARI_DECODE_BYTES) {
        cachedTextDecoder = new TextDecoder('utf-8', { ignoreBOM: true, fatal: true });
        cachedTextDecoder.decode();
        numBytesDecoded = len;
    }
    return cachedTextDecoder.decode(getUint8ArrayMemory0().subarray(ptr, ptr + len));
}

const cachedTextEncoder = new TextEncoder();

if (!('encodeInto' in cachedTextEncoder)) {
    cachedTextEncoder.encodeInto = function (arg, view) {
        const buf = cachedTextEncoder.encode(arg);
        view.set(buf);
        return {
            read: arg.length,
            written: buf.length
        };
    };
}

let WASM_VECTOR_LEN = 0;

let wasmModule, wasmInstance, wasm;
function __wbg_finalize_init(instance, module) {
    wasmInstance = instance;
    wasm = instance.exports;
    wasmModule = module;
    cachedDataViewMemory0 = null;
    cachedUint8ArrayMemory0 = null;
    cachedUint8ClampedArrayMemory0 = null;
    wasm.__wbindgen_start();
    return wasm;
}

async function __wbg_load(module, imports) {
    if (typeof Response === 'function' && module instanceof Response) {
        if (!module.ok) {
            throw new Error(`failed to fetch Wasm: ${module.status} ${module.statusText} fetching '${module.url}'`);
        }

        if (typeof WebAssembly.instantiateStreaming === 'function') {
            try {
                return await WebAssembly.instantiateStreaming(module, imports);
            } catch (e) {
                const validResponse = expectedResponseType(module.type);

                if (validResponse && module.headers.get('Content-Type') !== 'application/wasm') {
                    console.warn("`WebAssembly.instantiateStreaming` failed because your server does not serve Wasm with `application/wasm` MIME type. Falling back to `WebAssembly.instantiate` which is slower. Original error:\n", e);

                } else { throw e; }
            }
        }

        const bytes = await module.arrayBuffer();
        return await WebAssembly.instantiate(bytes, imports);
    } else {
        const instance = await WebAssembly.instantiate(module, imports);

        if (instance instanceof WebAssembly.Instance) {
            return { instance, module };
        } else {
            return instance;
        }
    }

    function expectedResponseType(type) {
        switch (type) {
            case 'basic': case 'cors': case 'default': return true;
        }
        return false;
    }
}

function initSync(module) {
    if (wasm !== undefined) return wasm;


    if (module !== undefined) {
        if (Object.getPrototypeOf(module) === Object.prototype) {
            ({module} = module)
        } else {
            console.warn('using deprecated parameters for `initSync()`; pass a single object instead')
        }
    }

    const imports = __wbg_get_imports();
    if (!(module instanceof WebAssembly.Module)) {
        module = new WebAssembly.Module(module);
    }
    const instance = new WebAssembly.Instance(module, imports);
    return __wbg_finalize_init(instance, module);
}

async function __wbg_init(module_or_path) {
    if (wasm !== undefined) return wasm;


    if (module_or_path !== undefined) {
        if (Object.getPrototypeOf(module_or_path) === Object.prototype) {
            ({module_or_path} = module_or_path)
        } else {
            console.warn('using deprecated parameters for the initialization function; pass a single object instead')
        }
    }

    if (module_or_path === undefined) {
        module_or_path = new URL('rdp_wasm_bg.wasm', import.meta.url);
    }
    const imports = __wbg_get_imports();

    if (typeof module_or_path === 'string' || (typeof Request === 'function' && module_or_path instanceof Request) || (typeof URL === 'function' && module_or_path instanceof URL)) {
        module_or_path = fetch(module_or_path);
    }

    const { instance, module } = await __wbg_load(await module_or_path, imports);

    return __wbg_finalize_init(instance, module);
}

export { initSync, __wbg_init as default };
