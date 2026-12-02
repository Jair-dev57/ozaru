//! The TIFF reader against the pixels Pillow reads from the files of
//! `files/tiff` (made by `corpus/tiff.py`).

use std::fs;
use std::path::Path;

use ozaru_engine::images::{PngColor, read_tiff};

#[test]
fn every_tiff_reads_as_pillow_reads_it() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/tiff");
    let mut checked = 0;
    let mut failures = Vec::new();
    let mut names: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "tif"))
        .collect();
    names.sort();
    for path in names {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let pages = match read_tiff(&fs::read(&path).unwrap()) {
            Ok(pages) => pages,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        let reference = fs::read(path.with_extension("rgba")).unwrap();
        // JPEG decoders round differently.
        let tolerance = if name.contains("jpeg") { 10 } else { 1 };
        let mut at = 0;
        let mut worst = 0u8;
        for page in &pages {
            let (w, h) = (page.width as usize, page.height as usize);
            let channels = if page.color == PngColor::Gray { 1 } else { 3 };
            for i in 0..w * h {
                let Some(want) = reference.get(at + i * 4..at + i * 4 + 4) else {
                    worst = 255;
                    break;
                };
                let a = page.alpha.as_ref().map_or(255, |alpha| alpha[i]);
                worst = worst.max(a.abs_diff(want[3]));
                if want[3] < 8 {
                    continue;
                }
                for (c, &wanted) in want.iter().take(3).enumerate() {
                    let ours = page.pixels[i * channels + c.min(channels - 1)];
                    worst = worst.max(ours.abs_diff(wanted));
                }
            }
            at += w * h * 4;
        }
        if at != reference.len() {
            failures.push(format!("{name}: {} pages, sizes differ", pages.len()));
        } else if worst > tolerance {
            failures.push(format!("{name}: off by {worst}"));
        }
        checked += 1;
    }
    assert!(failures.is_empty(), "{failures:#?}");
    assert_eq!(checked, 25);
}

#[test]
fn files_that_are_not_tiff_or_are_damaged_are_errors() {
    assert!(read_tiff(b"not a tiff").is_err());
    let data = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/tiff/rgb-raw.tif"))
        .unwrap();
    assert!(read_tiff(&data[..6]).is_err());
}

#[test]
fn an_entry_that_points_past_the_file_is_not_a_panic() {
    // Found by fuzzing: an entry whose values are at an offset past the end of
    // the file made the reader add to the largest number and panic.
    let data = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/files/images/tiff-entry-past-the-end.tif"),
    )
    .unwrap();
    let _ = read_tiff(&data);
}
