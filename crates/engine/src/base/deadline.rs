//! The time an operation has.
//!
//! [`run`] gives the work of a closure a time to end in. The engine's loops call
//! [`check`], which unwinds out of the closure once the time is over, so that
//! no part of a result is taken for a whole one. Without `run`, nothing is
//! ever stopped.

use std::any::Any;
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::time::{Duration, Instant};

thread_local! {
    static DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// The work took longer than it had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimedOut;

fn over(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|deadline| Instant::now() >= deadline)
}

/// Runs `work` with `timeout` to end in, or as long as it takes if `None`.
/// What it made is only returned if it ended in time.
///
/// It needs panics to unwind, as they do unless a build says otherwise.
pub fn run<T>(timeout: Option<Duration>, work: impl FnOnce() -> T) -> Result<T, TimedOut> {
    let deadline = timeout.and_then(|timeout| Instant::now().checked_add(timeout));
    let result = catch_unwind(AssertUnwindSafe(|| within(deadline, work)));
    match result {
        // A worker thread that stopped doesn't stop the others by itself, so
        // the time is looked at once more.
        _ if over(deadline) => Err(TimedOut),
        Ok(value) => Ok(value),
        Err(panic) => Err(resume(panic)),
    }
}

fn resume(panic: Box<dyn Any + Send>) -> TimedOut {
    resume_unwind(panic)
}

/// The deadline of this thread, to give to the threads it starts.
pub fn current() -> Option<Instant> {
    DEADLINE.get()
}

/// Gives this thread a deadline, such as the [`current`] one of the thread that
/// started it, until what is returned is dropped.
pub fn enter(deadline: Option<Instant>) -> Entered {
    Entered(DEADLINE.replace(deadline))
}

/// Puts the earlier deadline back when dropped, also by unwinding.
#[derive(Debug)]
pub struct Entered(Option<Instant>);

impl Drop for Entered {
    fn drop(&mut self) {
        DEADLINE.set(self.0);
    }
}

/// Runs `work` with `deadline`, as [`enter`] sets it.
pub fn within<T>(deadline: Option<Instant>, work: impl FnOnce() -> T) -> T {
    let _entered = enter(deadline);
    work()
}

/// Stops the work of [`run`] if its time is over.
pub fn check() {
    if over(DEADLINE.get()) {
        // Not `panic!`: this is no bug, so nothing is printed.
        resume_unwind(Box::new(TimedOut));
    }
}
