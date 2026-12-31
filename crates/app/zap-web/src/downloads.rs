//! Files for the person's computer: the browser saves them as it saves any download.

use wasm_bindgen::{JsCast as _, JsValue};
use web_sys::{Blob, BlobPropertyBag, HtmlAnchorElement, Url};
use zap_ui::t;

/// Hands `data` to the browser as the file `name`; gives the name to tell the person.
pub fn save(name: &str, data: &[u8]) -> Result<String, String> {
    let refused = |e: JsValue| e.as_string().unwrap_or_else(|| format!("{e:?}"));
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(data));
    let options = BlobPropertyBag::new();
    options.set_type("application/pdf");
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options).map_err(refused)?;
    let url = Url::create_object_url_with_blob(&blob).map_err(refused)?;
    let link = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.create_element("a").ok())
        .and_then(|e| e.dyn_into::<HtmlAnchorElement>().ok());
    if let Some(link) = &link {
        link.set_href(&url);
        link.set_download(name);
        link.click();
    }
    // The download has the content by now; the address would keep it for as long as the page is open.
    let _ = Url::revoke_object_url(&url);
    match link {
        Some(_) => Ok(name.to_owned()),
        None => Err(t!("document-no-download").to_string()),
    }
}
