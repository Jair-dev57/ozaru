//! Images: the image XObjects and inline images of a page, what they are and
//! their data (ISO 32000-2, section 8.9), and the files they make.

mod bmp;
mod color;
mod description;
mod document;
mod encode;
mod export;
mod gif;
mod jpeg_write;
mod png;
mod png_read;
mod tiff;

pub use bmp::read_bmp;
pub use color::{ColorSpace, color_key_opacity, pixels, read_color_space, resampled};
pub(crate) use description::decode_jpx_image;
pub(crate) use description::read_image_alone;
pub use description::{ImageData, ImageDescription, describe_image, read_image};
pub use document::{PageImage, PageImages, document_image_placements, document_images};
pub use encode::{write_bmp, write_pnm, write_tiff};
pub use export::{ImageFile, ImageFormat, image_file};
pub use gif::read_gif;
pub use jpeg_write::write_jpeg;
pub use png::{PngColor, with_dpi, write_png, write_png_level};
pub use png_read::{DecodedPng, read_png};
pub use tiff::read_tiff;
