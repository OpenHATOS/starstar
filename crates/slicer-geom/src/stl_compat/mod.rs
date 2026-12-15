//! `libstdc++`-compatible `std::sort` (introsort) and `std::unordered_map` /
//! `std::unordered_set` iteration order.
//!
//! Translated from GCC `libstdc++` `bits/stl_algo.h` (`__sort`,
//! `__introsort_loop`, `__final_insertion_sort`, `__insertion_sort`,
//! `__unguarded_insertion_sort`, `__unguarded_linear_insert`,
//! `__unguarded_partition_pivot`, `__unguarded_partition`,
//! `__move_median_to_first`), `bits/stl_heap.h` (`__make_heap`,
//! `__sort_heap`, `__pop_heap`, `__adjust_heap`, `__push_heap`), and
//! `bits/hashtable.h` / `bits/hashtable_policy.h` (`_Hashtable`,
//! `_Prime_rehash_policy`, `_Hash_bytes`), matching the `PrusaSlicer` 2.9.7
//! Linux `x86_64` build so tied keys sort identically and unordered iteration
//! matches `libstdc++`.
//!
//! `std::nth_element` has no call site in `PrusaSlicer` 2.9.7 `src/` and is
//! omitted per the M3 design amendment.

pub mod unordered;

pub use unordered::{DefaultStdHash, PointHash, StdHasher, UnorderedMap, UnorderedSet};

const THRESHOLD: usize = 16;

/// Sort `slice` in ascending order using `libstdc++` introsort.
pub fn sort<T: Ord>(slice: &mut [T]) {
    sort_by(slice, |a, b| a < b);
}

/// Sort `slice` using a strict-weak-ordering predicate `comp(a, b)` (`a < b`),
/// matching `std::sort(first, last, comp)` in `libstdc++`.
pub fn sort_by<T, F>(slice: &mut [T], mut comp: F)
where
    F: FnMut(&T, &T) -> bool,
{
    if !slice.is_empty() {
        introsort_loop(slice, lg(slice.len()) * 2, &mut comp);
        final_insertion_sort(slice, &mut comp);
    }
}

#[inline]
const fn lg(n: usize) -> usize {
    (usize::BITS - 1 - n.leading_zeros()) as usize
}

fn introsort_loop<T, F>(slice: &mut [T], mut depth_limit: usize, comp: &mut F)
where
    F: FnMut(&T, &T) -> bool,
{
    let mut last = slice.len();
    while last > THRESHOLD {
        if depth_limit == 0 {
            partial_sort(&mut slice[..last], comp);
            return;
        }
        depth_limit -= 1;
        let cut = unguarded_partition_pivot(&mut slice[..last], comp);
        introsort_loop(&mut slice[cut..last], depth_limit, comp);
        last = cut;
    }
}

#[inline]
fn unguarded_partition_pivot<T, F>(slice: &mut [T], comp: &mut F) -> usize
where
    F: FnMut(&T, &T) -> bool,
{
    let mid = slice.len() / 2;
    move_median_to_first(slice, 0, 1, mid, slice.len() - 1, comp);
    unguarded_partition(slice, 1, slice.len(), 0, comp)
}

fn move_median_to_first<T, F>(
    slice: &mut [T],
    result: usize,
    a: usize,
    b: usize,
    c: usize,
    comp: &mut F,
) where
    F: FnMut(&T, &T) -> bool,
{
    if comp(&slice[a], &slice[b]) {
        if comp(&slice[b], &slice[c]) {
            slice.swap(result, b);
        } else if comp(&slice[a], &slice[c]) {
            slice.swap(result, c);
        } else {
            slice.swap(result, a);
        }
    } else if comp(&slice[a], &slice[c]) {
        slice.swap(result, a);
    } else if comp(&slice[b], &slice[c]) {
        slice.swap(result, c);
    } else {
        slice.swap(result, b);
    }
}

fn unguarded_partition<T, F>(
    slice: &mut [T],
    mut first: usize,
    mut last: usize,
    pivot: usize,
    comp: &mut F,
) -> usize
where
    F: FnMut(&T, &T) -> bool,
{
    loop {
        while comp(&slice[first], &slice[pivot]) {
            first += 1;
        }
        last -= 1;
        while comp(&slice[pivot], &slice[last]) {
            last -= 1;
        }
        if first >= last {
            return first;
        }
        slice.swap(first, last);
        first += 1;
    }
}

fn final_insertion_sort<T, F>(slice: &mut [T], comp: &mut F)
where
    F: FnMut(&T, &T) -> bool,
{
    if slice.len() > THRESHOLD {
        insertion_sort(&mut slice[..THRESHOLD], comp);
        unguarded_insertion_sort(slice, THRESHOLD, comp);
    } else {
        insertion_sort(slice, comp);
    }
}

fn insertion_sort<T, F>(slice: &mut [T], comp: &mut F)
where
    F: FnMut(&T, &T) -> bool,
{
    for i in 1..slice.len() {
        if comp(&slice[i], &slice[0]) {
            slice[..=i].rotate_right(1);
        } else {
            unguarded_linear_insert(slice, i, comp);
        }
    }
}

#[inline]
fn unguarded_insertion_sort<T, F>(slice: &mut [T], start: usize, comp: &mut F)
where
    F: FnMut(&T, &T) -> bool,
{
    for i in start..slice.len() {
        unguarded_linear_insert(slice, i, comp);
    }
}

fn unguarded_linear_insert<T, F>(slice: &mut [T], mut last: usize, comp: &mut F)
where
    F: FnMut(&T, &T) -> bool,
{
    while last > 0 && comp(&slice[last], &slice[last - 1]) {
        slice.swap(last, last - 1);
        last -= 1;
    }
}

#[inline]
fn partial_sort<T, F>(slice: &mut [T], comp: &mut F)
where
    F: FnMut(&T, &T) -> bool,
{
    make_heap(slice, comp);
    sort_heap(slice, comp);
}

fn make_heap<T, F>(slice: &mut [T], comp: &mut F)
where
    F: FnMut(&T, &T) -> bool,
{
    let len = slice.len();
    if len < 2 {
        return;
    }
    let mut parent = (len - 2) / 2;
    loop {
        adjust_heap(slice, parent, len, comp);
        if parent == 0 {
            return;
        }
        parent -= 1;
    }
}

fn sort_heap<T, F>(slice: &mut [T], comp: &mut F)
where
    F: FnMut(&T, &T) -> bool,
{
    let mut end = slice.len();
    while end > 1 {
        end -= 1;
        slice.swap(0, end);
        adjust_heap(slice, 0, end, comp);
    }
}

fn adjust_heap<T, F>(slice: &mut [T], mut hole: usize, len: usize, comp: &mut F)
where
    F: FnMut(&T, &T) -> bool,
{
    let top = hole;
    let mut second_child = hole;
    while second_child < (len - 1) / 2 {
        second_child = 2 * (second_child + 1);
        if comp(&slice[second_child], &slice[second_child - 1]) {
            second_child -= 1;
        }
        slice.swap(hole, second_child);
        hole = second_child;
    }
    if (len & 1) == 0 && second_child == (len - 2) / 2 {
        second_child = 2 * (second_child + 1);
        slice.swap(hole, second_child - 1);
        hole = second_child - 1;
    }
    push_heap(slice, hole, top, comp);
}

fn push_heap<T, F>(slice: &mut [T], mut hole: usize, top: usize, comp: &mut F)
where
    F: FnMut(&T, &T) -> bool,
{
    while hole > top {
        let parent = (hole - 1) / 2;
        if !comp(&slice[parent], &slice[hole]) {
            break;
        }
        slice.swap(hole, parent);
        hole = parent;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Item {
        key: i64,
        id: usize,
    }

    #[test]
    fn handles_empty_and_small_slices() {
        let mut empty: Vec<i32> = vec![];
        sort(&mut empty);
        assert_eq!(empty, [] as [i32; 0]);

        let mut single = vec![42];
        sort(&mut single);
        assert_eq!(single, vec![42]);

        let mut pair = vec![2, 1];
        sort(&mut pair);
        assert_eq!(pair, vec![1, 2]);
    }

    #[test]
    fn matches_oracle_sort_cases() {
        let mut items = vec![
            Item { key: 2, id: 1 },
            Item { key: 1, id: 2 },
            Item { key: 1, id: 3 },
            Item { key: 0, id: 4 },
            Item { key: 2, id: 5 },
        ];
        sort_by(&mut items, |a, b| a.key < b.key);
        let ids: Vec<usize> = items.iter().map(|i| i.id).collect();
        assert_eq!(ids, vec![4, 2, 3, 1, 5]);

        let mut floats = vec![(0.5_f64, 1_usize), (-1.25, 2), (0.5, 3), (1e-9, 4)];
        sort_by(&mut floats, |a, b| a.0 < b.0);
        let float_ids: Vec<usize> = floats.iter().map(|i| i.1).collect();
        assert_eq!(float_ids, vec![2, 4, 1, 3]);
    }

    #[test]
    fn sorts_tie_heavy_arrays_across_thresholds() {
        for len in [16, 17, 32, 64, 128] {
            let mut data: Vec<Item> = (0..len)
                .map(|i| Item {
                    key: i64::try_from((i * 7 + 3) % 5).expect("small key"),
                    id: i,
                })
                .collect();
            sort_by(&mut data, |a, b| a.key < b.key);
            assert!(data.windows(2).all(|w| w[0].key <= w[1].key));
            if len == 64 {
                let ids: Vec<usize> = data.iter().map(|i| i.id).collect();
                assert_eq!(
                    ids,
                    vec![
                        16, 31, 36, 26, 41, 21, 46, 51, 11, 1, 56, 61, 6, 44, 34, 29, 39, 24, 4,
                        59, 9, 19, 49, 14, 54, 42, 47, 32, 37, 62, 57, 52, 12, 2, 27, 7, 22, 17,
                        20, 55, 10, 50, 15, 0, 45, 5, 60, 40, 25, 35, 30, 48, 58, 3, 8, 63, 53, 13,
                        18, 43, 23, 38, 28, 33
                    ]
                );
            }

            let mut all_equal: Vec<Item> = (0..len).map(|i| Item { key: 1, id: i }).collect();
            sort_by(&mut all_equal, |a, b| a.key < b.key);
            assert_eq!(all_equal.len(), len);
        }
    }

    #[test]
    fn heapsort_fallback_sorts_correctly() {
        let mut data: Vec<Item> = (0..64)
            .rev()
            .map(|i| Item {
                key: i64::try_from(i % 7).expect("small key"),
                id: i,
            })
            .collect();
        partial_sort(&mut data, &mut |a, b| a.key < b.key);
        let ids: Vec<usize> = data.iter().map(|i| i.id).collect();
        assert_eq!(
            ids,
            vec![
                28, 49, 7, 0, 35, 42, 14, 21, 56, 63, 15, 43, 1, 29, 22, 8, 50, 36, 57, 30, 44, 23,
                37, 16, 58, 51, 9, 2, 31, 45, 24, 59, 17, 52, 38, 10, 3, 32, 60, 46, 25, 53, 18,
                39, 11, 4, 47, 26, 54, 19, 40, 12, 61, 5, 33, 48, 55, 27, 62, 20, 41, 13, 6, 34
            ]
        );
    }
}
