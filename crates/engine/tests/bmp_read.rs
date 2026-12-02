//! The BMP reader against the pixels Pillow reads from the files of
//! `files/bmp` (made by `corpus/bmp.py`).

use std::fs;
use std::path::Path;

use ozaru_engine::images::{PngColor, read_bmp};

#[test]
fn every_bmp_reads_as_pillow_reads_it() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/bmp");
    let mut checked = 0;
    for entry in fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "bmp") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let picture = read_bmp(&fs::read(&path).unwrap()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let reference = fs::read(path.with_extension("rgba")).unwrap();
        let (w, h) = (picture.width as usize, picture.height as usize);
        assert_eq!(reference.len(), w * h * 4, "{name}");
        let channels = if picture.color == PngColor::Gray {
            1
        } else {
            3
        };
        let mut worst = 0u8;
        for i in 0..w * h {
            for c in 0..3 {
                let ours = picture.pixels[i * channels + c.min(channels - 1)];
                worst = worst.max(ours.abs_diff(reference[i * 4 + c]));
            }
            // Pillow ignores the alpha of 16-bit pictures; the rest must match.
            if let Some(alpha) = &picture.alpha
                && name != "argb1555.bmp"
            {
                worst = worst.max(alpha[i].abs_diff(reference[i * 4 + 3]));
            }
        }
        assert!(worst <= 1, "{name}: off by {worst}");
        checked += 1;
    }
    assert_eq!(checked, 13);
}

#[test]
fn files_that_are_not_bmp_or_are_damaged_are_errors() {
    assert!(read_bmp(b"not a bmp").is_err());
    let data =
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/bmp/rgb24.bmp")).unwrap();
    assert!(read_bmp(&data[..20]).is_err());
    // Pixels cut short leave black, not an error.
    let short = read_bmp(&data[..200]).unwrap();
    assert_eq!(short.pixels.len(), 37 * 23 * 3);
    // A size of zero, or too big.
    let mut zero = data.clone();
    zero[18..22].copy_from_slice(&0i32.to_le_bytes());
    assert!(read_bmp(&zero).is_err());
    let mut huge = data.clone();
    huge[18..22].copy_from_slice(&100_000i32.to_le_bytes());
    huge[22..26].copy_from_slice(&100_000i32.to_le_bytes());
    assert!(read_bmp(&huge).is_err());
}
