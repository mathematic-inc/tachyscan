//! Hyperscan, or Vectorscan beyond x86-64, through its C API in block
//! mode (the `hyperscan` feature). It reports the end of each match, not
//! its start.

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_ulonglong, c_void};
use std::ptr::{self, NonNull};

#[repr(C)]
struct Database {
    _opaque: [u8; 0],
}

#[repr(C)]
struct Scratch {
    _opaque: [u8; 0],
}

#[repr(C)]
struct CompileError {
    message: *const c_char,
    expression: c_int,
}

type OnMatch = unsafe extern "C" fn(c_uint, c_ulonglong, c_ulonglong, c_uint, *mut c_void) -> c_int;

#[link(name = "hs")]
unsafe extern "C" {
    fn hs_compile_multi(
        expressions: *const *const c_char,
        flags: *const c_uint,
        ids: *const c_uint,
        elements: c_uint,
        mode: c_uint,
        platform: *const c_void,
        db: *mut *mut Database,
        error: *mut *mut CompileError,
    ) -> c_int;
    fn hs_free_compile_error(error: *mut CompileError) -> c_int;
    fn hs_alloc_scratch(db: *const Database, scratch: *mut *mut Scratch) -> c_int;
    fn hs_scan(
        db: *const Database,
        data: *const c_char,
        length: c_uint,
        flags: c_uint,
        scratch: *mut Scratch,
        on_event: Option<OnMatch>,
        context: *mut c_void,
    ) -> c_int;
    fn hs_free_scratch(scratch: *mut Scratch) -> c_int;
    fn hs_free_database(db: *mut Database) -> c_int;
}

/// Each pattern reports its first match only.
pub const SINGLEMATCH: u32 = 8;
const MODE_BLOCK: c_uint = 1;
const SCAN_TERMINATED: c_int = -3;

/// A compiled database and its scratch space.
#[derive(Debug)]
pub struct Hyperscan {
    db: NonNull<Database>,
    scratch: RefCell<NonNull<Scratch>>,
}

impl Hyperscan {
    /// The database of `patterns`, each with `flags`. The id of a pattern is
    /// its index.
    ///
    /// # Panics
    ///
    /// Panics when Hyperscan does not compile `patterns`.
    #[must_use]
    pub fn new(patterns: &[&str], flags: u32) -> Self {
        let exprs: Vec<CString> = patterns.iter().map(|p| CString::new(*p).unwrap()).collect();
        let ptrs: Vec<*const c_char> = exprs.iter().map(|e| e.as_ptr()).collect();
        let len = c_uint::try_from(ptrs.len()).expect("fewer than 2^32 patterns");
        let all_flags = vec![flags; ptrs.len()];
        let ids: Vec<c_uint> = (0..len).collect();
        let (mut db, mut error) = (ptr::null_mut(), ptr::null_mut());
        // SAFETY: the three arrays hold `ptrs.len()` elements, and each
        // expression is a C string that lives until the call returns.
        let rc = unsafe {
            hs_compile_multi(
                ptrs.as_ptr(),
                all_flags.as_ptr(),
                ids.as_ptr(),
                len,
                MODE_BLOCK,
                ptr::null(),
                &raw mut db,
                &raw mut error,
            )
        };
        if rc != 0 {
            // SAFETY: a failed compile sets `error`, which is freed once here.
            let message = unsafe {
                let m = CStr::from_ptr((*error).message)
                    .to_string_lossy()
                    .into_owned();
                hs_free_compile_error(error);
                m
            };
            panic!("Hyperscan does not compile {patterns:?}: {message}");
        }
        let mut scratch = ptr::null_mut();
        // SAFETY: `db` is the database that the compile returned.
        let rc = unsafe { hs_alloc_scratch(db, &raw mut scratch) };
        assert_eq!(rc, 0, "hs_alloc_scratch");
        Self {
            db: NonNull::new(db).unwrap(),
            scratch: RefCell::new(NonNull::new(scratch).unwrap()),
        }
    }

    /// Calls `f(id, end)` for each match until `f` returns false.
    ///
    /// # Panics
    ///
    /// Panics when `hay` holds 2^32 bytes or more, or when the scan fails.
    pub fn scan<F: FnMut(u32, usize) -> bool>(&self, hay: &[u8], mut f: F) {
        unsafe extern "C" fn on_match<F: FnMut(u32, usize) -> bool>(
            id: c_uint,
            _from: c_ulonglong,
            to: c_ulonglong,
            _flags: c_uint,
            context: *mut c_void,
        ) -> c_int {
            // SAFETY: `context` is the `F` that `scan` passes, and no other
            // reference to it is live during the scan.
            let f = unsafe { &mut *context.cast::<F>() };
            c_int::from(!f(
                id,
                usize::try_from(to).expect("a match ends in the haystack"),
            ))
        }
        let scratch = self.scratch.borrow_mut();
        // SAFETY: the database and the scratch are live, the borrow keeps
        // the scratch to one scan at a time, and `f` lives until the scan
        // returns.
        let rc = unsafe {
            hs_scan(
                self.db.as_ptr(),
                hay.as_ptr().cast(),
                c_uint::try_from(hay.len()).unwrap(),
                0,
                scratch.as_ptr(),
                Some(on_match::<F>),
                (&raw mut f).cast(),
            )
        };
        assert!(rc == 0 || rc == SCAN_TERMINATED, "hs_scan returned {rc}");
    }

    /// Whether any pattern matches in `hay`.
    pub fn is_match(&self, hay: &[u8]) -> bool {
        let mut found = false;
        self.scan(hay, |_, _| {
            found = true;
            false
        });
        found
    }

    /// The number of match ends in `hay`.
    pub fn count(&self, hay: &[u8]) -> usize {
        let mut n = 0;
        self.scan(hay, |_, _| {
            n += 1;
            true
        });
        n
    }
}

impl Drop for Hyperscan {
    fn drop(&mut self) {
        // SAFETY: both were allocated in `new` and are freed once.
        unsafe {
            hs_free_scratch(self.scratch.get_mut().as_ptr());
            hs_free_database(self.db.as_ptr());
        }
    }
}
