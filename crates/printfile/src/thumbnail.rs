#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::io::Cursor;

use image::RgbaImage;
use thiserror::Error;

use crate::{model::Mesh, render::render};

/// Output image format of a thumbnail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpg,
    Qoi,
}

/// Size and format of one requested thumbnail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbnailSpec {
    pub width: u16,
    pub height: u16,
    pub format: ImageFormat,
}

/// A rendered and encoded thumbnail.
#[derive(Debug)]
pub struct Thumbnail {
    pub spec: ThumbnailSpec,
    pub data: Vec<u8>,
}

/// A malformed thumbnail specification list.
#[derive(Debug, Error)]
pub enum SpecError {
    #[error("Thumbnail spec '{0}' must look like WxH/FORMAT, for example 313x173/PNG.")]
    Shape(String),
    #[error("Thumbnail size '{0}' must be two positive integers separated by 'x'.")]
    Size(String),
    #[error("Thumbnail format '{0}' is not supported; use PNG, JPG, or QOI.")]
    Format(String),
}

/// An image could not be encoded.
#[derive(Debug, Error)]
pub enum EncodeError {
    #[error(transparent)]
    Image(#[from] image::ImageError),
}

/// Parses a comma-separated list of `WxH/FORMAT` thumbnail specifications.
///
/// Format names and whitespace are case-insensitive. An empty string yields an
/// empty list.
///
/// # Errors
///
/// Returns a [`SpecError`] when an entry is malformed, has a zero dimension, or
/// names an unsupported format.
pub fn parse_specs(value: &str) -> Result<Vec<ThumbnailSpec>, SpecError> {
    let mut specs = Vec::new();
    for entry in value
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
    {
        let Some((size, format)) = entry.split_once('/') else {
            return Err(SpecError::Shape(entry.to_owned()));
        };
        let (width, height) = parse_size(size.trim())?;
        specs.push(ThumbnailSpec {
            width,
            height,
            format: parse_format(format.trim())?,
        });
    }
    Ok(specs)
}

fn parse_size(value: &str) -> Result<(u16, u16), SpecError> {
    let Some((width, height)) = value.split_once(['x', 'X']) else {
        return Err(SpecError::Size(value.to_owned()));
    };
    let parse = |part: &str| {
        part.trim()
            .parse::<u16>()
            .ok()
            .filter(|dimension| *dimension > 0)
    };
    let (Some(width), Some(height)) = (parse(width), parse(height)) else {
        return Err(SpecError::Size(value.to_owned()));
    };
    Ok((width, height))
}

fn parse_format(value: &str) -> Result<ImageFormat, SpecError> {
    if value.eq_ignore_ascii_case("png") {
        Ok(ImageFormat::Png)
    } else if value.eq_ignore_ascii_case("jpg") || value.eq_ignore_ascii_case("jpeg") {
        Ok(ImageFormat::Jpg)
    } else if value.eq_ignore_ascii_case("qoi") {
        Ok(ImageFormat::Qoi)
    } else {
        Err(SpecError::Format(value.to_owned()))
    }
}

/// Reads the first entry of a semicolon-separated color list as `#RRGGBB`.
#[must_use]
pub fn parse_color(value: &str) -> Option<[u8; 3]> {
    let first = value.split(';').next()?.trim();
    let hex = first.strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let channel = |start: usize| u8::from_str_radix(&hex[start..start + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// Renders and encodes every requested thumbnail of `mesh`.
///
/// # Errors
///
/// Returns an [`EncodeError`] when an image cannot be encoded.
pub fn make_thumbnails(
    mesh: &Mesh,
    specs: &[ThumbnailSpec],
    color: [u8; 3],
) -> Result<Vec<Thumbnail>, EncodeError> {
    let mut thumbnails = Vec::with_capacity(specs.len());
    for spec in specs {
        let image = render(mesh, spec.width, spec.height, color);
        thumbnails.push(Thumbnail {
            spec: spec.clone(),
            data: encode(&image, spec.format)?,
        });
    }
    Ok(thumbnails)
}

fn encode(image: &RgbaImage, format: ImageFormat) -> Result<Vec<u8>, EncodeError> {
    let mut cursor = Cursor::new(Vec::new());
    match format {
        ImageFormat::Png => {
            image::DynamicImage::ImageRgba8(image.clone())
                .write_to(&mut cursor, image::ImageFormat::Png)?;
        }
        ImageFormat::Qoi => {
            image::DynamicImage::ImageRgba8(image.clone())
                .write_to(&mut cursor, image::ImageFormat::Qoi)?;
        }
        ImageFormat::Jpg => {
            let rgb = image::RgbImage::from_fn(image.width(), image.height(), |x, y| {
                let pixel = image.get_pixel(x, y);
                let alpha = f32::from(pixel[3]) / 255.0;
                let [red, green, blue, _] = pixel.0;
                image::Rgb([red, green, blue].map(|channel| {
                    (f32::from(channel) * alpha + 255.0 * (1.0 - alpha)).round() as u8
                }))
            });
            image::DynamicImage::ImageRgb8(rgb).write_to(&mut cursor, image::ImageFormat::Jpeg)?;
        }
    }
    Ok(cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::model::Vertex;

    fn cube_mesh() -> Mesh {
        let path = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../prints/cube-12mm/cube-12mm.stl"
        ));
        crate::model::load_path(path).expect("the repository cube loads")
    }

    #[test]
    fn parses_mk4_specs() {
        let specs =
            parse_specs("16x16/QOI, 313x173/QOI, 480x240/QOI, 380x285/PNG").expect("valid specs");
        assert_eq!(specs.len(), 4);
        assert_eq!(
            specs.iter().map(|spec| spec.format).collect::<Vec<_>>(),
            vec![
                ImageFormat::Qoi,
                ImageFormat::Qoi,
                ImageFormat::Qoi,
                ImageFormat::Png
            ]
        );
        assert_eq!((specs[1].width, specs[1].height), (313, 173));
        assert_eq!((specs[3].width, specs[3].height), (380, 285));
    }

    #[test]
    fn rejects_bad_spec() {
        assert!(parse_specs("16x/QOI").is_err());
        assert!(parse_specs("0x16/PNG").is_err());
        assert!(parse_specs("16x16").is_err());
        assert!(parse_specs("16x16/GIF").is_err());
    }

    #[test]
    fn empty_spec_is_empty() {
        assert_eq!(parse_specs("").expect("empty specs"), Vec::new());
        assert_eq!(parse_specs("  ,  ").expect("blank specs"), Vec::new());
    }

    #[test]
    fn formats_are_case_insensitive_and_whitespace_is_ignored() {
        let specs = parse_specs("  16 x 16 / qoi , 380X285/png ").expect("valid specs");
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[0].format, ImageFormat::Qoi);
        assert_eq!(specs[1].format, ImageFormat::Png);
        assert_eq!((specs[0].width, specs[0].height), (16, 16));
    }

    #[test]
    fn cube_thumbnail_has_object_in_center_and_clear_corners() {
        let mesh = cube_mesh();
        let image = render(&mesh, 313, 173, [255, 128, 0]);
        assert_eq!(image.dimensions(), (313, 173));
        assert_eq!(image.get_pixel(156, 86)[3], 255);
        for (x, y) in [(0, 0), (312, 0), (0, 172), (312, 172)] {
            assert_eq!(image.get_pixel(x, y)[3], 0, "corner ({x}, {y}) is opaque");
        }
    }

    #[test]
    fn tall_model_renders_upright() {
        let vertex = |position: [f32; 3]| Vertex {
            position,
            normal: [0.0, -1.0, 0.0],
            color: [1.0; 3],
        };
        let a = vertex([-0.5, 0.0, -3.0]);
        let b = vertex([0.5, 0.0, -3.0]);
        let c = vertex([0.5, 0.0, 3.0]);
        let d = vertex([-0.5, 0.0, 3.0]);
        let mesh = Mesh {
            vertices: vec![a, b, c, a, c, d],
            skipped_faces: Vec::new(),
        };
        let image = render(&mesh, 160, 160, [255, 255, 255]);
        let mut min_x = 160;
        let mut max_x = 0;
        let mut min_y = 160;
        let mut max_y = 0;
        for (x, y, pixel) in image.enumerate_pixels() {
            if pixel[3] > 0 {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
        let width = max_x - min_x;
        let height = max_y - min_y;
        assert!(
            height > width * 2,
            "a Z-up tall model must render tall, got {width}x{height}"
        );
    }

    #[test]
    fn render_is_deterministic() {
        let mesh = cube_mesh();
        let first = render(&mesh, 160, 120, [10, 200, 30]);
        let second = render(&mesh, 160, 120, [10, 200, 30]);
        assert_eq!(first.into_raw(), second.into_raw());
    }

    #[test]
    fn encodes_each_format() {
        let mesh = cube_mesh();
        let specs = parse_specs("64x48/PNG,64x48/QOI,64x48/JPG").expect("valid specs");
        let thumbnails = make_thumbnails(&mesh, &specs, [200, 40, 90]).expect("thumbnails encode");
        assert_eq!(thumbnails.len(), 3);
        assert!(thumbnails[0].data.starts_with(b"\x89PNG"));
        assert!(thumbnails[1].data.starts_with(b"qoif"));
        assert!(thumbnails[2].data.starts_with(&[0xFF, 0xD8]));
        for thumbnail in &thumbnails {
            let decoded =
                image::load_from_memory(&thumbnail.data).expect("thumbnail decodes again");
            assert_eq!(
                (decoded.width(), decoded.height()),
                (
                    u32::from(thumbnail.spec.width),
                    u32::from(thumbnail.spec.height)
                )
            );
        }
    }

    #[test]
    fn parse_color_reads_first_entry() {
        assert_eq!(parse_color("#FF8000;#000000"), Some([255, 128, 0]));
        assert_eq!(parse_color(" #ff8000 "), Some([255, 128, 0]));
        assert_eq!(parse_color("FF8000"), None);
        assert_eq!(parse_color("#FF80"), None);
    }

    #[test]
    #[ignore = "slow in debug; run with --release -- --ignored"]
    fn large_mesh_renders_quickly() {
        let (latitudes, longitudes) = (200_u32, 500_u32);
        let mut vertices = Vec::with_capacity((latitudes * longitudes * 6) as usize);
        let point = |latitude: u32, longitude: u32| {
            let phi = std::f32::consts::PI * (latitude as f32 / latitudes as f32);
            let theta = 2.0 * std::f32::consts::PI * (longitude as f32 / longitudes as f32);
            let position = [phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin()];
            Vertex {
                position,
                normal: position,
                color: [1.0, 1.0, 1.0],
            }
        };
        for latitude in 0..latitudes {
            for longitude in 0..longitudes {
                let a = point(latitude, longitude);
                let b = point(latitude + 1, longitude);
                let c = point(latitude + 1, longitude + 1);
                let d = point(latitude, longitude + 1);
                vertices.extend([a, b, c, a, c, d]);
            }
        }
        assert_eq!(vertices.len(), 600_000);
        let mesh = Mesh {
            vertices,
            skipped_faces: Vec::new(),
        };
        let start = std::time::Instant::now();
        let image = render(&mesh, 480, 240, [255, 255, 255]);
        let elapsed = start.elapsed();
        assert_eq!(image.dimensions(), (480, 240));
        assert!(elapsed.as_secs_f32() < 2.0, "render took {elapsed:?}");
    }
}
