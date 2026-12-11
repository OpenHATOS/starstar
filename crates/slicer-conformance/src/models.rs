//! Deterministic procedural STL models for the corpus.

use std::io::{self, Write};

type Point = [f32; 3];
type Triangle = [Point; 3];

/// Writes a binary STL: 80 zero bytes, the triangle count, then triangles
/// with a zero normal and zero attribute bytes.
///
/// # Errors
///
/// Returns the writer's I/O error.
pub fn write_binary_stl(tris: &[Triangle], w: &mut impl Write) -> io::Result<()> {
    w.write_all(&[0; 80])?;
    w.write_all(
        &u32::try_from(tris.len())
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "too many triangles for binary STL",
                )
            })?
            .to_le_bytes(),
    )?;
    for triangle in tris {
        w.write_all(&[0; 12])?;
        for point in triangle {
            for coordinate in point {
                w.write_all(&coordinate.to_le_bytes())?;
            }
        }
        w.write_all(&0_u16.to_le_bytes())?;
    }
    Ok(())
}

/// The corpus primitives, in a stable order. Each is placed with its minimum
/// corner at the origin.
#[must_use]
pub fn primitives() -> Vec<(&'static str, Vec<Triangle>)> {
    vec![
        ("box-20", box_mesh([0.0, 0.0, 0.0], [20.0, 20.0, 10.0])),
        ("cylinder-r8-h15", cylinder(8.0, 15.0, 64)),
        ("tee", tee()),
        ("thin-wall", box_mesh([0.0, 0.0, 0.0], [40.0, 0.8, 10.0])),
        ("bridge", bridge()),
        ("ramp-30", ramp(30.0)),
        ("ramp-45", ramp(45.0)),
        ("ramp-60", ramp(60.0)),
        ("sphere-r10", sphere(10.0, 24, 48)),
        ("hollow-box", hollow_box()),
    ]
}

fn box_mesh(min: Point, max: Point) -> Vec<Triangle> {
    let mut tris = Vec::with_capacity(12);
    push_box(&mut tris, min, max);
    tris
}

fn push_box(tris: &mut Vec<Triangle>, min: Point, max: Point) {
    let p = |x: usize, y: usize, z: usize| {
        [
            if x == 0 { min[0] } else { max[0] },
            if y == 0 { min[1] } else { max[1] },
            if z == 0 { min[2] } else { max[2] },
        ]
    };
    let (p000, p100, p010, p110) = (p(0, 0, 0), p(1, 0, 0), p(0, 1, 0), p(1, 1, 0));
    let (p001, p101, p011, p111) = (p(0, 0, 1), p(1, 0, 1), p(0, 1, 1), p(1, 1, 1));
    tris.extend([
        [p000, p010, p110],
        [p000, p110, p100],
        [p001, p101, p111],
        [p001, p111, p011],
        [p000, p100, p101],
        [p000, p101, p001],
        [p010, p011, p111],
        [p010, p111, p110],
        [p000, p001, p011],
        [p000, p011, p010],
        [p100, p110, p111],
        [p100, p111, p101],
    ]);
}

/// A solid cylinder with its axis at (r, r), from z=0 to z=h.
#[allow(clippy::cast_precision_loss)]
fn cylinder(radius: f32, height: f32, segments: usize) -> Vec<Triangle> {
    let mut tris = Vec::with_capacity(segments * 4);
    let center = [radius, radius];
    let point = |index: usize, z: f32| {
        let angle = std::f32::consts::TAU * index as f32 / segments as f32;
        [
            center[0] + radius * angle.cos(),
            center[1] + radius * angle.sin(),
            z,
        ]
    };
    for index in 0..segments {
        let next = (index + 1) % segments;
        let a = point(index, 0.0);
        let b = point(next, 0.0);
        let c = point(next, height);
        let d = point(index, height);
        tris.push([a, b, c]);
        tris.push([a, c, d]);
        tris.push([[center[0], center[1], 0.0], b, a]);
        tris.push([[center[0], center[1], height], d, c]);
    }
    tris
}

fn tee() -> Vec<Triangle> {
    let mut tris = Vec::new();
    push_box(&mut tris, [0.0, 0.0, 0.0], [10.0, 10.0, 20.0]);
    push_box(&mut tris, [0.0, 0.0, 20.0], [30.0, 10.0, 25.0]);
    tris
}

fn bridge() -> Vec<Triangle> {
    let mut tris = Vec::new();
    push_box(&mut tris, [0.0, 0.0, 0.0], [5.0, 10.0, 8.0]);
    push_box(&mut tris, [25.0, 0.0, 0.0], [30.0, 10.0, 8.0]);
    push_box(&mut tris, [0.0, 0.0, 8.0], [30.0, 10.0, 10.0]);
    tris
}

/// A wedge rising from the bed at `angle`, 20 mm long and 10 mm wide.
fn ramp(angle: f32) -> Vec<Triangle> {
    let height = 20.0 * angle.to_radians().tan();
    let a = [0.0, 0.0, 0.0];
    let b = [20.0, 0.0, 0.0];
    let c = [20.0, 0.0, height];
    let a2 = [0.0, 10.0, 0.0];
    let b2 = [20.0, 10.0, 0.0];
    let c2 = [20.0, 10.0, height];
    vec![
        // bottom
        [a, a2, b2],
        [a, b2, b],
        // back
        [b, b2, c2],
        [b, c2, c],
        // slope
        [a, c, c2],
        [a, c2, a2],
        // sides
        [a, b, c],
        [a2, c2, b2],
    ]
}

#[allow(clippy::cast_precision_loss)]
fn sphere(radius: f32, rings: usize, segments: usize) -> Vec<Triangle> {
    let mut tris = Vec::with_capacity(rings * segments * 2);
    let center = [radius, radius, radius];
    let point = |ring: usize, segment: usize| {
        let phi = std::f32::consts::PI * ring as f32 / rings as f32;
        let theta = std::f32::consts::TAU * segment as f32 / segments as f32;
        [
            center[0] + radius * phi.sin() * theta.cos(),
            center[1] + radius * phi.sin() * theta.sin(),
            center[2] + radius * phi.cos(),
        ]
    };
    for ring in 0..rings {
        for segment in 0..segments {
            let next = (segment + 1) % segments;
            let a = point(ring, segment);
            let b = point(ring, next);
            let c = point(ring + 1, next);
            let d = point(ring + 1, segment);
            tris.push([a, b, c]);
            tris.push([a, c, d]);
        }
    }
    tris
}

/// A 30×30×15 box with a 20×20 through hole, built from four walls.
fn hollow_box() -> Vec<Triangle> {
    let mut tris = Vec::new();
    push_box(&mut tris, [0.0, 0.0, 0.0], [5.0, 30.0, 15.0]);
    push_box(&mut tris, [25.0, 0.0, 0.0], [30.0, 30.0, 15.0]);
    push_box(&mut tris, [0.0, 0.0, 0.0], [30.0, 5.0, 15.0]);
    push_box(&mut tris, [0.0, 25.0, 0.0], [30.0, 30.0, 15.0]);
    tris
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;

    #[test]
    fn binary_stl_layout() {
        let tris = vec![[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]];
        let mut out = Vec::new();
        write_binary_stl(&tris, &mut out).unwrap();
        assert_eq!(out.len(), 84 + 50);
        assert_eq!(u32::from_le_bytes(out[80..84].try_into().unwrap()), 1);
    }

    #[test]
    fn primitives_are_deterministic() {
        for (name, first) in primitives() {
            let (_, second) = primitives()
                .into_iter()
                .find(|(other, _)| *other == name)
                .unwrap();
            assert_eq!(first, second, "{name}");
            assert!(!first.is_empty(), "{name}");
        }
        assert_eq!(primitives().len(), 10);
    }

    #[test]
    fn committed_models_match_generator() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/models");
        for (name, tris) in primitives() {
            let mut generated = Vec::new();
            write_binary_stl(&tris, &mut generated).unwrap();
            let committed = std::fs::read(dir.join(format!("{name}.stl")))
                .unwrap_or_else(|e| panic!("{name}.stl: {e}"));
            assert_eq!(committed, generated, "{name}.stl is stale");
        }
    }

    #[test]
    #[ignore = "writes the committed corpus files"]
    fn regenerate_models() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus/models");
        std::fs::create_dir_all(&dir).unwrap();
        for (name, tris) in primitives() {
            let mut out = Vec::new();
            write_binary_stl(&tris, &mut out).unwrap();
            std::fs::write(dir.join(format!("{name}.stl")), out).unwrap();
        }
    }

    #[test]
    fn bundle_is_pinned() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("corpus/datadir/vendor/PrusaResearch.ini");
        let bytes = std::fs::read(&path).expect("vendor bundle");
        let digest = format!("{:x}", sha2::Sha256::digest(&bytes));
        assert_eq!(
            digest,
            "9ec670360fbd7610370f903b7bc1bac567ae8224ba343e7e51f5585bb41d30e6"
        );
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.lines()
                .any(|line| line.trim() == "config_version = 2.5.16")
        );
    }
}
