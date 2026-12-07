//! The time an operation has.

use std::time::Duration;

use ozaru_engine::base::deadline::{TimedOut, check, current, run, within};

#[test]
fn work_that_ends_in_time_gives_its_result() {
    assert_eq!(run(None, || 1), Ok(1));
    assert_eq!(
        run(Some(Duration::from_secs(60)), || current().is_some()),
        Ok(true)
    );
    assert_eq!(current(), None);
}

#[test]
fn work_that_takes_longer_is_stopped() {
    let result: Result<(), TimedOut> = run(Some(Duration::from_millis(1)), || {
        loop {
            check();
        }
    });
    assert_eq!(result, Err(TimedOut));
    // Nothing is left to stop what comes after.
    check();
}

#[test]
fn a_thread_that_stops_stops_the_whole() {
    let result = run(Some(Duration::from_millis(1)), || {
        let deadline = current();
        std::thread::scope(|scope| {
            let worker = scope.spawn(move || {
                within(deadline, || {
                    loop {
                        check();
                    }
                })
            });
            let _: Result<(), _> = worker.join();
        });
    });
    assert_eq!(result, Err(TimedOut));
}

#[test]
#[should_panic(expected = "a real bug")]
fn other_panics_go_on() {
    let _ = run(Some(Duration::from_secs(60)), || panic!("a real bug"));
}
