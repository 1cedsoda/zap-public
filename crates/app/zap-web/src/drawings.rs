//! Files from the person's computer: GPUI's web platform has neither a file dialog nor drops, so the page asks the
//! browser itself. A file arrives on a channel with its name and content.

use std::cell::RefCell;
use std::rc::Rc;

use futures_channel::mpsc::UnboundedSender;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;
use web_sys::{DragEvent, File, FileReader, HtmlInputElement};
use zap_ui::t;

/// A file's name with its content, or why it could not be read.
pub type Read = (String, Result<Vec<u8>, String>);

/// Reads `file` and sends it.
fn read(file: &File, to: &UnboundedSender<Read>) {
    let name = file.name();
    // Not read at all: the dialog would refuse it after it filled the memory of the page.
    if file.size() > zap_ui::importing::MAX_FILE as f64 {
        let most = zap_ui::importing::MAX_FILE >> 20;
        let _ = to.unbounded_send((name, Err(t!("import-over", most = most).to_string())));
        return;
    }
    let Ok(reader) = FileReader::new() else {
        let _ = to.unbounded_send((name, Err(t!("import-no-reader").to_string())));
        return;
    };
    let done = {
        let (reader, to) = (reader.clone(), to.clone());
        Closure::once_into_js(move || {
            let data = match reader.result() {
                Ok(buffer) if !buffer.is_null() => Ok(js_sys::Uint8Array::new(&buffer).to_vec()),
                _ => Err(t!("import-unread").to_string()),
            };
            let _ = to.unbounded_send((name, data));
        })
    };
    // `loadend` comes after success and failure alike.
    reader.set_onloadend(Some(done.unchecked_ref()));
    let _ = reader.read_as_array_buffer(file);
}

thread_local! {
    /// The input of the last dialog: a page that drops it while the dialog is open loses the answer.
    static INPUT: RefCell<Option<HtmlInputElement>> = const { RefCell::new(None) };
}

/// Opens the browser's file dialog for files with these `endings`; the chosen file goes to `to`.
pub fn pick(endings: &str, to: &UnboundedSender<Read>) {
    let input = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.create_element("input").ok())
        .and_then(|e| e.dyn_into::<HtmlInputElement>().ok());
    let Some(input) = input else {
        let _ = to.unbounded_send((
            t!("import-chooser").to_string(),
            Err(t!("import-no-chooser").to_string()),
        ));
        return;
    };
    input.set_type("file");
    input.set_accept(endings);
    let chosen = {
        let (input, to) = (input.clone(), to.clone());
        Closure::once_into_js(move || {
            if let Some(file) = input.files().and_then(|files| files.get(0)) {
                read(&file, &to);
            }
        })
    };
    input.set_onchange(Some(chosen.unchecked_ref()));
    input.click();
    INPUT.with(|last| last.replace(Some(input)));
}

/// Sends the first file of every drop on the page to `to`. Without this the browser would leave the editor and show the
/// file.
pub fn accept_drops(to: UnboundedSender<Read>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let over = Closure::<dyn FnMut(DragEvent)>::new(|event: DragEvent| event.prevent_default());
    let to = Rc::new(to);
    let drop = Closure::<dyn FnMut(DragEvent)>::new(move |event: DragEvent| {
        event.prevent_default();
        let files = event.data_transfer().and_then(|d| d.files());
        if let Some(file) = files.and_then(|files| files.get(0)) {
            read(&file, &to);
        }
    });
    let _ = window.add_event_listener_with_callback("dragover", over.as_ref().unchecked_ref());
    let _ = window.add_event_listener_with_callback("drop", drop.as_ref().unchecked_ref());
    over.forget();
    drop.forget();
}
