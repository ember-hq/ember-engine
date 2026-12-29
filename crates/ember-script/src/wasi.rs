//! What Luau's C++ runtime asks of its system in a page, in Rust.
//!
//! The WASI SDK's libc, linked for Luau (`web/wasi-env.sh`), calls eight
//! WASI Preview 1 functions. Defined here, under the names that libc
//! declares them with, they are linked in and the module imports none: no
//! JavaScript is needed, whoever loads the page.
//!
//! There are no files and no environment. The clocks and the console are
//! the ones the runner gave `ember_core` (`perf`, `wall`, `log`).
//!
//! `random_get` is not among the eight: nothing of Luau, or of the libc it
//! links, asks for random bytes (`math.random` is seeded from the clocks
//! and an address). Should an update need a ninth function, the module
//! imports it again and the page does not load, so the browser matrix
//! fails. Write it then, for what asks.
//!
//! The C and C++ static constructors are run from here too, once
//! ([`run_constructors`]).

use ember_core::log::{self, Level};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

// ─── The static constructors ───

/// Run the static constructors of Luau and its libc, unless they have run.
/// Call it before anything of Luau's. Never twice: Luau's flags link
/// themselves into a list there, and a second run would close it into a
/// loop that Luau then follows for ever.
///
/// `__wasm_call_ctors` is made by the linker. Two things follow from
/// naming it here:
/// - the linker leaves the call to us. With nobody naming it, it would be
///   run at the start of every call from the page;
/// - it need not be exported, so an older page's `wasi_shim.js`, which
///   runs it when it finds it, does not find it.
///
/// Should a build export it all the same (with an older `wasi-env.sh`) and
/// something run it first, this function knows: `MARK` is one of the
/// constructors.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(crate) fn run_constructors() {
    use std::sync::atomic::AtomicBool;

    unsafe extern "C" {
        fn __wasm_call_ctors();
    }

    static DONE: AtomicBool = AtomicBool::new(false);

    extern "C" fn mark() {
        DONE.store(true, Relaxed);
    }
    #[used]
    #[unsafe(link_section = ".init_array")]
    static MARK: extern "C" fn() = mark;

    if !DONE.load(Relaxed) {
        // SAFETY: the linker's own function, with no arguments, not run
        // yet: `MARK` is in its list. The page has one thread.
        unsafe { __wasm_call_ctors() };
    }
}

// ─── The eight functions ───

const SUCCESS: i32 = 0;
/// "Not an open file": only stdout and stderr are, to write to.
const BADF: i32 = 8;
/// The one clock that tells the date.
const REALTIME: i32 = 0;

/// The wall clock for `REALTIME`, else the profiler's, in nanoseconds.
/// The second never goes back, even where the page's clock does: today's
/// page gives `Date.now()`, to the millisecond, which the player can
/// change. Before the runner gave a clock the time is 0 and not an error:
/// libc's `clock()` does not look at the answer, and would read a time
/// nobody wrote.
///
/// # Safety
/// `out` must be valid for a write, as WASI says.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_clock_time_get(
    clock: i32,
    _precision: i64,
    out: *mut u64,
) -> i32 {
    static LATEST: AtomicU64 = AtomicU64::new(0);
    let nanos = |seconds: Option<f64>| (seconds.unwrap_or(0.0) * 1e9) as u64;
    let now = if clock == REALTIME {
        nanos(ember_core::wall::now())
    } else {
        let now = nanos(ember_core::perf::now());
        LATEST.fetch_max(now, Relaxed).max(now)
    };
    // SAFETY: the caller's promise.
    unsafe { out.write(now) };
    SUCCESS
}

/// No environment variables: how many, and the bytes they take.
///
/// # Safety
/// Both must be valid for a write, as WASI says.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_environ_sizes_get(
    count: *mut usize,
    size: *mut usize,
) -> i32 {
    // SAFETY: the caller's promise.
    unsafe {
        count.write(0);
        size.write(0);
    }
    SUCCESS
}

/// No environment variables: nothing to write.
#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_environ_get(
    _variables: *mut *mut u8,
    _text: *mut u8,
) -> i32 {
    SUCCESS
}

/// No files to close.
#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_close(_file: i32) -> i32 {
    BADF
}

/// No files to describe; stdout and stderr are not terminals.
#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_fdstat_get(
    _file: i32,
    _stat: *mut u8,
) -> i32 {
    BADF
}

/// No files to move in.
#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_fd_seek(
    _file: i32,
    _offset: i64,
    _whence: i32,
    _position: *mut u64,
) -> i32 {
    BADF
}

/// One piece of a write.
#[repr(C)]
pub struct Iovec {
    ptr: *const u8,
    len: usize,
}

/// What was written to stdout and stderr after their last line break.
static PENDING: [Mutex<Vec<u8>>; 2] = [const { Mutex::new(Vec::new()) }; 2];
const LEVELS: [Level; 2] = [Level::Info, Level::Error];

/// Stdout and stderr, one console line for each line; every other file is
/// closed.
///
/// # Safety
/// `pieces` must point to `count` valid pieces and `written` be valid for
/// a write, as WASI says.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_fd_write(
    file: i32,
    pieces: *const Iovec,
    count: usize,
    written: *mut usize,
) -> i32 {
    let output = match file {
        1 => 0,
        2 => 1,
        _ => return BADF,
    };
    let mut total = 0;
    let mut text = std::mem::take(&mut *PENDING[output].lock().unwrap());
    for i in 0..count {
        // SAFETY: the caller's promise.
        let piece = unsafe { pieces.add(i).read() };
        // An empty piece may have no address.
        if piece.len > 0 {
            // SAFETY: the caller's promise.
            text.extend_from_slice(unsafe { std::slice::from_raw_parts(piece.ptr, piece.len) });
        }
        total += piece.len;
    }
    let whole = text
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |at| at + 1);
    *PENDING[output].lock().unwrap() = text.split_off(whole);
    for line in String::from_utf8_lossy(&text).lines() {
        log::line(LEVELS[output], line);
    }
    // SAFETY: the caller's promise.
    unsafe { written.write(total) };
    SUCCESS
}

/// The C runtime ends the program: what was not yet a whole line is shown,
/// the console says why, and the module stops with a trap, which the page
/// gets as an error thrown from the call it made.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[unsafe(no_mangle)]
pub extern "C" fn __imported_wasi_snapshot_preview1_proc_exit(code: i32) -> ! {
    for (pending, level) in PENDING.iter().zip(LEVELS) {
        let text = std::mem::take(&mut *pending.lock().unwrap());
        if !text.is_empty() {
            log::line(level, &String::from_utf8_lossy(&text));
        }
    }
    ember_core::log_error!("the script runtime stopped the program (exit code {code})");
    std::arch::wasm32::unreachable()
}

#[cfg(test)]
mod tests {
    use super::*;

    static SEEN: Mutex<Vec<(Level, String)>> = Mutex::new(Vec::new());

    fn write(file: i32, pieces: &[&[u8]]) -> (i32, usize) {
        let pieces: Vec<Iovec> = pieces
            .iter()
            .map(|p| Iovec {
                ptr: p.as_ptr(),
                len: p.len(),
            })
            .collect();
        let mut written = 0;
        // SAFETY: the pieces and the count outlive the call.
        let answer = unsafe {
            __imported_wasi_snapshot_preview1_fd_write(
                file,
                pieces.as_ptr(),
                pieces.len(),
                &mut written,
            )
        };
        (answer, written)
    }

    #[test]
    fn a_write_is_a_console_line_for_each_whole_line() {
        // Other tests of this binary may log too: only this one's lines.
        log::set_sink(|level, line| {
            if line.starts_with("wasi ") {
                SEEN.lock().unwrap().push((level, line.to_string()));
            }
        });
        // A letter cut in two by the edge of a piece, a line left open.
        assert_eq!(
            write(1, &[b"wasi caf\xc3", b"\xa9\nwasi \nwasi o"]),
            (SUCCESS, 23)
        );
        assert_eq!(write(2, &[b"wasi bad\n"]), (SUCCESS, 9));
        assert_eq!(write(1, &[b"ne\n", b""]), (SUCCESS, 3));
        assert_eq!(write(0, &[b"wasi in\n"]), (BADF, 0));
        assert_eq!(write(3, &[b"wasi file\n"]), (BADF, 0));
        let line = |level, text: &str| (level, text.to_string());
        assert_eq!(
            *SEEN.lock().unwrap(),
            vec![
                line(Level::Info, "wasi café"),
                line(Level::Info, "wasi "),
                line(Level::Error, "wasi bad"),
                line(Level::Info, "wasi one"),
            ]
        );
    }

    #[test]
    fn one_clock_tells_the_date_the_other_only_goes_on() {
        let read = |clock| {
            let mut out = 0;
            // SAFETY: `out` outlives the call.
            let answer =
                unsafe { __imported_wasi_snapshot_preview1_clock_time_get(clock, 0, &mut out) };
            assert_eq!(answer, SUCCESS);
            out
        };
        // 2025-01-01T00:00:00Z.
        assert!(read(REALTIME) > 1_735_689_600_000_000_000);
        let first = read(1);
        std::thread::sleep(std::time::Duration::from_millis(2));
        assert!(read(1) >= first + 1_000_000);
    }
}
