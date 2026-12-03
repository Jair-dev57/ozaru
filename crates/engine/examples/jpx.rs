//! Decodes JPEG 2000 files and prints how long each takes, the fastest of a
//! few runs: `cargo run --release --example jpx FILE...`.

use std::time::Instant;

use ozaru_engine::base::Limits;
use ozaru_engine::filters::decode_jpx;

fn main() {
    for path in std::env::args().skip(1) {
        let data = std::fs::read(&path).expect("a readable file");
        let mut best = f64::INFINITY;
        let mut size = (0, 0);
        for _ in 0..5 {
            let start = Instant::now();
            let image = decode_jpx(&data, Limits::default()).expect("a JPEG 2000 file");
            best = best.min(start.elapsed().as_secs_f64());
            size = (image.width, image.height);
        }
        println!("{path}: {}x{} in {:.1} ms", size.0, size.1, best * 1000.0);
    }
}
