//! `ADMesh` normal direction and value repair.
//!
//! Translated from `bundled_deps/admesh/admesh/normals.cpp` of `PrusaSlicer`
//! `version_2.9.7`.
//! Copyright (C) 1995, 1996 Anthony D. Martin; 2013, 2014 `ADMesh` contributors
//! (`GPL-2.0-or-later`).

use super::StlFile;
use super::util::{stl_calculate_normal, stl_normalize_vector};

#[allow(clippy::cast_sign_loss)]
fn reverse_facet(stl: &mut StlFile, facet_num: usize) {
    stl.stats.facets_reversed += 1;

    let neighbor = stl.neighbors_start[facet_num].neighbor;
    let vnot = stl.neighbors_start[facet_num].which_vertex_not;

    stl.facet_start[facet_num].vertex.swap(0, 1);

    if neighbor[0] != -1 {
        let nb = neighbor[0] as usize;
        let idx = (vnot[0] as usize + 1) % 3;
        stl.neighbors_start[nb].which_vertex_not[idx] =
            (stl.neighbors_start[nb].which_vertex_not[idx] + 3) % 6;
    }
    if neighbor[1] != -1 {
        let nb = neighbor[1] as usize;
        let idx = (vnot[1] as usize + 1) % 3;
        stl.neighbors_start[nb].which_vertex_not[idx] =
            (stl.neighbors_start[nb].which_vertex_not[idx] + 4) % 6;
    }
    if neighbor[2] != -1 {
        let nb = neighbor[2] as usize;
        let idx = (vnot[2] as usize + 1) % 3;
        stl.neighbors_start[nb].which_vertex_not[idx] =
            (stl.neighbors_start[nb].which_vertex_not[idx] + 2) % 6;
    }

    stl.neighbors_start[facet_num].neighbor[1] = neighbor[2];
    stl.neighbors_start[facet_num].neighbor[2] = neighbor[1];
    stl.neighbors_start[facet_num].which_vertex_not[1] = vnot[2];
    stl.neighbors_start[facet_num].which_vertex_not[2] = vnot[1];

    stl.neighbors_start[facet_num].which_vertex_not[0] =
        (stl.neighbors_start[facet_num].which_vertex_not[0] + 3) % 6;
    stl.neighbors_start[facet_num].which_vertex_not[1] =
        (stl.neighbors_start[facet_num].which_vertex_not[1] + 3) % 6;
    stl.neighbors_start[facet_num].which_vertex_not[2] =
        (stl.neighbors_start[facet_num].which_vertex_not[2] + 3) % 6;
}

fn check_normal_vector(stl: &mut StlFile, facet_num: usize, normal_fix_flag: bool) -> bool {
    const EPS: f32 = 0.001_f32;
    let facet = &mut stl.facet_start[facet_num];
    let mut normal = stl_calculate_normal(facet);
    stl_normalize_vector(&mut normal);

    let dif = [
        (normal[0] - facet.normal[0]).abs(),
        (normal[1] - facet.normal[1]).abs(),
        (normal[2] - facet.normal[2]).abs(),
    ];
    if dif[0] < EPS && dif[1] < EPS && dif[2] < EPS {
        facet.normal = normal;
        return false;
    }

    let mut test_norm = facet.normal;
    stl_normalize_vector(&mut test_norm);
    let dif = [
        (normal[0] - test_norm[0]).abs(),
        (normal[1] - test_norm[1]).abs(),
        (normal[2] - test_norm[2]).abs(),
    ];
    if dif[0] < EPS && dif[1] < EPS && dif[2] < EPS {
        if normal_fix_flag {
            facet.normal = normal;
            stl.stats.normals_fixed += 1;
        }
        return false;
    }

    test_norm[0] *= -1.0_f32;
    test_norm[1] *= -1.0_f32;
    test_norm[2] *= -1.0_f32;
    let dif = [
        (normal[0] - test_norm[0]).abs(),
        (normal[1] - test_norm[1]).abs(),
        (normal[2] - test_norm[2]).abs(),
    ];
    if dif[0] < EPS && dif[1] < EPS && dif[2] < EPS {
        if normal_fix_flag {
            facet.normal = normal;
            stl.stats.normals_fixed += 1;
        }
        return true;
    }
    if normal_fix_flag {
        facet.normal = normal;
        stl.stats.normals_fixed += 1;
    }
    false
}

/// `stl_fix_normal_directions` (`normals.cpp:115-222`).
#[allow(clippy::cast_sign_loss)]
pub(crate) fn stl_fix_normal_directions(stl: &mut StlFile) {
    let n_facets = stl.stats.number_of_facets as usize;
    if n_facets == 0 {
        return;
    }

    let mut stack: Vec<usize> = Vec::new();
    let mut norm_sw = vec![false; n_facets];
    let mut reversed_ids: Vec<usize> = Vec::with_capacity(n_facets);

    let mut facet_num = 0usize;
    if check_normal_vector(stl, 0, false) {
        reverse_facet(stl, 0);
        reversed_ids.push(0);
    }
    norm_sw[facet_num] = true;
    let mut checked = 1usize;

    loop {
        let mut force_exit = false;
        for j in 0..3 {
            let vnot = stl.neighbors_start[facet_num].which_vertex_not[j];
            let nb = stl.neighbors_start[facet_num].neighbor[j];
            if vnot > 2 && nb != -1 {
                let nb_idx = nb as usize;
                if norm_sw[nb_idx] {
                    for &id in reversed_ids.iter().rev() {
                        reverse_facet(stl, id);
                    }
                    force_exit = true;
                    break;
                }
                reverse_facet(stl, nb_idx);
                reversed_ids.push(nb_idx);
            }
            let nb_after = stl.neighbors_start[facet_num].neighbor[j];
            if nb_after != -1 {
                let nb_idx = nb_after as usize;
                if !norm_sw[nb_idx] {
                    stack.push(nb_idx);
                }
            }
        }

        if force_exit {
            break;
        }

        if let Some(next_facet) = stack.pop() {
            facet_num = next_facet;
            if !norm_sw[facet_num] {
                norm_sw[facet_num] = true;
                checked += 1;
            }
        } else {
            stl.stats.number_of_parts += 1;
            if checked >= n_facets {
                break;
            }
            for (i, done) in norm_sw.iter_mut().enumerate() {
                if !*done {
                    facet_num = i;
                    if check_normal_vector(stl, i, false) {
                        reverse_facet(stl, i);
                        reversed_ids.push(i);
                    }
                    *done = true;
                    checked += 1;
                    break;
                }
            }
        }
    }
}

/// `stl_fix_normal_values` (`normals.cpp:224-228`).
pub(crate) fn stl_fix_normal_values(stl: &mut StlFile) {
    for i in 0..stl.facet_start.len() {
        check_normal_vector(stl, i, true);
    }
}

/// `stl_reverse_all_facets` (`normals.cpp:230-239`).
pub(crate) fn stl_reverse_all_facets(stl: &mut StlFile) {
    for i in 0..stl.facet_start.len() {
        reverse_facet(stl, i);
        let mut normal = stl_calculate_normal(&stl.facet_start[i]);
        stl_normalize_vector(&mut normal);
        stl.facet_start[i].normal = normal;
    }
}
