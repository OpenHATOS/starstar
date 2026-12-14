//! Voronoi diagram construction and parity wrapper over `boostvoronoi`.
//!
//! Matches `Boost.Polygon` `voronoi_diagram` used by `PrusaSlicer` 2.9.7
//! (`src/libslic3r/Geometry/Voronoi.hpp`).

pub use boostvoronoi;
pub use boostvoronoi::BvError;
use boostvoronoi::builder::Builder;
use boostvoronoi::diagram::Diagram;
use boostvoronoi::geometry::{Line as BvLine, Point as BvPoint};

use crate::{Line, Point};

/// A cell's `source` index and its finite incident edge endpoints `[x0, y0, x1, y1]`,
/// matching the `oracle.cpp` Voronoi record format.
#[derive(Debug, Clone, PartialEq)]
pub struct VoronoiCellRecord {
    pub source: usize,
    pub edges: Vec<[f64; 4]>,
}

/// Voronoi diagram over scaled integer points and segments (`Coord = i32`).
#[derive(Debug, Default)]
pub struct VoronoiDiagram {
    inner: Diagram,
}

impl VoronoiDiagram {
    /// Construct a Voronoi diagram from scaled integer points.
    ///
    /// # Errors
    /// Returns `BvError` if `boostvoronoi` rejects the input geometry.
    pub fn from_points(points: &[Point]) -> Result<Self, BvError> {
        let bv_points: Vec<BvPoint<i32>> = points.iter().map(|p| BvPoint::new(p.x, p.y)).collect();
        let builder = Builder::<i32>::default().with_vertices(bv_points.iter())?;
        Ok(Self {
            inner: builder.build()?,
        })
    }

    /// Construct a Voronoi diagram from scaled integer segments.
    ///
    /// # Errors
    /// Returns `BvError` if `boostvoronoi` rejects the input geometry.
    pub fn from_segments(segments: &[Line]) -> Result<Self, BvError> {
        let bv_segments: Vec<BvLine<i32>> = segments
            .iter()
            .map(|seg| {
                BvLine::new(
                    BvPoint::new(seg[0].x, seg[0].y),
                    BvPoint::new(seg[1].x, seg[1].y),
                )
            })
            .collect();
        let builder = Builder::<i32>::default().with_segments(bv_segments.iter())?;
        Ok(Self {
            inner: builder.build()?,
        })
    }

    /// Construct a Voronoi diagram from both points and segments.
    ///
    /// # Errors
    /// Returns `BvError` if `boostvoronoi` rejects the input geometry.
    pub fn from_points_and_segments(points: &[Point], segments: &[Line]) -> Result<Self, BvError> {
        let bv_points: Vec<BvPoint<i32>> = points.iter().map(|p| BvPoint::new(p.x, p.y)).collect();
        let bv_segments: Vec<BvLine<i32>> = segments
            .iter()
            .map(|seg| {
                BvLine::new(
                    BvPoint::new(seg[0].x, seg[0].y),
                    BvPoint::new(seg[1].x, seg[1].y),
                )
            })
            .collect();
        let builder = Builder::<i32>::default()
            .with_vertices(bv_points.iter())?
            .with_segments(bv_segments.iter())?;
        Ok(Self {
            inner: builder.build()?,
        })
    }

    /// Access the underlying `boostvoronoi::diagram::Diagram`.
    #[must_use]
    pub const fn diagram(&self) -> &Diagram {
        &self.inner
    }

    /// Mutably access the underlying `boostvoronoi::diagram::Diagram`.
    pub fn diagram_mut(&mut self) -> &mut Diagram {
        &mut self.inner
    }

    /// Extract each cell's `source` index and finite `[x0, y0, x1, y1]` edges,
    /// matching `oracle.cpp:94-114`.
    #[must_use]
    pub fn cell_records(&self) -> Vec<VoronoiCellRecord> {
        let mut cells = Vec::with_capacity(self.inner.num_cells());
        for cell in self.inner.cells() {
            let mut edges = Vec::new();
            if let Some(start_edge) = cell.get_incident_edge() {
                let mut edge_id = start_edge;
                loop {
                    if self.inner.edge_is_finite(edge_id).unwrap_or(false)
                        && let (Ok(Some(v0_id)), Ok(Some(v1_id))) = (
                            self.inner.edge_get_vertex0(edge_id),
                            self.inner.edge_get_vertex1(edge_id),
                        )
                        && let (Ok(v0), Ok(v1)) =
                            (self.inner.vertex(v0_id), self.inner.vertex(v1_id))
                    {
                        edges.push([v0.x(), v0.y(), v1.x(), v1.y()]);
                    }
                    match self.inner.edge_get_next(edge_id) {
                        Ok(next) if next != start_edge => edge_id = next,
                        _ => break,
                    }
                }
            }
            cells.push(VoronoiCellRecord {
                source: cell.source_index().usize(),
                edges,
            });
        }
        cells
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_points_match_boost_polygon_cell_order() {
        let pts = [
            Point::new(0, 0),
            Point::new(10, 0),
            Point::new(10, 10),
            Point::new(0, 10),
        ];
        let vd = VoronoiDiagram::from_points(&pts).expect("voronoi square");
        let records = vd.cell_records();
        let sources: Vec<usize> = records.iter().map(|c| c.source).collect();
        assert_eq!(sources, vec![0, 3, 1, 2]);
        assert!(records.iter().all(|c| c.edges.is_empty()));
        assert_eq!(vd.diagram().num_vertices(), 1);
        let center = &vd.diagram().vertices()[0];
        assert!((center.x() - 5.0).abs() < 1e-12);
        assert!((center.y() - 5.0).abs() < 1e-12);
    }

    #[test]
    fn five_points_produce_finite_edges() {
        let pts = [
            Point::new(0, 0),
            Point::new(10, 0),
            Point::new(10, 10),
            Point::new(0, 10),
            Point::new(5, 5),
        ];
        let vd = VoronoiDiagram::from_points(&pts).expect("voronoi 5 points");
        let records = vd.cell_records();
        assert_eq!(records.len(), 5);
        // The center point's cell is bounded by 4 finite edges.
        let center_cell = records.iter().find(|c| c.source == 4).expect("center cell");
        assert_eq!(center_cell.edges.len(), 4);
    }

    #[test]
    fn four_segment_square_produces_medial_axis() {
        let p0 = Point::new(0, 0);
        let p1 = Point::new(10, 0);
        let p2 = Point::new(10, 10);
        let p3 = Point::new(0, 10);
        let segs = [[p0, p1], [p1, p2], [p2, p3], [p3, p0]];
        let vd = VoronoiDiagram::from_segments(&segs).expect("voronoi segments");
        assert!(vd.diagram().num_edges() > 0);
        assert!(
            vd.diagram()
                .vertices()
                .iter()
                .any(|v| (v.x() - 5.0).abs() < 1e-9 && (v.y() - 5.0).abs() < 1e-9)
        );
    }
}
