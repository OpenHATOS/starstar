//! `ADMesh` facet edge connectivity, nearby vertex welding, and cleanup.
//!
//! Translated from `bundled_deps/admesh/admesh/connect.cpp` of `PrusaSlicer`
//! `version_2.9.7`.
//! Copyright (C) 1995, 1996 Anthony D. Martin; 2013, 2014 `ADMesh` contributors
//! (`GPL-2.0-or-later`).

use super::{StlFile, StlNeighbors, Vec3f};

#[derive(Clone, Copy)]
struct HashEdge {
    key: [u32; 6],
    facet_number: i32,
    which_edge: usize,
}

impl HashEdge {
    fn hash(&self, m: usize) -> usize {
        let a = self.key[0] / 11 + self.key[1] / 7 + self.key[2] / 3;
        let b = self.key[3] / 11 + self.key[4] / 7 + self.key[5] / 3;
        ((a ^ b) as usize) % m
    }

    #[inline]
    fn vertex_lower(a: Vec3f, b: Vec3f) -> bool {
        if a[0] != b[0] {
            a[0] < b[0]
        } else if a[1] != b[1] {
            a[1] < b[1]
        } else {
            a[2] < b[2]
        }
    }

    #[inline]
    fn canonical_f32_bits(v: f32) -> u32 {
        let bits = v.to_bits();
        if bits == 0x8000_0000 { 0 } else { bits }
    }

    fn load_exact(&mut self, stl: &mut StlFile, mut a: Vec3f, mut b: Vec3f) {
        let max_diff = (a[0] - b[0])
            .abs()
            .max((a[1] - b[1]).abs())
            .max((a[2] - b[2]).abs());
        stl.stats.shortest_edge = stl.stats.shortest_edge.min(max_diff);

        if !Self::vertex_lower(a, b) {
            std::mem::swap(&mut a, &mut b);
            self.which_edge += 3;
        }
        self.key = [
            Self::canonical_f32_bits(a[0]),
            Self::canonical_f32_bits(a[1]),
            Self::canonical_f32_bits(a[2]),
            Self::canonical_f32_bits(b[0]),
            Self::canonical_f32_bits(b[1]),
            Self::canonical_f32_bits(b[2]),
        ];
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn load_nearby(&mut self, stl: &StlFile, a: Vec3f, b: Vec3f, tolerance: f32) -> bool {
        let mut v1 = [
            ((a[0] - stl.stats.min[0]) / tolerance) as i32,
            ((a[1] - stl.stats.min[1]) / tolerance) as i32,
            ((a[2] - stl.stats.min[2]) / tolerance) as i32,
        ];
        let mut v2 = [
            ((b[0] - stl.stats.min[0]) / tolerance) as i32,
            ((b[1] - stl.stats.min[1]) / tolerance) as i32,
            ((b[2] - stl.stats.min[2]) / tolerance) as i32,
        ];
        if v1 == v2 {
            return false;
        }
        let lower = if v1[0] != v2[0] {
            v1[0] < v2[0]
        } else if v1[1] != v2[1] {
            v1[1] < v2[1]
        } else {
            v1[2] < v2[2]
        };
        if !lower {
            std::mem::swap(&mut v1, &mut v2);
            self.which_edge += 3;
        }
        self.key = [
            v1[0] as u32,
            v1[1] as u32,
            v1[2] as u32,
            v2[0] as u32,
            v2[1] as u32,
            v2[2] as u32,
        ];
        true
    }
}

struct HashTableEdges {
    heads: Vec<Vec<HashEdge>>,
}

impl HashTableEdges {
    fn new(nr_faces: usize) -> Self {
        const PRIMES: &[usize] = &[
            98_317,
            196_613,
            393_241,
            786_433,
            1_572_869,
            3_145_739,
            6_291_469,
            12_582_917,
            25_165_843,
            50_331_653,
            100_663_319,
            201_326_611,
            402_653_189,
            805_306_457,
            1_610_612_741,
        ];
        let target = nr_faces * 3 * 2;
        let idx = PRIMES.partition_point(|&p| p < target);
        let m = PRIMES[idx.min(PRIMES.len() - 1)];
        Self {
            heads: vec![Vec::new(); m],
        }
    }

    fn insert_edge<F>(&mut self, edge: HashEdge, mut match_neighbors: F)
    where
        F: FnMut(HashEdge, HashEdge),
    {
        let chain_number = edge.hash(self.heads.len());
        let chain = &mut self.heads[chain_number];
        // Note: `connect.cpp` prepends new edges or searches from head; since
        // we push to the front (index 0) or back, searching forward matches
        // `connect.cpp` insertion order when we insert at 0 (or search from 0
        // and append to back — wait: `connect.cpp` inserts at head when empty
        // and appends at tail when non-empty, so `Vec` push/remove(pos) is identical!).
        if let Some(pos) = chain
            .iter()
            .position(|other| other.facet_number != edge.facet_number && other.key == edge.key)
        {
            let matched = chain.remove(pos);
            match_neighbors(edge, matched);
        } else {
            chain.push(edge);
        }
    }
}

#[allow(clippy::cast_sign_loss)]
fn record_neighbors(stl: &mut StlFile, edge_a: HashEdge, edge_b: HashEdge) {
    let fa = edge_a.facet_number as usize;
    let fb = edge_b.facet_number as usize;
    let ea = edge_a.which_edge % 3;
    let eb = edge_b.which_edge % 3;

    stl.neighbors_start[fa].neighbor[ea] = edge_b.facet_number;
    stl.neighbors_start[fa].which_vertex_not[ea] = ((edge_b.which_edge + 2) % 3) as i8;

    stl.neighbors_start[fb].neighbor[eb] = edge_a.facet_number;
    stl.neighbors_start[fb].which_vertex_not[eb] = ((edge_a.which_edge + 2) % 3) as i8;

    if (edge_a.which_edge < 3 && edge_b.which_edge < 3)
        || (edge_a.which_edge > 2 && edge_b.which_edge > 2)
    {
        stl.neighbors_start[fa].which_vertex_not[ea] += 3;
        stl.neighbors_start[fb].which_vertex_not[eb] += 3;
    }

    stl.stats.connected_edges += 2;
    for &f in &[fa, fb] {
        match stl.neighbors_start[f].num_neighbors() {
            1 => stl.stats.connected_facets_1_edge += 1,
            2 => stl.stats.connected_facets_2_edge += 1,
            3 => stl.stats.connected_facets_3_edge += 1,
            _ => unreachable!("num_neighbors in 1..=3"),
        }
    }
}

#[allow(clippy::cast_sign_loss)]
fn change_vertices(stl: &mut StlFile, mut facet_num: usize, mut vnot: usize, new_vertex: Vec3f) {
    let first_facet = facet_num;
    let mut direction = false;
    loop {
        let (pivot_vertex, next_edge) = if vnot > 2 {
            let (pv, ne) = if direction {
                ((vnot + 1) % 3, vnot % 3)
            } else {
                let pv = (vnot + 2) % 3;
                (pv, pv)
            };
            direction = !direction;
            (pv, ne)
        } else if direction {
            let pv = (vnot + 2) % 3;
            (pv, pv)
        } else {
            ((vnot + 1) % 3, vnot)
        };

        stl.facet_start[facet_num].vertex[pivot_vertex] = new_vertex;
        let next_vnot = stl.neighbors_start[facet_num].which_vertex_not[next_edge];
        let next_facet = stl.neighbors_start[facet_num].neighbor[next_edge];
        if next_facet == -1 {
            break;
        }
        vnot = next_vnot as usize;
        facet_num = next_facet as usize;
        if facet_num == first_facet {
            return;
        }
    }
}

#[allow(clippy::cast_sign_loss)]
fn match_neighbors_nearby(stl: &mut StlFile, edge_a: HashEdge, edge_b: HashEdge) {
    record_neighbors(stl, edge_a, edge_b);

    let fa = edge_a.facet_number as usize;
    let fb = edge_b.facet_number as usize;

    let (v1a, v2a) = if edge_a.which_edge < 3 {
        (edge_a.which_edge, (edge_a.which_edge + 1) % 3)
    } else {
        ((edge_a.which_edge + 1) % 3, edge_a.which_edge % 3)
    };
    let (v1b, v2b) = if edge_b.which_edge < 3 {
        (edge_b.which_edge, (edge_b.which_edge + 1) % 3)
    } else {
        ((edge_b.which_edge + 1) % 3, edge_b.which_edge % 3)
    };

    let mut facet1: Option<(usize, usize, Vec3f)> = None;
    if stl.facet_start[fa].vertex[v1a] != stl.facet_start[fb].vertex[v1b] {
        if stl.neighbors_start[fa].neighbor[v1a] == -1
            && stl.neighbors_start[fa].neighbor[(v1a + 2) % 3] == -1
        {
            facet1 = Some((fa, v1a, stl.facet_start[fb].vertex[v1b]));
        } else {
            facet1 = Some((fb, v1b, stl.facet_start[fa].vertex[v1a]));
        }
    }

    let mut facet2: Option<(usize, usize, Vec3f)> = None;
    // Preserves `connect.cpp:324` (`==`) verbatim for admesh parity.
    if stl.facet_start[fa].vertex[v2a] == stl.facet_start[fb].vertex[v2b] {
        if stl.neighbors_start[fa].neighbor[v2a] == -1
            && stl.neighbors_start[fa].neighbor[(v2a + 2) % 3] == -1
        {
            facet2 = Some((fa, v2a, stl.facet_start[fb].vertex[v2b]));
        } else {
            facet2 = Some((fb, v2b, stl.facet_start[fa].vertex[v2a]));
        }
    }

    if let Some((f1, vertex1, new_vertex1)) = facet1 {
        let mut vnot1 = if f1 == fa {
            (edge_a.which_edge + 2) % 3
        } else {
            (edge_b.which_edge + 2) % 3
        };
        if (vnot1 + 2) % 3 == vertex1 {
            vnot1 += 3;
        }
        change_vertices(stl, f1, vnot1, new_vertex1);
    }

    if let Some((f2, vertex2, new_vertex2)) = facet2 {
        let mut vnot2 = if f2 == fa {
            (edge_a.which_edge + 2) % 3
        } else {
            (edge_b.which_edge + 2) % 3
        };
        if (vnot2 + 2) % 3 == vertex2 {
            vnot2 += 3;
        }
        change_vertices(stl, f2, vnot2, new_vertex2);
    }

    stl.stats.edges_fixed += 2;
}

/// `stl_check_facets_exact` (`connect.cpp:432-479`).
#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
pub(crate) fn stl_check_facets_exact(stl: &mut StlFile) {
    stl.stats.connected_edges = 0;
    stl.stats.connected_facets_1_edge = 0;
    stl.stats.connected_facets_2_edge = 0;
    stl.stats.connected_facets_3_edge = 0;

    let mut i = 0usize;
    while i < stl.stats.number_of_facets as usize {
        let v = stl.facet_start[i].vertex;
        if v[0] == v[1] || v[1] == v[2] || v[0] == v[2] {
            stl.stats.number_of_facets -= 1;
            let last = stl.stats.number_of_facets as usize;
            stl.facet_start[i] = stl.facet_start[last];
            stl.facet_start.pop();
            stl.neighbors_start.pop();
            stl.stats.facets_removed += 1;
            stl.stats.degenerate_facets += 1;
        } else {
            i += 1;
        }
    }

    let n_facets = stl.stats.number_of_facets as usize;
    let mut hash_table = HashTableEdges::new(n_facets);
    for neighbor in &mut stl.neighbors_start {
        *neighbor = StlNeighbors::default();
    }

    for i in 0..n_facets {
        let v = stl.facet_start[i].vertex;
        for j in 0..3 {
            let mut edge = HashEdge {
                key: [0; 6],
                facet_number: i as i32,
                which_edge: j,
            };
            edge.load_exact(stl, v[j], v[(j + 1) % 3]);
            hash_table.insert_edge(edge, |a, b| record_neighbors(stl, a, b));
        }
    }
}

/// `stl_check_facets_nearby` (`connect.cpp:481-506`).
#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
pub(crate) fn stl_check_facets_nearby(stl: &mut StlFile, tolerance: f32) {
    let n_facets = stl.stats.number_of_facets as usize;
    if stl.stats.connected_facets_3_edge == stl.stats.number_of_facets as i32 {
        return;
    }
    let mut hash_table = HashTableEdges::new(n_facets);
    for i in 0..n_facets {
        let v = stl.facet_start[i].vertex;
        for j in 0..3 {
            if stl.neighbors_start[i].neighbor[j] == -1 {
                let mut edge = HashEdge {
                    key: [0; 6],
                    facet_number: i as i32,
                    which_edge: j,
                };
                if edge.load_nearby(stl, v[j], v[(j + 1) % 3], tolerance) {
                    hash_table.insert_edge(edge, |a, b| match_neighbors_nearby(stl, a, b));
                }
            }
        }
    }
}

#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
fn remove_facet(stl: &mut StlFile, facet_number: usize) {
    stl.stats.facets_removed += 1;
    let n_nbrs = stl.neighbors_start[facet_number].num_neighbors();
    if n_nbrs >= 3 {
        stl.stats.connected_facets_3_edge -= 1;
    }
    if n_nbrs >= 2 {
        stl.stats.connected_facets_2_edge -= 1;
    }
    if n_nbrs >= 1 {
        stl.stats.connected_facets_1_edge -= 1;
    }

    stl.stats.number_of_facets -= 1;
    let last = stl.stats.number_of_facets as usize;
    if facet_number < last {
        stl.facet_start[facet_number] = stl.facet_start[last];
        let moved_neighbors = stl.neighbors_start[last];
        stl.neighbors_start[facet_number] = moved_neighbors;
        for i in 0..3 {
            let nb = moved_neighbors.neighbor[i];
            if nb != -1 {
                let idx = (moved_neighbors.which_vertex_not[i] as usize + 1) % 3;
                let other = &mut stl.neighbors_start[nb as usize].neighbor[idx];
                if *other != last as i32 {
                    return;
                }
                *other = facet_number as i32;
            }
        }
    }
    stl.facet_start.pop();
    stl.neighbors_start.pop();
}

fn update_connects_remove_1(stl: &mut StlFile, facet_num: usize) {
    match stl.neighbors_start[facet_num].num_neighbors() {
        1 => stl.stats.connected_facets_1_edge -= 1,
        2 => stl.stats.connected_facets_2_edge -= 1,
        3 => stl.stats.connected_facets_3_edge -= 1,
        _ => {}
    }
}

#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
fn remove_degenerate(stl: &mut StlFile, facet: usize) {
    let v = stl.facet_start[facet].vertex;
    let nbr = stl.neighbors_start[facet].neighbor;
    let edge_to_collapse = if v[0] == v[1] {
        if v[1] == v[2] {
            if nbr[0] == -1 {
                0
            } else if nbr[1] == -1 {
                1
            } else {
                2
            }
        } else {
            0
        }
    } else if v[1] == v[2] {
        1
    } else if v[2] == v[0] {
        2
    } else {
        return;
    };

    let edge = [
        (edge_to_collapse + 1) % 3,
        (edge_to_collapse + 2) % 3,
        edge_to_collapse,
    ];
    let neighbor = [nbr[edge[0]], nbr[edge[1]], nbr[edge[2]]];
    let mut vnot = [
        stl.neighbors_start[facet].which_vertex_not[edge[0]],
        stl.neighbors_start[facet].which_vertex_not[edge[1]],
        stl.neighbors_start[facet].which_vertex_not[edge[2]],
    ];

    if neighbor[0] == -1 && neighbor[1] != -1 {
        update_connects_remove_1(stl, neighbor[1] as usize);
    }
    if neighbor[1] == -1 && neighbor[0] != -1 {
        update_connects_remove_1(stl, neighbor[0] as usize);
    }

    if neighbor[0] >= 0 {
        if neighbor[1] >= 0 {
            if vnot[0] > 2 {
                if vnot[1] > 2 {
                    vnot[0] -= 3;
                    vnot[1] -= 3;
                } else {
                    vnot[1] += 3;
                }
            } else if vnot[1] > 2 {
                vnot[0] += 3;
            }
        }
        let n0 = neighbor[0] as usize;
        let idx = (vnot[0] as usize + 1) % 3;
        stl.neighbors_start[n0].neighbor[idx] = if neighbor[0] == neighbor[1] {
            -1
        } else {
            neighbor[1]
        };
        stl.neighbors_start[n0].which_vertex_not[idx] = vnot[1];
    }
    if neighbor[1] >= 0 {
        let n1 = neighbor[1] as usize;
        let idx = (vnot[1] as usize + 1) % 3;
        stl.neighbors_start[n1].neighbor[idx] = if neighbor[0] == neighbor[1] {
            -1
        } else {
            neighbor[0]
        };
        stl.neighbors_start[n1].which_vertex_not[idx] = vnot[0];
    }
    if neighbor[2] >= 0 {
        let n2 = neighbor[2] as usize;
        update_connects_remove_1(stl, n2);
        let idx = (vnot[2] as usize + 1) % 3;
        stl.neighbors_start[n2].neighbor[idx] = -1;
    }

    remove_facet(stl, facet);
}

/// `stl_remove_unconnected_facets` (`connect.cpp:508-650`).
#[allow(clippy::cast_possible_wrap)]
pub(crate) fn stl_remove_unconnected_facets(stl: &mut StlFile) {
    let mut i = 0usize;
    while i < stl.stats.number_of_facets as usize {
        let v = stl.facet_start[i].vertex;
        if v[0] == v[1] || v[0] == v[2] || v[1] == v[2] {
            remove_degenerate(stl, i);
        } else {
            i += 1;
        }
    }

    if stl.stats.connected_facets_1_edge < stl.stats.number_of_facets as i32 {
        let mut i = 0usize;
        while i < stl.stats.number_of_facets as usize {
            if stl.neighbors_start[i].num_neighbors() == 0 {
                remove_facet(stl, i);
            } else {
                i += 1;
            }
        }
    }
}
