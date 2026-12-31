//! The two imports and what [`exports!`](crate::exports) generates around a function.
#![allow(unsafe_code, reason = "the ABI passes addresses of the linear memory")]

use zap_base::abi::{FAILED, OK};

#[link(wasm_import_module = "zap_abi")]
unsafe extern "C" {
    fn read_input(ptr: *mut u8);
    fn write_output(ptr: *const u8, len: usize);
}

/// Runs `function` on the `len` bytes of input and hands over its output.
pub fn run(len: i32, function: fn(&[u8]) -> Result<Vec<u8>, String>) -> i32 {
    // The host states a length below 2^31.
    let mut input = vec![0u8; len as usize];
    // SAFETY: the host writes exactly `len` bytes, the length of `input`.
    unsafe { read_input(input.as_mut_ptr()) };
    let (output, status) = match function(&input) {
        Ok(output) => (output, OK),
        Err(message) => (message.into_bytes(), FAILED),
    };
    // SAFETY: the host reads `output.len()` bytes of the live buffer during the call.
    unsafe { write_output(output.as_ptr(), output.len()) };
    status
}
