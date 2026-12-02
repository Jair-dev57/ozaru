#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::base::Limits;
use ozaru_engine::filters::decode_jpx;

// Decodes the input as a JPEG 2000 file or codestream, with small limits; what
// it gives has as many samples as its size says. It never panics, and takes
// no more than the limits allow.
fuzz_target!(|data: &[u8]| {
    let limits = Limits {
        max_decoded_length: 1 << 22,
        ..Limits::default()
    };
    if let Ok(image) = decode_jpx(data, limits) {
        assert_eq!(image.data.len(), image.width * image.height * image.components);
        if let Some(alpha) = image.alpha {
            assert_eq!(alpha.len(), image.width * image.height);
        }
    }
});
