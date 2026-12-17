//! A stop flag for a running extraction or match. A caller can't stop a thread inside Rust, so the pipeline's own loops
//! call `check`, which unwinds out of the work once the flag `with_cancel` made current is set. A thread-local flag and
//! an unwind leave every stage's signature as it was.

use std::cell::RefCell;
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Stops the calls run under it with [`with_cancel`], from any thread; clones share the flag, and it stays set.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

// The flag guards no other data, so `Relaxed` is enough: a check need only see it eventually.
impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// The error of a call its [`Cancel`] stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the call was cancelled")
    }
}

impl std::error::Error for Cancelled {}

thread_local! {
    /// The flag of the innermost `with_cancel` running on this thread.
    static CURRENT: RefCell<Option<Cancel>> = const { RefCell::new(None) };
}

/// Runs `work` with `cancel` as the thread's current flag, so a `check` inside it stops it once the flag is set.
/// `Err` at once, without running `work`, if the flag is already set. Other panics carry on unwinding unchanged.
pub fn with_cancel<T>(cancel: &Cancel, work: impl FnOnce() -> T) -> Result<T, Cancelled> {
    if cancel.is_cancelled() {
        return Err(Cancelled);
    }
    let previous = CURRENT.replace(Some(cancel.clone()));
    // A cancelled call drops all its partial state and only reads its inputs, so none is left broken.
    let result = panic::catch_unwind(AssertUnwindSafe(work));
    // Every unwind is caught above, so the previous flag comes back on every path and calls nest.
    CURRENT.set(previous);
    match result {
        Ok(value) => Ok(value),
        Err(payload) if payload.is::<Cancelled>() => Err(Cancelled),
        Err(payload) => panic::resume_unwind(payload),
    }
}

/// Unwinds to the enclosing [`with_cancel`] once its flag is set; nothing outside one. `resume_unwind` skips the panic
/// hook, so a cancel prints nothing.
#[inline]
pub(crate) fn check() {
    if CURRENT.with_borrow(|current| current.as_ref().is_some_and(Cancel::is_cancelled)) {
        panic::resume_unwind(Box::new(Cancelled));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Matcher, Template};
    use std::panic;

    #[test]
    fn an_unset_flag_returns_the_work() {
        assert_eq!(with_cancel(&Cancel::new(), || 7), Ok(7));
    }

    #[test]
    fn a_set_flag_never_runs_the_work() {
        let cancel = Cancel::new();
        cancel.cancel();
        let mut ran = false;
        assert_eq!(with_cancel(&cancel, || ran = true), Err(Cancelled));
        assert!(!ran);
    }

    #[test]
    fn a_check_after_the_flag_is_set_stops_the_work() {
        let cancel = Cancel::new();
        let mut finished = false;
        let result = with_cancel(&cancel, || {
            cancel.cancel();
            check();
            finished = true;
        });
        assert_eq!(result, Err(Cancelled));
        assert!(!finished);
    }

    #[test]
    fn other_panics_carry_on_unwinding() {
        let payload = panic::catch_unwind(|| {
            with_cancel(&Cancel::new(), || panic::resume_unwind(Box::new(42u32)))
        })
        .unwrap_err();
        assert_eq!(payload.downcast_ref::<u32>(), Some(&42));
        // The flag is restored on that path too.
        assert!(CURRENT.with_borrow(Option::is_none));
    }

    #[test]
    fn nested_calls_restore_the_outer_flag() {
        let (outer, inner) = (Cancel::new(), Cancel::new());
        let (mut inner_returned, mut finished) = (false, false);
        let result = with_cancel(&outer, || {
            let stopped = with_cancel(&inner, || {
                inner.cancel();
                check();
            });
            assert_eq!(stopped, Err(Cancelled));
            // The set inner flag is no longer current.
            check();
            inner_returned = true;
            outer.cancel();
            check();
            finished = true;
        });
        assert_eq!(result, Err(Cancelled));
        assert!(inner_returned && !finished);
    }

    #[test]
    fn checks_outside_a_call_do_nothing() {
        check();
        let cancel = Cancel::new();
        let result = with_cancel(&cancel, || {
            cancel.cancel();
            check();
        });
        assert_eq!(result, Err(Cancelled));
        assert!(CURRENT.with_borrow(Option::is_none));
        check();
    }

    fn fixture(name: &str) -> Template {
        let path = format!(
            "{}/tests/fixtures/synthetic/templates/{name}.cbor",
            env!("CARGO_MANIFEST_DIR")
        );
        Template::from_bytes(&std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn an_unset_flag_changes_no_score() {
        let (a, b) = (fixture("ridges-0a"), fixture("ridges-0b"));
        for (probe, candidate) in [(&a, &b), (&b, &a)] {
            let plain = Matcher::new(probe).score(candidate);
            assert!(plain > 0.0);
            let flagged = with_cancel(&Cancel::new(), || Matcher::new(probe).score(candidate));
            assert_eq!(flagged.map(f64::to_bits), Ok(plain.to_bits()));
        }
    }

    /// Each entry point reaches a check: a flag set inside the work, after `with_cancel`'s own up-front test, stops it.
    #[test]
    fn each_call_stops_at_a_check() {
        let template = fixture("spiral-lattice");
        let cancel = Cancel::new();
        let extracted = with_cancel(&cancel, || {
            cancel.cancel();
            Template::from_image(&[128; 64 * 64], 64, 64, 500.0)
        });
        assert!(matches!(extracted, Err(Cancelled)));
        let cancel = Cancel::new();
        let prepared = with_cancel(&cancel, || {
            cancel.cancel();
            Matcher::new(&template)
        });
        assert!(prepared.is_err());
        let matcher = Matcher::new(&template);
        let cancel = Cancel::new();
        let scored = with_cancel(&cancel, || {
            cancel.cancel();
            matcher.score(&template)
        });
        assert_eq!(scored, Err(Cancelled));
    }
}
