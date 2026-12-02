//! A PDF made of pictures.

use std::fs;
use std::path::Path;

use ozaru_engine::Document;
use ozaru_engine::base::ErrorKind;
use ozaru_engine::render::{RenderOptions, render_page};
use ozaru_engine::writer::{ImagesToPdf, Orientation, PageSize, exif_orientation, images_to_pdf};

fn file(name: &str) -> Vec<u8> {
    fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/files/images")
            .join(name),
    )
    .unwrap()
}

// The JPEG with an Exif tag that says `orientation` after its first marker.
fn oriented(jpeg: &[u8], orientation: u16, big: bool) -> Vec<u8> {
    let short = |v: u16| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let long = |v: u32| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let mut tiff = if big {
        b"MM\0*".to_vec()
    } else {
        b"II*\0".to_vec()
    };
    tiff.extend(long(8));
    tiff.extend(short(1));
    tiff.extend(short(0x0112));
    tiff.extend(short(3));
    tiff.extend(long(1));
    tiff.extend(short(orientation));
    tiff.extend([0, 0]);
    tiff.extend(long(0));
    let mut body = b"Exif\0\0".to_vec();
    body.extend(tiff);
    let mut out = jpeg[..2].to_vec();
    out.extend([0xFF, 0xE1]);
    out.extend(((body.len() + 2) as u16).to_be_bytes());
    out.extend(body);
    out.extend(&jpeg[2..]);
    out
}

struct Drawn {
    width: usize,
    height: usize,
    pixmap: ozaru_engine::render::Pixmap,
}

impl Drawn {
    fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        let [r, g, b, a] = self.pixmap.pixel(x, y).unwrap();
        let over = |c: u8| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a))) / 255) as u8;
        [over(r), over(g), over(b)]
    }
}

fn draw(data: &[u8], page: usize) -> Drawn {
    let mut document = Document::open(data).unwrap();
    let page = document.page(page).unwrap().clone();
    let limits = document.limits();
    let pixmap = render_page(
        document.resolver(),
        &page,
        &RenderOptions::default(),
        limits,
    )
    .unwrap();
    Drawn {
        width: pixmap.width(),
        height: pixmap.height(),
        pixmap,
    }
}

fn sizes(data: &[u8]) -> Vec<(f64, f64)> {
    let document = Document::open(data).unwrap();
    document
        .pages()
        .iter()
        .map(|page| {
            let area = page.crop_box();
            (area.width(), area.height())
        })
        .collect()
}

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const YELLOW: [u8; 3] = [255, 255, 0];

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 12)
}

// The colors at the four corners of a drawn page, inset by 2 pixels:
// top left, top right, bottom left, bottom right.
fn corners(drawn: &Drawn) -> [[u8; 3]; 4] {
    let (w, h) = (drawn.width - 3, drawn.height - 3);
    [
        drawn.pixel(2, 2),
        drawn.pixel(w, 2),
        drawn.pixel(2, h),
        drawn.pixel(w, h),
    ]
}

#[test]
fn each_picture_is_a_page_as_big_as_the_picture() {
    let jpeg = file("quadrants.jpg");
    let png = file("quadrants.png");
    let data = images_to_pdf(&[&jpeg, &png, &jpeg], &ImagesToPdf::default()).unwrap();
    assert_eq!(sizes(&data), [(32.0, 16.0); 3]);
    for page in 0..3 {
        let drawn = draw(&data, page);
        let colors = corners(&drawn);
        let expected = [RED, GREEN, BLUE, YELLOW];
        for (found, want) in colors.iter().zip(expected) {
            assert!(near(*found, want), "{found:?} is not {want:?}");
        }
    }
}

#[test]
fn the_exif_tag_turns_the_picture() {
    let jpeg = file("quadrants.jpg");
    // Where the top left and the top right of the pixels are shown, as the
    // Exif standard says, for each tag.
    let tl_at = [0, 1, 3, 2, 0, 1, 3, 2];
    let tr_at = [1, 0, 2, 3, 2, 3, 1, 0];
    for orientation in 1..=8u16 {
        for big in [false, true] {
            let data = oriented(&jpeg, orientation, big);
            assert_eq!(exif_orientation(&data), orientation);
            let pdf = images_to_pdf(&[&data], &ImagesToPdf::default()).unwrap();
            let size = sizes(&pdf)[0];
            assert_eq!(
                size,
                if orientation >= 5 {
                    (16.0, 32.0)
                } else {
                    (32.0, 16.0)
                }
            );
            let colors = corners(&draw(&pdf, 0));
            let index = usize::from(orientation - 1);
            assert!(
                near(colors[tl_at[index]], RED),
                "tag {orientation}: {colors:?}"
            );
            assert!(
                near(colors[tr_at[index]], GREEN),
                "tag {orientation}: {colors:?}"
            );
        }
    }
}

#[test]
fn dpi_and_margin_make_the_page() {
    let png = file("quadrants.png");
    let options = ImagesToPdf {
        size: PageSize::Image { dpi: 144.0 },
        margin: 4.0,
        ..ImagesToPdf::default()
    };
    let data = images_to_pdf(&[&png], &options).unwrap();
    assert_eq!(sizes(&data), [(16.0 + 8.0, 8.0 + 8.0)]);
    let drawn = draw(&data, 0);
    assert_eq!(drawn.pixel(1, 1), [255, 255, 255]);
    assert!(near(drawn.pixel(6, 6), RED));
}

#[test]
fn a_fixed_size_fits_and_centers_the_picture() {
    let png = file("quadrants.png");
    let a4 = PageSize::Fixed {
        width: 595.0,
        height: 842.0,
    };
    // The picture is wider than tall: the page is turned to landscape.
    let data = images_to_pdf(
        &[&png],
        &ImagesToPdf {
            size: a4,
            margin: 20.0,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(sizes(&data), [(842.0, 595.0)]);
    let drawn = draw(&data, 0);
    // 802 by 555 room: 32 by 16 pixels scale by 25: 800 by 400, centered.
    assert_eq!(drawn.pixel(5, 5), [255, 255, 255]);
    assert!(near(drawn.pixel(60, 220), RED));
    assert!(near(drawn.pixel(842 - 60, 595 - 220), YELLOW));
    assert_eq!(drawn.pixel(400, 80), [255, 255, 255]);
    // Forced portrait.
    let options = ImagesToPdf {
        size: a4,
        orientation: Orientation::Portrait,
        ..Default::default()
    };
    assert_eq!(
        sizes(&images_to_pdf(&[&png], &options).unwrap()),
        [(595.0, 842.0)]
    );
}

#[test]
fn files_that_are_not_pictures_make_nothing() {
    let png = file("quadrants.png");
    let error = images_to_pdf(&[&png, b"not a picture"], &ImagesToPdf::default()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::UnsupportedImage);
    let mut damaged = png.clone();
    damaged.truncate(30);
    assert!(images_to_pdf(&[&damaged], &ImagesToPdf::default()).is_err());
}

#[test]
fn no_pictures_is_an_error_and_odd_numbers_are_made_sane() {
    assert!(images_to_pdf(&[], &ImagesToPdf::default()).is_err());
    let png = file("quadrants.png");
    let options = ImagesToPdf {
        size: PageSize::Image { dpi: f64::NAN },
        margin: -5.0,
        ..Default::default()
    };
    assert_eq!(
        sizes(&images_to_pdf(&[&png], &options).unwrap()),
        [(32.0, 16.0)]
    );
}

fn engine_file(folder: &str, name: &str) -> Vec<u8> {
    fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/files")
            .join(folder)
            .join(name),
    )
    .unwrap()
}

#[test]
fn bmp_gif_and_tiff_are_pages_and_each_page_of_a_tiff_is_one() {
    let bmp = engine_file("bmp", "rgb24.bmp");
    let gif = engine_file("gif", "transparent.gif");
    let tiff = engine_file("tiff", "pages.tif");
    let fax = engine_file("tiff", "bilevel-g4.tif");
    let data = images_to_pdf(&[&bmp, &gif, &tiff, &fax], &ImagesToPdf::default()).unwrap();
    assert_eq!(
        sizes(&data),
        [
            (37.0, 23.0),
            (61.0, 47.0),
            (45.0, 33.0),
            (33.0, 45.0),
            (45.0, 33.0),
            (90.0, 40.0)
        ]
    );
    // The pages of the TIFF are different pictures.
    let document = Document::open(&data).unwrap();
    assert_eq!(document.page_count(), 6);
}

#[test]
fn a_jpeg_2000_picture_is_a_page() {
    let jp2 = engine_file("jpx", "rgba-lossless.jp2");
    let j2k = engine_file("jpx", "rgb-lossless-j2k.j2k");
    let data = images_to_pdf(&[&jp2, &j2k], &ImagesToPdf::default()).unwrap();
    assert_eq!(sizes(&data), [(83.0, 61.0), (83.0, 61.0)]);
}
