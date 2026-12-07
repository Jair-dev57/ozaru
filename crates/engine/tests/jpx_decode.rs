//! The JPEG 2000 decoder against the pixels OpenJPEG decodes from the files
//! of `files/jpx` (made by `corpus/jpx.py`).

use std::fs;
use std::path::Path;

use ozaru_engine::base::Limits;
use ozaru_engine::filters::{JpxColor, decode_jpx};

#[test]
fn every_file_decodes_as_openjpeg_decodes_it() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/jpx");
    let mut names: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "jp2" || e == "j2k"))
        .collect();
    names.sort();
    let mut failures = Vec::new();
    for path in &names {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let image = match decode_jpx(&fs::read(path).unwrap(), Limits::default()) {
            Ok(image) => image,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        let reference = fs::read(path.with_extension("raw")).unwrap();
        let channels = image.components + usize::from(image.alpha.is_some());
        let mut ours = Vec::with_capacity(reference.len());
        for i in 0..image.width * image.height {
            ours.extend_from_slice(&image.data[i * image.components..(i + 1) * image.components]);
            if let Some(alpha) = &image.alpha {
                ours.push(alpha[i]);
            }
        }
        if ours.len() != reference.len() {
            failures.push(format!(
                "{name}: {}x{}x{channels} = {} samples, OpenJPEG {}",
                image.width,
                image.height,
                ours.len(),
                reference.len()
            ));
            continue;
        }
        let worst = ours
            .iter()
            .zip(&reference)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        let mean = ours
            .iter()
            .zip(&reference)
            .map(|(a, b)| f64::from(a.abs_diff(*b)))
            .sum::<f64>()
            / ours.len() as f64;
        // Lossless files are exact; lossy ones round their real numbers.
        let tolerance = u8::from(name.contains("lossy"));
        if worst > tolerance {
            failures.push(format!(
                "{name}: off by {worst} at worst, {mean:.3} on average"
            ));
        }
        if name.starts_with("gray") {
            assert_eq!(image.color, JpxColor::Gray, "{name}");
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    assert_eq!(names.len(), 30);
}

// Found by fuzzing: a box whose long header ends after what holds it, and a
// picture that starts between two samples of a subsampled component.
#[test]
fn damaged_files_found_by_fuzzing_dont_panic() {
    for name in ["long-box-past-the-end", "origin-between-samples"] {
        let data = std::fs::read(format!("tests/files/jpx/{name}")).unwrap();
        let _ = ozaru_engine::filters::decode_jpx(&data, Default::default());
    }
}
