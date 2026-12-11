#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names
)]

use image::RgbaImage;

use crate::model::Mesh;

/// Ambient fraction of the Lambert shading.
const AMBIENT: f32 = 0.3;
/// Empty border kept around the model on each side, as a fraction of the image.
const MARGIN: f32 = 0.05;
/// Camera azimuth in radians: 45 degrees, front-right.
const AZIMUTH: f32 = std::f32::consts::FRAC_PI_4;
/// Camera elevation in degrees.
const ELEVATION: f32 = 35.0;

/// Renders an orthographic thumbnail of `mesh` as a transparent RGBA image.
///
/// The camera looks at the model from 45 degrees to the right of the front and
/// 35 degrees above the horizontal. The projected model is fitted into the
/// image with a five percent margin. Triangles are flat-shaded with a Lambert
/// term, using `color` for every surface.
#[must_use]
pub fn render(mesh: &Mesh, width: u16, height: u16, color: [u8; 3]) -> RgbaImage {
    // PrusaSlicer clears transparent thumbnails to a light grey, so naive
    // filtering does not pull black into the silhouette.
    let mut image = RgbaImage::from_pixel(
        u32::from(width),
        u32::from(height),
        image::Rgba([102, 102, 102, 0]),
    );
    let Some(camera) = Camera::new(mesh, width, height) else {
        return image;
    };
    let w = usize::from(width);
    let h = usize::from(height);
    let mut depths = vec![f32::NEG_INFINITY; w * h];
    let pixels: &mut [u8] = &mut image;
    let last_x = (w - 1) as f32;
    let last_y = (h - 1) as f32;
    for triangle in mesh.vertices.as_chunks::<3>().0 {
        let points = [
            triangle[0].position,
            triangle[1].position,
            triangle[2].position,
        ];
        let Some(normal) = normalize(cross(sub(points[1], points[0]), sub(points[2], points[0])))
        else {
            continue;
        };
        // Shade both sides of open meshes consistently.
        let normal = if dot(normal, camera.view) < 0.0 {
            normal.map(|component| -component)
        } else {
            normal
        };
        let light = dot(normal, camera.view).max(0.0);
        let intensity = AMBIENT + (1.0 - AMBIENT) * light;
        let rgb =
            color.map(|channel| (f32::from(channel) * intensity).round().clamp(0.0, 255.0) as u8);
        let a = camera.project(points[0]);
        let b = camera.project(points[1]);
        let c = camera.project(points[2]);
        let area = edge(a[0], a[1], b[0], b[1], c[0], c[1]);
        if area.abs() < 1e-6 {
            continue;
        }
        let min_x = a[0].min(b[0]).min(c[0]).floor().max(0.0);
        let max_x = a[0].max(b[0]).max(c[0]).ceil().min(last_x);
        let min_y = a[1].min(b[1]).min(c[1]).floor().max(0.0);
        let max_y = a[1].max(b[1]).max(c[1]).ceil().min(last_y);
        if min_x > max_x || min_y > max_y {
            continue;
        }
        for y in (min_y as usize)..=(max_y as usize) {
            let py = y as f32 + 0.5;
            let row = y * w;
            for x in (min_x as usize)..=(max_x as usize) {
                let px = x as f32 + 0.5;
                let e0 = edge(b[0], b[1], c[0], c[1], px, py);
                let e1 = edge(c[0], c[1], a[0], a[1], px, py);
                let e2 = edge(a[0], a[1], b[0], b[1], px, py);
                let inside =
                    (e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0) || (e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0);
                if !inside {
                    continue;
                }
                let depth = (e0 * a[2] + e1 * b[2] + e2 * c[2]) / area;
                let index = row + x;
                if depth > depths[index] {
                    depths[index] = depth;
                    pixels[index * 4..index * 4 + 4]
                        .copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                }
            }
        }
    }
    image
}

struct Camera {
    right: [f32; 3],
    up: [f32; 3],
    view: [f32; 3],
    scale: f32,
    center: [f32; 2],
}

impl Camera {
    fn new(mesh: &Mesh, width: u16, height: u16) -> Option<Self> {
        let w = f32::from(width);
        let h = f32::from(height);
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let (sin_azimuth, cos_azimuth) = AZIMUTH.sin_cos();
        let (sin_elevation, cos_elevation) = ELEVATION.to_radians().sin_cos();
        // Print models are Z-up; the camera sits front-right and above them.
        let view = [
            sin_azimuth * cos_elevation,
            -cos_azimuth * cos_elevation,
            sin_elevation,
        ];
        let forward = [-view[0], -view[1], -view[2]];
        let right = normalize(cross(forward, [0.0, 0.0, 1.0]))?;
        let up = normalize(cross(right, forward))?;
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for vertex in &mesh.vertices {
            let point = vertex.position;
            if !point.iter().all(|component| component.is_finite()) {
                return None;
            }
            let x = dot(point, right);
            let y = dot(point, up);
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        let extent_x = max_x - min_x;
        let extent_y = max_y - min_y;
        let available_x = w * (1.0 - 2.0 * MARGIN);
        let available_y = h * (1.0 - 2.0 * MARGIN);
        let scale = match (
            extent_x > f32::EPSILON && extent_x.is_finite(),
            extent_y > f32::EPSILON && extent_y.is_finite(),
        ) {
            (true, true) => (available_x / extent_x).min(available_y / extent_y),
            (true, false) => available_x / extent_x,
            (false, true) => available_y / extent_y,
            (false, false) => return None,
        };
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        Some(Self {
            right,
            up,
            view,
            scale,
            center: [
                w * 0.5 - min_x.midpoint(max_x) * scale,
                h * 0.5 + min_y.midpoint(max_y) * scale,
            ],
        })
    }

    fn project(&self, point: [f32; 3]) -> [f32; 3] {
        let x = dot(point, self.right);
        let y = dot(point, self.up);
        [
            self.center[0] + x * self.scale,
            self.center[1] - y * self.scale,
            dot(point, self.view),
        ]
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(vector: [f32; 3]) -> Option<[f32; 3]> {
    let length = dot(vector, vector).sqrt();
    (length > 0.0 && length.is_finite())
        .then(|| [vector[0] / length, vector[1] / length, vector[2] / length])
}

fn edge(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}
