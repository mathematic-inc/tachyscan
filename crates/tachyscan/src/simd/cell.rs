//! A finder that the first search builds and later searches share.

use core::cell::UnsafeCell;
use core::fmt;
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicU8, Ordering};

const EMPTY: u8 = 0;
const BUSY: u8 = 1;
const READY: u8 = 2;
const MISSING: u8 = 3;

/// A finder that the first search builds and keeps, as a `static` of the
/// generated search on x86-64.
pub struct FinderCell<F> {
    state: AtomicU8,
    finder: UnsafeCell<MaybeUninit<F>>,
}

// SAFETY: one thread writes `finder`, before its release store of `READY`.
// Each read follows an acquire load of `READY`, and nothing writes after it.
unsafe impl<F: Send + Sync> Sync for FinderCell<F> {}

impl<F> FinderCell<F> {
    /// A cell with no finder.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: AtomicU8::new(EMPTY),
            finder: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    /// The finder that `build` gives at the first call. `None` when `build`
    /// gave none, or while another thread runs `build`.
    #[inline]
    pub fn get(&self, build: impl FnOnce() -> Option<F>) -> Option<&F> {
        if self.state.load(Ordering::Acquire) == READY {
            // SAFETY: `READY` follows the write of the finder (`build_once`).
            return Some(unsafe { (*self.finder.get()).assume_init_ref() });
        }
        self.build_once(build)
    }

    #[cold]
    fn build_once(&self, build: impl FnOnce() -> Option<F>) -> Option<&F> {
        if self
            .state
            .compare_exchange(EMPTY, BUSY, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return None;
        }
        let Some(f) = build() else {
            self.state.store(MISSING, Ordering::Release);
            return None;
        };
        // SAFETY: the exchange to `BUSY` gives this thread the only access
        // until the store of `READY`.
        let f: &F = unsafe { (*self.finder.get()).write(f) };
        self.state.store(READY, Ordering::Release);
        Some(f)
    }
}

impl<F> fmt::Debug for FinderCell<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FinderCell")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl<F> Default for FinderCell<F> {
    fn default() -> Self {
        Self::new()
    }
}
