//! Under a low limit of open files (a Mac starts with 256) the tests of a program that open many take turns: run side by
//! side, as many as the machine has cores, they need more descriptors than there are. Shared by path.

use std::cell::RefCell;
use std::sync::{Condvar, Mutex, PoisonError};

static TAKEN: Mutex<usize> = Mutex::new(0);
static FREE: Condvar = Condvar::new();

struct Place;

impl Drop for Place {
    fn drop(&mut self) {
        *TAKEN.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        FREE.notify_one();
    }
}

thread_local! {
    static HELD: RefCell<Option<Place>> = const { RefCell::new(None) };
}

/// Takes a place for the test of this thread, which it keeps until the thread ends; a later call of the same test takes
/// no second one, so that no test waits for itself. `each` is the descriptors that are kept free for one test.
pub fn take(each: u64) {
    HELD.with_borrow_mut(|held| {
        if held.is_some() {
            return;
        }
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: getrlimit writes the two numbers.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) }, 0);
        let places = usize::try_from(limit.rlim_cur / each).unwrap_or(usize::MAX).max(1);
        let mut taken = TAKEN.lock().unwrap_or_else(PoisonError::into_inner);
        while *taken >= places {
            taken = FREE.wait(taken).unwrap_or_else(PoisonError::into_inner);
        }
        *taken += 1;
        *held = Some(Place);
    });
}
