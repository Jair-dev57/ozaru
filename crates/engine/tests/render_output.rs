//! Drawing part of a page, on a transparent paper, and saving it as PNG,
//! JPEG, BMP, PNM and TIFF.

use ozaru_engine::Document;
use ozaru_engine::base::{ErrorKind, Limits};
use ozaru_engine::document::Rectangle;
use ozaru_engine::filters::decode_jpeg;
use ozaru_engine::images::{PngColor, read_bmp, read_png, read_tiff};
use ozaru_engine::render::{PictureFormat, PictureOptions, RenderOptions, render_page};

mod common;
use common::{file_with, stream_object};

// A 200 by 100 page: a red square from (20, 20) to (60, 60) and a blue one
// from (120, 40) to (180, 80), in default user space.
fn page() -> Vec<u8> {
    file_with(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string()),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>".to_string(),
        ),
        (
            4,
            stream_object("", "1 0 0 rg 20 20 40 40 re f 0 0 1 rg 120 40 60 40 re f"),
        ),
    ])
}

fn draw(options: &RenderOptions) -> ozaru_engine::render::Pixmap {
    let data = page();
    let mut document = Document::open(&data).unwrap();
    let page = document.page(0).unwrap().clone();
    let limits = document.limits();
    render_page(document.resolver(), &page, options, limits).unwrap()
}

#[test]
fn a_part_of_the_page_is_drawn_at_its_size() {
    let options = RenderOptions {
        scale: 2.0,
        clip: Some(Rectangle::new(110.0, 30.0, 190.0, 90.0)),
        ..RenderOptions::default()
    };
    let pixmap = draw(&options);
    assert_eq!((pixmap.width(), pixmap.height()), (160, 120));
    // The blue square starts 10 points in and 10 points down from the part's
    // top (90 - 80), and there is no red.
    assert_eq!(pixmap.pixel(5, 5).unwrap(), [255, 255, 255, 255]);
    assert_eq!(pixmap.pixel(30, 30).unwrap(), [0, 0, 255, 255]);
    assert!(
        pixmap
            .data()
            .chunks(4)
            .all(|p| p[0] == 255 || p[0] == 0 && p[2] == 255 || p[1] < 255)
    );
    // A part outside the page is an error.
    let data = page();
    let mut document = Document::open(&data).unwrap();
    let page = document.page(0).unwrap().clone();
    let options = RenderOptions {
        clip: Some(Rectangle::new(500.0, 500.0, 600.0, 600.0)),
        ..RenderOptions::default()
    };
    let error = render_page(document.resolver(), &page, &options, Limits::default()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidBox);
}

#[test]
fn transparent_paper_keeps_the_alpha_in_png_and_tiff() {
    let pixmap = draw(&RenderOptions {
        transparent: true,
        ..RenderOptions::default()
    });
    let png = pixmap
        .encode(&PictureOptions {
            alpha: true,
            ..PictureOptions::default()
        })
        .unwrap();
    let decoded = read_png(&png).unwrap();
    let alpha = decoded.alpha.unwrap();
    // Paper is transparent, the squares are solid.
    assert_eq!(alpha[0], 0);
    assert_eq!(alpha[(100 - 40) * 200 + 40], 255);
    let tiff = pixmap
        .encode(&PictureOptions {
            format: PictureFormat::Tiff,
            alpha: true,
            ..PictureOptions::default()
        })
        .unwrap();
    let page = read_tiff(&tiff).unwrap().remove(0);
    assert_eq!(page.alpha.unwrap()[0], 0);
    assert_eq!(
        &page.pixels[((100 - 40) * 200 + 40) * 3..][..3],
        &[255, 0, 0]
    );
}

#[test]
fn every_format_holds_the_same_page() {
    let pixmap = draw(&RenderOptions::default());
    let red_at = ((100 - 40) * 200 + 40) * 3;
    for gray in [false, true] {
        let options = |format| PictureOptions {
            format,
            gray,
            dpi: Some(150),
            ..PictureOptions::default()
        };
        let channels = if gray { 1 } else { 3 };
        let red: &[u8] = if gray { &[76] } else { &[255, 0, 0] };
        let bmp = read_bmp(&pixmap.encode(&options(PictureFormat::Bmp)).unwrap()).unwrap();
        assert_eq!((bmp.width, bmp.height), (200, 100));
        let bmp_pixels: Vec<u8> = if gray && bmp.color == PngColor::Rgb {
            bmp.pixels.chunks(3).map(|p| p[0]).collect()
        } else {
            bmp.pixels.clone()
        };
        assert_eq!(&bmp_pixels[red_at / 3 * channels..][..channels], red);
        let tiff = read_tiff(&pixmap.encode(&options(PictureFormat::Tiff)).unwrap()).unwrap();
        assert_eq!(&tiff[0].pixels[red_at / 3 * channels..][..channels], red);
        let pnm = pixmap.encode(&options(PictureFormat::Pnm)).unwrap();
        let header = if gray {
            "P5\n200 100\n255\n"
        } else {
            "P6\n200 100\n255\n"
        };
        assert!(pnm.starts_with(header.as_bytes()));
        assert_eq!(
            &pnm[header.len() + red_at / 3 * channels..][..channels],
            red
        );
        let jpeg = pixmap.encode(&options(PictureFormat::Jpeg(90))).unwrap();
        let decoded = decode_jpeg(&jpeg, None, 0, Limits::default()).unwrap();
        assert_eq!(decoded.components, channels);
        let at = red_at / 3 * channels;
        for (c, &want) in red.iter().enumerate() {
            assert!(
                decoded.data[at + c].abs_diff(want) < 12,
                "{gray} {:?}",
                &decoded.data[at..at + channels]
            );
        }
        let png = read_png(&pixmap.encode(&options(PictureFormat::Png)).unwrap()).unwrap();
        assert_eq!(png.color, if gray { PngColor::Gray } else { PngColor::Rgb });
        assert_eq!(&png.pixels[at..at + channels], red);
    }
}
