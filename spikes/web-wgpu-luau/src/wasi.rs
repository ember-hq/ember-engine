//! The WASI Preview 1 functions the WASI SDK's libc wants, defined in Rust.
//!
//! wasi-libc declares each as an undefined symbol
//! `__imported_wasi_snapshot_preview1_<name>` carrying an import module and
//! name. Defining the same symbols here makes wasm-ld resolve them inside
//! the module, so the final wasm has NO `wasi_snapshot_preview1` import and
//! the page needs no shim, import map or post-processing.
//!
//! Same behaviour as the engine's `wasi_shim.js`: a clock, stdout/stderr to
//! the console, no files, no environment. The signatures must match
//! wasi-libc's exactly (wasm-ld turns a mismatch into a trapping stub).

use std::cell::RefCell;

use wasm_bindgen::prelude::*;

const ERRNO_SUCCESS: i32 = 0;
const ERRNO_BADF: i32 = 8;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn performance_now() -> f64;
    #[wasm_bindgen(js_namespace = console, js_name = log)]
    fn console_log(text: &str);
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn console_error(text: &str);
}

thread_local! {
    /// Unfinished lines of stdout (index 0) and stderr (index 1).
    static PENDING: RefCell<[Vec<u8>; 2]> = const { RefCell::new([Vec::new(), Vec::new()]) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_environ_get(
    _environ: *mut *mut u8,
    _buf: *mut u8,
) -> i32 {
    ERRNO_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_environ_sizes_get(
    count: *mut u32,
    size: *mut u32,
) -> i32 {
    unsafe {
        *count = 0;
        *size = 0;
    }
    ERRNO_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_clock_time_get(
    _id: i32,
    _precision: i64,
    out: *mut u64,
) -> i32 {
    unsafe { *out = (performance_now() * 1e6) as u64 };
    ERRNO_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_fd_close(_fd: i32) -> i32 {
    ERRNO_BADF
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_fd_fdstat_get(
    _fd: i32,
    _stat: *mut u8,
) -> i32 {
    ERRNO_BADF
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_fd_seek(
    _fd: i32,
    _offset: i64,
    _whence: i32,
    _new_offset: *mut u64,
) -> i32 {
    ERRNO_BADF
}

#[repr(C)]
pub struct Ciovec {
    buf: *const u8,
    len: usize,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_fd_write(
    fd: i32,
    iovs: *const Ciovec,
    iovs_len: usize,
    written: *mut usize,
) -> i32 {
    let mut total = 0;
    let mut bytes = Vec::new();
    for iov in unsafe { std::slice::from_raw_parts(iovs, iovs_len) } {
        bytes.extend_from_slice(unsafe { std::slice::from_raw_parts(iov.buf, iov.len) });
        total += iov.len;
    }
    if fd == 1 || fd == 2 {
        PENDING.with(|pending| {
            let line = &mut pending.borrow_mut()[fd as usize - 1];
            line.extend_from_slice(&bytes);
            while let Some(end) = line.iter().position(|b| *b == b'\n') {
                let text = String::from_utf8_lossy(&line[..end]).into_owned();
                line.drain(..=end);
                if fd == 2 { console_error(&text) } else { console_log(&text) }
            }
        });
    }
    unsafe { *written = total };
    ERRNO_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_proc_exit(code: i32) -> ! {
    wasm_bindgen::throw_str(&format!("wasm proc_exit({code})"))
}
