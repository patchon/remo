//! Display geometry a frontend needs and the wire does not define: how a
//! window's size becomes a desktop in device pixels, which remote monitors a
//! set of local displays asks for, which part of the served desktop each
//! window draws, where on that desktop a pointer event lands
//! ([`monitors::desktop_point`]), and at what scale a server's pointer image
//! is shown.
//!
//! None of it touches a window system. The page measures its windows and
//! displays (`devicePixelRatio`, `getScreenDetails()`) and hands the numbers
//! through the wasm to the functions here, so that the rules exist once: two
//! copies of the same geometry drift apart the way two copies of a wire
//! parser did (see the X.509 walker in `remo-spki`).
//!
//! Three spaces meet in it. **Window coordinates** are what the local system
//! positions windows in: points on macOS, CSS pixels in a browser. **Device
//! pixels** are what the display has, [`dpi::PixelRatio`] times as many. The
//! **desktop** is the server's, in the device pixels the client asked for.

pub mod dpi;
pub mod monitors;
pub mod pointer;
