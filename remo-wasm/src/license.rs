//! The browser's end of Remote Desktop licensing
//! (docs/design/2026-12-28-remote-desktop-licensing.md): what a server says
//! of a licence, handed to the page's `onLicense`, and the licences the page
//! keeps, read back.
//!
//! A licence is this browser's identity to a company's licence server. The
//! page stores its bytes and reads nothing of them: which one a new licence
//! takes the place of is core's to say (`License::kept_with`), through
//! [`licenses_kept`].

use crate::deliver::set;
use js_sys::{Array, Function, Object, Uint8Array};
use remo_core::{License, LicenseNews};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};

/// The licences among `held`, an array of `Uint8Array`s: anything else in it,
/// and bytes that are no licence, is left out.
pub(crate) fn licenses_of(held: &Array) -> Vec<License> {
    held.iter()
        .filter_map(|v| v.dyn_ref::<Uint8Array>().map(Uint8Array::to_vec))
        .filter_map(License::from_bytes)
        .collect()
}

/// The licences for the page to store once `issued` came by `onLicense`, of
/// those it has stored, `held`: the new one last, in the place of the one for
/// its product and issuer (MS-RDPELE 3.3.5.6), the oldest left out past
/// core's `MAX_LICENSES`. Arrays of `Uint8Array`s both.
#[wasm_bindgen]
pub fn licenses_kept(held: &Array, issued: &Uint8Array) -> Array {
    let held = licenses_of(held);
    let kept = match License::from_bytes(issued.to_vec()) {
        Some(license) => license.kept_with(held),
        None => held,
    };
    kept.iter()
        .map(|license| JsValue::from(Uint8Array::from(license.as_bytes())))
        .collect()
}

/// Hand `news` to `onLicense` as the contract's object.
pub(crate) fn deliver_license(callback: &Function, news: &LicenseNews) {
    let event = Object::new();
    match news {
        LicenseNews::Asked => set(&event, "kind", &JsValue::from_str("asked")),
        LicenseNews::Issued(license) => {
            set(&event, "kind", &JsValue::from_str("issued"));
            let bytes = Uint8Array::from(license.as_bytes());
            set(&event, "license", &bytes.into());
        }
    }
    if let Err(e) = callback.call1(&JsValue::NULL, &event) {
        log::warn!("the page's licence callback threw: {e:?}");
    }
}
