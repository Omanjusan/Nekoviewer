//! Resource limits for decoding untrusted files (local addition, not part of upstream hayro-syntax).
//!
//! A tiny PDF can contain streams that expand to many gigabytes, and a failed allocation aborts the whole
//! process. The decoders therefore consult the limits stored here before they grow their output.
//!
//! Likewise, a few kilobytes of nested content can expand to an endless amount of drawing instructions.
//!
//! The per-stream and per-image limits always apply. The total and the time are only tracked inside [`scoped`].

extern crate std;

use alloc::boxed::Box;
use core::cell::{Cell, RefCell};
use core::time::Duration;
use std::collections::HashSet;
use std::time::Instant;

/// The limits that apply while decoding streams.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Limits {
    /// The maximum number of bytes a single stream may expand to (checked after every filter).
    pub max_stream_bytes: usize,
    /// The maximum number of bytes all distinct streams decoded within one [`scoped`] call may expand to.
    /// Decoding the same stream repeatedly is only counted once.
    pub max_total_bytes: usize,
    /// The maximum number of pixels of a single image.
    pub max_image_pixels: u64,
    /// The maximum time one [`scoped`] call may take. Checked whenever a stream is decoded or a content
    /// stream instruction is read, so a single slow operation is not interrupted.
    pub max_time: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_stream_bytes: 512 << 20,
            max_total_bytes: (2_u64 << 30).try_into().unwrap_or(usize::MAX),
            max_image_pixels: 150_000_000,
            max_time: Duration::from_secs(15),
        }
    }
}

struct State {
    limits: Limits,
    /// Whether we are inside of a `scoped` call.
    scoped: bool,
    remaining: usize,
    /// Streams that have already been charged, identified by the address of their raw data.
    seen: HashSet<usize>,
    /// Whether the stream being decoded right now counts towards the total.
    counting: bool,
    exceeded: bool,
}

impl State {
    fn new(limits: Limits, scoped: bool) -> Self {
        Self {
            limits,
            scoped,
            remaining: limits.max_total_bytes,
            seen: HashSet::new(),
            counting: false,
            exceeded: false,
        }
    }
}

std::thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::new(Limits::default(), false));
    static DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
    static INSTRUCTIONS: Cell<u32> = const { Cell::new(0) };
}

/// The payload of the unwinding that is started when the time is up.
struct TimeUp;

/// Run `f` with the given limits on the current thread.
///
/// The returned flag tells whether a limit was exceeded. In that case, some content is missing from the
/// result, even if `f` itself succeeded. The previous limits are restored afterwards, also on panic.
///
/// When the time is up, the thread starts unwinding (without invoking the panic hook). `f` has to catch that
/// with `catch_unwind`; the flag is set in this case as well. Merely ending the content stream would not be
/// enough, since tiling patterns repeat their content in a loop that knows nothing about the limits.
pub fn scoped<T>(limits: Limits, f: impl FnOnce() -> T) -> (T, bool) {
    struct Restore(Option<State>, Option<Instant>);

    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                STATE.with(|s| *s.borrow_mut() = previous);
            }
            DEADLINE.set(self.1);
        }
    }

    let deadline = Instant::now().checked_add(limits.max_time);
    let _restore = Restore(
        Some(STATE.with(|s| s.replace(State::new(limits, true)))),
        DEADLINE.replace(deadline),
    );
    let result = f();

    (result, exceeded())
}

/// Whether a limit was exceeded in the current scope.
pub(crate) fn exceeded() -> bool {
    STATE.with(|s| s.borrow().exceeded)
}

/// Record that a limit was exceeded.
pub(crate) fn mark_exceeded() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        // Outside of a scope nobody would ever reset the flag.
        s.exceeded = s.scoped;
    });
}

/// Start unwinding if the time is up. Must not be called while holding a lock.
pub(crate) fn check_time() {
    if DEADLINE.get().is_some_and(|d| Instant::now() >= d) {
        mark_exceeded();
        std::panic::resume_unwind(Box::new(TimeUp));
    }
}

/// Same as [`check_time`], but cheap enough to be called for every instruction.
pub(crate) fn check_time_for_instruction() {
    let n = INSTRUCTIONS.get().wrapping_add(1);
    INSTRUCTIONS.set(n);

    if n.is_multiple_of(64) {
        check_time();
    }
}

/// Marks the stream that is being decoded. Streams can be nested (JBIG2 globals).
pub(crate) struct StreamGuard {
    previous: bool,
}

impl StreamGuard {
    pub(crate) fn new(raw: &[u8]) -> Self {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let counting = s.scoped && s.seen.insert(raw.as_ptr() as usize);

            Self {
                previous: core::mem::replace(&mut s.counting, counting),
            }
        })
    }
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        STATE.with(|s| s.borrow_mut().counting = self.previous);
    }
}

/// The maximum number of bytes the filter that is running right now may output.
pub(crate) fn output_cap() -> usize {
    STATE.with(|s| {
        let s = s.borrow();

        if s.counting {
            s.limits.max_stream_bytes.min(s.remaining)
        } else {
            s.limits.max_stream_bytes
        }
    })
}

/// Account for the output of a filter. Returns `None` if it exceeds the limits.
pub(crate) fn charge(len: usize) -> Option<()> {
    if len > output_cap() {
        mark_exceeded();

        return None;
    }

    STATE.with(|s| {
        let mut s = s.borrow_mut();

        if s.counting {
            s.remaining -= len;
        }
    });

    Some(())
}

/// Check the dimensions of an image before allocating memory for it.
pub(crate) fn check_image(width: u32, height: u32) -> Option<()> {
    let max = STATE.with(|s| s.borrow().limits.max_image_pixels);

    if u64::from(width) * u64::from(height) > max {
        mark_exceeded();

        return None;
    }

    Some(())
}
