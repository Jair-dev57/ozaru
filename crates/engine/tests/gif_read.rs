//! The GIF reader against the pixels Pillow reads from the files of
//! `files/gif` (made by `corpus/gif.py`).

use std::fs;
use std::path::Path;

use ozaru_engine::images::read_gif;

#[test]
fn every_gif_reads_as_pillow_reads_it() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/gif");
    let mut checked = 0;
    for entry in fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "gif") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let picture = read_gif(&fs::read(&path).unwrap()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let reference = fs::read(path.with_extension("rgba")).unwrap();
        let (w, h) = (picture.width as usize, picture.height as usize);
        assert_eq!(reference.len(), w * h * 4, "{name}: size {w}x{h}");
        // Around a picture smaller than its screen Pillow paints the background
        // color; ozaru leaves it transparent, as browsers show it.
        let offset = name == "offset.gif";
        if offset {
            let alpha = picture.alpha.as_ref().unwrap();
            assert_eq!(alpha.iter().filter(|&&a| a == 255).count(), 30 * 20);
        }
        let mut differ = 0;
        for i in 0..w * h {
            let a = picture.alpha.as_ref().map_or(255, |alpha| alpha[i]);
            let want_a = if offset && a == 0 {
                0
            } else {
                reference[i * 4 + 3]
            };
            if a != want_a {
                differ += 1;
                continue;
            }
            // Where it is transparent the color doesn't matter.
            if a == 0 {
                continue;
            }
            if picture.pixels[i * 3..i * 3 + 3] != reference[i * 4..i * 4 + 3] {
                differ += 1;
            }
        }
        assert_eq!(differ, 0, "{name}: {differ} pixels differ");
        checked += 1;
    }
    assert_eq!(checked, 10);
}

#[test]
fn files_that_are_not_gif_or_are_damaged_are_errors() {
    assert!(read_gif(b"not a gif").is_err());
    let data =
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/gif/colors256.gif"))
            .unwrap();
    assert!(read_gif(&data[..12]).is_err());
    // Pixels cut short are transparent.
    let short = read_gif(&data[..data.len() / 2]).unwrap();
    assert!(short.alpha.is_some_and(|alpha| alpha.contains(&0)));
}

#[test]
fn a_picture_that_claims_too_many_pixels_is_refused_at_once() {
    // Found by fuzzing: 276 bytes whose picture says it is tens of thousands
    // of pixels wide and high, which made the reader ask for 1.5 GB before
    // reading a pixel.
    let data = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/images/huge-gif-frame.gif"),
    )
    .unwrap();
    assert!(read_gif(&data).is_err());
}
