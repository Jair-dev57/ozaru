#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::base::Limits;
use ozaru_engine::writer::clean_content;

// Cleans the input as a content stream. What it writes must read again
// without problems, and cleaning it again must change nothing. It never
// panics.
fuzz_target!(|data: &[u8]| {
    let limits = Limits::default();
    let Some(once) = clean_content(data, limits) else {
        return;
    };
    let twice = clean_content(&once.data, limits).expect("cleaned content reads cleanly");
    assert_eq!(twice.data, once.data);
    assert_eq!(twice.removed, 0);
});
