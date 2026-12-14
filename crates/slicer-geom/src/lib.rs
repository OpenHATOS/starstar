//! Geometry types and scaling of `PrusaSlicer` 2.9.7.
//!
//! Translated from `src/libslic3r/{libslic3r.h,Point.hpp,Point.cpp,Polygon.*,
//! Polyline.*,BoundingBox.*,ExPolygon.*}` of tag `version_2.9.7`. `coord_t`
//! is the live `int32_t` typedef; cross products use `i64`.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]
// The casts below are the C++ `coord_t(...)` conversions; truncation and
// saturation bounds are part of the translated semantics.

use std::ops::{Add, AddAssign, Mul, MulAssign, Sub, SubAssign};

pub mod clipper;
pub mod clipper_utils;
pub mod stl_compat;
pub mod voronoi;

/// `coord_t` of `libslic3r.h`.
pub type Coord = i32;
/// `coordf_t` of `libslic3r.h`.
pub type Coordf = f64;
/// Millimetres to scaled units.
pub const SCALING_FACTOR: Coordf = 0.000_001;

/// `scale_` macro: the scaled value before the implicit `coord_t` cast.
#[inline]
#[must_use]
pub fn scale_(value: Coordf) -> Coordf {
    value / SCALING_FACTOR
}

/// `unscale`.
#[inline]
#[must_use]
pub fn unscale(value: Coord) -> Coordf {
    Coordf::from(value) * SCALING_FACTOR
}

/// `fast_round_up`: `floor(a + 0.5)`, with the `0.49999999999999994` quirk.
#[inline]
#[must_use]
#[allow(clippy::float_cmp)]
pub fn fast_round_up(value: Coordf) -> Coord {
    if value == 0.499_999_999_999_999_94 {
        0
    } else {
        // The reference casts an in-range double; saturating here is the
        // defined Rust analogue of that conversion.
        (value + 0.5).floor() as Coord
    }
}

/// A scaled point, `Point` of `Point.hpp`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Point {
    pub x: Coord,
    pub y: Coord,
}

impl Point {
    /// The origin.
    pub const ORIGIN: Self = Self { x: 0, y: 0 };

    /// `Point(coord_t, coord_t)`.
    #[must_use]
    pub const fn new(x: Coord, y: Coord) -> Self {
        Self { x, y }
    }

    /// `Point(double, double)`: rounds each coordinate.
    #[must_use]
    pub fn from_f64(x: Coordf, y: Coordf) -> Self {
        Self {
            x: x.round() as Coord,
            y: y.round() as Coord,
        }
    }

    /// `Point::new_scale`: divides by `SCALING_FACTOR` and truncates.
    #[must_use]
    pub fn new_scale(x: Coordf, y: Coordf) -> Self {
        Self {
            x: scale_(x) as Coord,
            y: scale_(y) as Coord,
        }
    }

    /// The coordinates as doubles.
    #[must_use]
    pub fn to_f64(self) -> (Coordf, Coordf) {
        (Coordf::from(self.x), Coordf::from(self.y))
    }

    /// `Point::rotate(angle, center)`.
    pub fn rotate(&mut self, angle: Coordf, center: Self) {
        let (x, y) = self.to_f64();
        let (cx, cy) = center.to_f64();
        let sin = angle.sin();
        let cos = angle.cos();
        let dx = x - cx;
        let dy = y - cy;
        self.x = fast_round_up(cx + cos * dx - sin * dy);
        self.y = fast_round_up(cy + sin * dx + cos * dy);
    }

    /// The squared Euclidean length in scaled units.
    #[must_use]
    pub fn squared_norm(self) -> i64 {
        i64::from(self.x) * i64::from(self.x) + i64::from(self.y) * i64::from(self.y)
    }

    /// `cast<double>().norm()`: the Euclidean length in scaled units.
    #[must_use]
    pub fn norm(self) -> Coordf {
        let (x, y) = self.to_f64();
        (x * x + y * y).sqrt()
    }
}

impl Add for Point {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl AddAssign for Point {
    fn add_assign(&mut self, rhs: Self) {
        self.x += rhs.x;
        self.y += rhs.y;
    }
}

impl Sub for Point {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl SubAssign for Point {
    fn sub_assign(&mut self, rhs: Self) {
        self.x -= rhs.x;
        self.y -= rhs.y;
    }
}

impl Mul<Coordf> for Point {
    type Output = Self;

    /// `Point::operator*(double)`: rounds like `Point(double, double)`.
    fn mul(self, rhs: Coordf) -> Self {
        Self::from_f64(Coordf::from(self.x) * rhs, Coordf::from(self.y) * rhs)
    }
}

impl MulAssign<Coordf> for Point {
    /// `Point::operator*=(double)`: truncates with the `coord_t` cast.
    fn mul_assign(&mut self, rhs: Coordf) {
        self.x = (Coordf::from(self.x) * rhs) as Coord;
        self.y = (Coordf::from(self.y) * rhs) as Coord;
    }
}

/// A sequence of points, `Points` of `Point.hpp`.
pub type Points = Vec<Point>;
/// One segment, `Line` of `Line.hpp`.
pub type Line = [Point; 2];

/// A closed polyline, `Polygon` of `Polygon.hpp`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Polygon {
    pub points: Points,
}

impl Polygon {
    /// A polygon over `points`.
    #[must_use]
    pub fn new(points: Points) -> Self {
        Self { points }
    }

    /// `Polygon::length`: perimeter length in scaled units.
    #[must_use]
    pub fn length(&self) -> Coordf {
        let mut l = 0.0;
        if self.points.len() > 1 {
            l = (self.points[self.points.len() - 1] - self.points[0]).norm();
            for i in 1..self.points.len() {
                l += (self.points[i] - self.points[i - 1]).norm();
            }
        }
        l
    }

    /// `Polygon::area`: `0.5 * sum(cross2(p1, p2))` in doubles.
    #[must_use]
    pub fn area(&self) -> Coordf {
        polygon_area(&self.points)
    }

    /// `Polygon::is_counter_clockwise`: `ClipperLib::Orientation`.
    #[must_use]
    pub fn is_counter_clockwise(&self) -> bool {
        clipper_area(&self.points) >= 0.0
    }

    /// `Polygon::is_clockwise`.
    #[must_use]
    pub fn is_clockwise(&self) -> bool {
        !self.is_counter_clockwise()
    }

    /// `Polygon::make_counter_clockwise`.
    pub fn make_counter_clockwise(&mut self) -> bool {
        if self.is_counter_clockwise() {
            false
        } else {
            self.points.reverse();
            true
        }
    }

    /// `Polygon::make_clockwise`.
    pub fn make_clockwise(&mut self) -> bool {
        if self.is_counter_clockwise() {
            self.points.reverse();
            true
        } else {
            false
        }
    }

    /// `Polygon::is_valid`: at least 3 vertices.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.points.len() >= 3
    }

    /// `get_extents(polygon)`.
    #[must_use]
    pub fn bounding_box(&self) -> BoundingBox {
        BoundingBox::from_points(&self.points)
    }
}

/// `Polygons`.
pub type Polygons = Vec<Polygon>;

/// An open polyline, `Polyline` of `Polyline.hpp`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Polyline {
    pub points: Points,
}

/// `Polylines`.
pub type Polylines = Vec<Polyline>;

impl Polyline {
    /// A polyline over `points`.
    #[must_use]
    pub fn new(points: Points) -> Self {
        Self { points }
    }

    /// The summed Euclidean length in scaled units.
    #[must_use]
    pub fn length(&self) -> Coordf {
        self.points
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).norm())
            .sum()
    }
}

/// A contour with holes, `ExPolygon` of `ExPolygon.hpp`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExPolygon {
    pub contour: Polygon,
    pub holes: Polygons,
}

impl ExPolygon {
    /// `ExPolygon::area`: contour area minus hole areas (holes have negative area).
    #[must_use]
    pub fn area(&self) -> Coordf {
        let mut a = self.contour.area();
        for hole in &self.holes {
            a -= -hole.area();
        }
        a
    }

    /// `ExPolygon::is_valid`: valid CCW contour and valid CW holes.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        if !self.contour.is_valid() || !self.contour.is_counter_clockwise() {
            return false;
        }
        for hole in &self.holes {
            if !hole.is_valid() || hole.is_counter_clockwise() {
                return false;
            }
        }
        true
    }

    /// `get_extents(ex)`.
    #[must_use]
    pub fn bounding_box(&self) -> BoundingBox {
        let mut bbox = self.contour.bounding_box();
        for hole in &self.holes {
            bbox.merge(&hole.bounding_box());
        }
        bbox
    }
}

/// `ExPolygons`.
pub type ExPolygons = Vec<ExPolygon>;

/// `BoundingBox` of `BoundingBox.hpp`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BoundingBox {
    pub min: Point,
    pub max: Point,
    defined: bool,
}

impl BoundingBox {
    /// An empty box.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            min: Point::ORIGIN,
            max: Point::ORIGIN,
            defined: false,
        }
    }

    /// Whether any point was added.
    #[must_use]
    pub const fn defined(&self) -> bool {
        self.defined
    }

    /// `get_extents` over a point list.
    #[must_use]
    pub fn from_points(points: &[Point]) -> Self {
        let mut bbox = Self::new();
        for point in points {
            bbox.extend(*point);
        }
        bbox
    }

    /// Grows the box by one point.
    pub fn extend(&mut self, point: Point) {
        if self.defined {
            self.min.x = self.min.x.min(point.x);
            self.min.y = self.min.y.min(point.y);
            self.max.x = self.max.x.max(point.x);
            self.max.y = self.max.y.max(point.y);
        } else {
            self.min = point;
            self.max = point;
            self.defined = true;
        }
    }

    /// `merge`.
    pub fn merge(&mut self, other: &Self) {
        if other.defined {
            self.extend(other.min);
            self.extend(other.max);
        }
    }

    /// `size`.
    #[must_use]
    pub fn size(&self) -> Point {
        if self.defined {
            Point::new(self.max.x - self.min.x, self.max.y - self.min.y)
        } else {
            Point::ORIGIN
        }
    }

    /// `inflated`: grows every side by `delta`, rounding the corner.
    #[must_use]
    pub fn inflated(&self, delta: Coord) -> Self {
        if !self.defined {
            return *self;
        }
        Self {
            min: Point::new(self.min.x - delta, self.min.y - delta),
            max: Point::new(self.max.x + delta, self.max.y + delta),
            defined: true,
        }
    }
}

/// `Polygon::area`.
fn polygon_area(points: &[Point]) -> Coordf {
    let mut area = 0.0;
    if points.len() >= 3 {
        let mut p1 = points[points.len() - 1].to_f64();
        for point in points {
            let p2 = point.to_f64();
            area += p1.0 * p2.1 - p1.1 * p2.0;
            p1 = p2;
        }
    }
    0.5 * area
}

/// `ClipperLib::Area`, whose sign defines `Orientation`.
fn clipper_area(points: &[Point]) -> Coordf {
    let size = points.len();
    if size < 3 {
        return 0.0;
    }
    let mut area = 0.0;
    let mut j = size - 1;
    for (i, point) in points.iter().enumerate() {
        area += (Coordf::from(points[j].x) + Coordf::from(point.x))
            * (Coordf::from(points[j].y) - Coordf::from(point.y));
        j = i;
    }
    -area * 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_scale_truncates_and_from_f64_rounds() {
        assert_eq!(Point::new_scale(10.0, 0.0), Point::new(10_000_000, 0));
        assert_eq!(Point::new_scale(0.000_000_6, 0.0), Point::new(0, 0));
        assert_eq!(Point::from_f64(scale_(0.000_000_6), 0.0), Point::new(1, 0));
        assert_eq!(Point::new_scale(-0.000_000_6, 0.0), Point::new(0, 0));
        assert_eq!(unscale(10_000_000), 10.0);
    }

    #[test]
    fn fast_round_matches_cpp() {
        assert_eq!(fast_round_up(0.4), 0);
        assert_eq!(fast_round_up(0.5), 1);
        assert_eq!(fast_round_up(0.499_999_999_999_999_94), 0);
        assert_eq!(fast_round_up(-0.5), 0);
    }

    #[test]
    fn rotate_uses_floor_plus_half() {
        let mut point = Point::new(10_000_000, 0);
        point.rotate(std::f64::consts::FRAC_PI_2, Point::ORIGIN);
        assert_eq!(point, Point::new(0, 10_000_000));
    }

    #[test]
    fn area_and_orientation_agree_with_clipper() {
        let square = Polygon::new(vec![
            Point::new(0, 0),
            Point::new(1_000_000, 0),
            Point::new(1_000_000, 1_000_000),
            Point::new(0, 1_000_000),
        ]);
        assert!((square.area() - 1.0e12).abs() < 1e-6);
        assert!(square.is_counter_clockwise());

        let mut reversed = square.clone();
        reversed.points.reverse();
        assert!((reversed.area() + 1.0e12).abs() < 1e-6);
        assert!(!reversed.is_counter_clockwise());
    }

    #[test]
    fn bounding_box_and_polyline_length() {
        let bbox = BoundingBox::from_points(&[
            Point::new(-1_000_000, 2_000_000),
            Point::new(3_000_000, -4_000_000),
        ]);
        assert_eq!(bbox.min, Point::new(-1_000_000, -4_000_000));
        assert_eq!(bbox.max, Point::new(3_000_000, 2_000_000));
        assert_eq!(bbox.size(), Point::new(4_000_000, 6_000_000));

        let line = Polyline::new(vec![Point::new(0, 0), Point::new(3_000_000, 4_000_000)]);
        assert!((line.length() - 5.0e6).abs() < 1e-6);
    }

    #[test]
    fn expolygon_subtracts_holes() {
        let contour = Polygon::new(vec![
            Point::new(0, 0),
            Point::new(3_000_000, 0),
            Point::new(3_000_000, 3_000_000),
            Point::new(0, 3_000_000),
        ]);
        // Holes in PrusaSlicer are clockwise (negative area).
        let hole = Polygon::new(vec![
            Point::new(1_000_000, 1_000_000),
            Point::new(1_000_000, 2_000_000),
            Point::new(2_000_000, 2_000_000),
            Point::new(2_000_000, 1_000_000),
        ]);
        let expolygon = ExPolygon {
            contour,
            holes: vec![hole],
        };
        assert!(expolygon.is_valid());
        assert!((expolygon.area() - 8.0e12).abs() < 1e-6);
    }

    #[test]
    fn polygon_orientation_length_and_validity() {
        let mut square = Polygon::new(vec![
            Point::new(0, 0),
            Point::new(1_000_000, 0),
            Point::new(1_000_000, 1_000_000),
            Point::new(0, 1_000_000),
        ]);
        assert!(square.is_valid());
        assert!(!square.is_clockwise());
        assert!((square.length() - 4.0e6).abs() < 1e-6);

        assert!(square.make_clockwise());
        assert!(square.is_clockwise());
        assert!(!square.make_clockwise());

        let degenerate = Polygon::new(vec![Point::new(0, 0), Point::new(1_000_000, 0)]);
        assert!(!degenerate.is_valid());
    }

    #[test]
    fn expolygon_is_valid_checks_winding() {
        let ccw = Polygon::new(vec![
            Point::new(0, 0),
            Point::new(3_000_000, 0),
            Point::new(3_000_000, 3_000_000),
            Point::new(0, 3_000_000),
        ]);
        let mut cw = ccw.clone();
        cw.make_clockwise();

        let invalid_contour = ExPolygon {
            contour: cw.clone(),
            holes: vec![],
        };
        assert!(!invalid_contour.is_valid());

        let invalid_hole = ExPolygon {
            contour: ccw.clone(),
            holes: vec![ccw],
        };
        assert!(!invalid_hole.is_valid());
    }
}
