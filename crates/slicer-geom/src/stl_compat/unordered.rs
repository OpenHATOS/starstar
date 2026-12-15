//! `libstdc++`-compatible `std::unordered_map` and `std::unordered_set`
//! iteration order.
//!
//! Translated from GCC 14 `libstdc++` `bits/hashtable.h`,
//! `bits/hashtable_policy.h`, `src/c++11/hashtable_c++0x.cc`, and
//! `libsupc++/hash_bytes.cc` (`_Hashtable`, `_Prime_rehash_policy`,
//! `_Hash_bytes` 64-bit `MurmurHash2`), matching `PrusaSlicer` 2.9.7 on Linux
//! `x86_64`.
//!
//! # Audited `PrusaSlicer` 2.9.7 FFF paths using `unordered_map` / `unordered_set`
//!
//! - `PerimeterGenerator.cpp`: `connected` (`unordered_map<size_t, Polyline>`),
//!   `dependencies` (`vector<unordered_set<size_t>>`) — topological/connection
//!   order can affect extruded perimeter order.
//! - `BridgeDetector.hpp`: `directions` (`unordered_map<double, Vec2d>`) —
//!   bridge angle candidate order.
//! - `Brim.cpp`: `processed_objects_idx`, `top_level_objects_idx`
//!   (`unordered_set<size_t>`).
//! - `GCode/AvoidCrossingPerimeters.cpp`: `intersection_set`,
//!   `closest_lines_set`, `boundaries_from_start`, `boundaries_indices`.
//! - `Algorithm/PathSorting.hpp`: `dependencies` (`vector<unordered_set<size_t>>`).
//! - `Support/SupportCommon.cpp`: `map_split_points` (`unordered_map<Point, int, PointHash>`).
//! - `Support/TreeSupport.cpp` & `TreeModelVolumes.cpp`: `m_already_inserted`,
//!   `mesh_to_layeroutline_idx`, `radius_until_layer`.
//! - `Fill/FillEnsuring.cpp` & `Fill/Lightning/Layer.hpp`: `used_segments`,
//!   lightning layer maps.

use std::borrow::Borrow;
use std::marker::PhantomData;

use crate::Point;

const BEFORE_BEGIN: usize = usize::MAX;

/// GCC `libstdc++` `__prime_list` from `src/shared/hashtable-aux.cc` (64-bit).
#[rustfmt::skip]
const PRIME_LIST: &[usize] = &[
    2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67,
    71, 73, 79, 83, 89, 97, 103, 109, 113, 127, 137, 139, 149, 157, 167, 179,
    193, 199, 211, 227, 241, 257, 277, 293, 313, 337, 359, 383, 409, 439, 467,
    503, 541, 577, 619, 661, 709, 761, 823, 887, 953, 1031, 1109, 1193, 1289,
    1381, 1493, 1613, 1741, 1879, 2029, 2179, 2357, 2549, 2753, 2971, 3209,
    3469, 3739, 4027, 4349, 4703, 5087, 5503, 5953, 6427, 6949, 7517, 8123,
    8783, 9497, 10273, 11113, 12011, 12983, 14033, 15173, 16411, 17749, 19183,
    20753, 22447, 24281, 26267, 28411, 30727, 33223, 35933, 38873, 42043,
    45481, 49201, 53201, 57557, 62233, 67307, 72817, 78779, 85229, 92203,
    99733, 107_897, 116_731, 126_271, 136_607, 147_793, 159_871, 172_933,
    187_091, 202_409, 218_971, 236_897, 256_279, 277_261, 299_951, 324_503,
    351_061, 379_787, 410_857, 444_487, 480_881, 520_241, 562_841, 608_903,
    658_753, 712_697, 771_049, 834_181, 902_483, 976_369, 1_056_323, 1_142_821,
    1_236_397, 1_337_629, 1_447_153, 1_565_659, 1_693_859, 1_832_561,
    1_982_627, 2_144_977, 2_320_627, 2_510_653, 2_716_249, 2_938_679,
    3_179_303, 3_439_651, 3_721_303, 4_026_031, 4_355_707, 4_712_381,
    5_098_259, 5_515_729, 5_967_347, 6_456_007, 6_984_629, 7_556_579,
    8_175_383, 8_844_859, 9_569_143, 10_352_717, 11_200_489, 12_117_689,
    13_109_983, 14_183_539, 15_345_007, 16_601_593, 17_961_079, 19_431_899,
    21_023_161, 22_744_717, 24_607_243, 26_622_317, 28_802_401, 31_160_981,
    33_712_729, 36_473_443, 39_460_231, 42_691_603, 46_187_573, 49_969_847,
    54_061_849, 58_488_943, 63_278_561, 68_460_391, 74_066_549, 80_131_819,
    86_693_767, 93_793_069, 101_473_717, 109_783_337, 118_773_397, 128_499_677,
    139_022_417, 150_406_843, 162_723_577, 176_048_909, 190_465_427,
    206_062_531, 222_936_881, 241_193_053, 260_944_219, 282_312_799,
    305_431_229, 330_442_829, 357_502_601, 386_778_277, 418_451_333,
    452_718_089, 489_790_921, 529_899_637, 573_292_817, 620_239_453,
    671_030_513, 725_980_837, 785_430_967, 849_749_479, 919_334_987,
    994_618_837, 1_076_067_617, 1_164_186_217, 1_259_520_799, 1_362_662_261,
    1_474_249_943, 1_594_975_441, 1_725_587_117, 1_866_894_511, 2_019_773_507,
    2_185_171_673, 2_364_114_217, 2_557_710_269, 2_767_159_799, 2_993_761_039,
    3_238_918_481, 3_504_151_727, 3_791_104_843, 4_101_556_399, 4_294_967_291,
];

/// GCC `libstdc++` `_Prime_rehash_policy` with `max_load_factor = 1.0`.
#[derive(Debug, Clone, Copy)]
struct PrimeRehashPolicy {
    next_resize: usize,
}

impl PrimeRehashPolicy {
    const fn new() -> Self {
        Self { next_resize: 0 }
    }

    fn next_bkt(&mut self, n: usize) -> usize {
        let idx = PRIME_LIST.partition_point(|&p| p < n);
        let bkt = PRIME_LIST[idx.min(PRIME_LIST.len() - 1)];
        self.next_resize = bkt;
        bkt
    }

    fn need_rehash(&mut self, n_bkt: usize, n_elt: usize, n_ins: usize) -> Option<usize> {
        if n_elt + n_ins > self.next_resize {
            let min_bkts = n_elt + n_ins;
            if min_bkts >= n_bkt {
                let growth = if n_bkt == 1 { 12 } else { n_bkt * 2 };
                let target = (min_bkts + 1).max(growth);
                return Some(self.next_bkt(target));
            }
            self.next_resize = n_bkt;
        }
        None
    }
}

/// Hasher matching `std::hash<K>` in `libstdc++` (returns `size_t` / `u64`).
pub trait StdHasher<K: ?Sized> {
    /// Computes the 64-bit hash code for `key`.
    fn hash_key(&self, key: &K) -> u64;
}

/// Default `libstdc++` `std::hash` implementation for integers, strings, and `f64`.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultStdHash;

/// GCC `libstdc++` 64-bit `MurmurHash2` (`_Hash_bytes` in `libsupc++/hash_bytes.cc`).
#[must_use]
pub fn hash_bytes(bytes: &[u8], seed: u64) -> u64 {
    const M: u64 = 0xc6a4_a793_5bd1_e995;
    const R: u32 = 47;
    let len = bytes.len() as u64;
    let mut hash = seed ^ len.wrapping_mul(M);

    let (chunks, rem) = bytes.as_chunks::<8>();
    for chunk in chunks {
        let mut data = u64::from_le_bytes(*chunk);
        data = data.wrapping_mul(M);
        data ^= data >> R;
        data = data.wrapping_mul(M);
        hash ^= data;
        hash = hash.wrapping_mul(M);
    }

    for (idx, &byte) in rem.iter().enumerate() {
        hash ^= u64::from(byte) << (idx * 8);
    }
    if !rem.is_empty() {
        hash = hash.wrapping_mul(M);
    }

    hash ^= hash >> R;
    hash = hash.wrapping_mul(M);
    hash ^= hash >> R;
    hash
}

macro_rules! impl_int_std_hash {
    ($($ty:ty),* $(,)?) => {
        $(
            impl StdHasher<$ty> for DefaultStdHash {
                #[inline]
                #[allow(clippy::cast_sign_loss, clippy::cast_lossless)]
                fn hash_key(&self, key: &$ty) -> u64 {
                    (*key as isize) as u64
                }
            }
        )*
    };
}

impl_int_std_hash!(i8, i16, i32, isize);

macro_rules! impl_uint_std_hash {
    ($($ty:ty),* $(,)?) => {
        $(
            impl StdHasher<$ty> for DefaultStdHash {
                #[inline]
                #[allow(clippy::cast_lossless)]
                fn hash_key(&self, key: &$ty) -> u64 {
                    *key as u64
                }
            }
        )*
    };
}

impl_uint_std_hash!(u8, u16, u32, u64, usize);

impl StdHasher<i64> for DefaultStdHash {
    #[inline]
    #[allow(clippy::cast_sign_loss)]
    fn hash_key(&self, key: &i64) -> u64 {
        *key as u64
    }
}

impl StdHasher<str> for DefaultStdHash {
    #[inline]
    fn hash_key(&self, key: &str) -> u64 {
        const SEED: u64 = 0xc70f_6907;
        hash_bytes(key.as_bytes(), SEED)
    }
}

impl StdHasher<String> for DefaultStdHash {
    #[inline]
    fn hash_key(&self, key: &String) -> u64 {
        <Self as StdHasher<str>>::hash_key(self, key.as_str())
    }
}

impl StdHasher<f64> for DefaultStdHash {
    #[inline]
    fn hash_key(&self, key: &f64) -> u64 {
        const SEED: u64 = 0xc70f_6907;
        if *key == 0.0 {
            0
        } else {
            hash_bytes(&key.to_le_bytes(), SEED)
        }
    }
}

/// `Slic3r::PointHash` from `Point.hpp:365-369`.
#[derive(Debug, Default, Clone, Copy)]
pub struct PointHash;

impl StdHasher<Point> for PointHash {
    #[inline]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn hash_key(&self, key: &Point) -> u64 {
        let h = (89_i64 * 31 + i64::from(key.x)) * 31 + i64::from(key.y);
        i64::from(h as i32) as u64
    }
}

#[derive(Debug, Clone)]
struct Node<K, V> {
    key: K,
    value: V,
    hash: u64,
    next: Option<usize>,
}

/// `std::unordered_map` translation preserving GCC 14 `libstdc++` bucket layout
/// and forward-list iteration order.
#[derive(Debug, Clone)]
pub struct UnorderedMap<K, V, H = DefaultStdHash> {
    hasher: H,
    policy: PrimeRehashPolicy,
    buckets: Vec<Option<usize>>,
    nodes: Vec<Option<Node<K, V>>>,
    free_list: Vec<usize>,
    before_begin_next: Option<usize>,
    len: usize,
    _marker: PhantomData<K>,
}

impl<K, V> Default for UnorderedMap<K, V, DefaultStdHash> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> UnorderedMap<K, V, DefaultStdHash> {
    /// Creates an empty map with `DefaultStdHash` and `bucket_count() == 1`.
    #[must_use]
    pub fn new() -> Self {
        Self::with_hasher(DefaultStdHash)
    }
}

impl<K, V, H> UnorderedMap<K, V, H> {
    /// Creates an empty map with the given hasher and `bucket_count() == 1`.
    #[must_use]
    pub fn with_hasher(hasher: H) -> Self {
        Self {
            hasher,
            policy: PrimeRehashPolicy::new(),
            buckets: vec![None],
            nodes: Vec::new(),
            free_list: Vec::new(),
            before_begin_next: None,
            len: 0,
            _marker: PhantomData,
        }
    }

    /// Number of stored entries.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` when the map is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Current bucket array length.
    #[must_use]
    pub const fn bucket_count(&self) -> usize {
        self.buckets.len()
    }

    /// Removes all entries while keeping the current bucket array.
    pub fn clear(&mut self) {
        self.buckets.fill(None);
        self.nodes.clear();
        self.free_list.clear();
        self.before_begin_next = None;
        self.len = 0;
    }

    #[inline]
    #[allow(clippy::cast_possible_truncation)]
    const fn bucket_index(hash: u64, bkt_count: usize) -> usize {
        (hash as usize) % bkt_count
    }

    #[inline]
    fn node_next(&self, idx: usize) -> Option<usize> {
        if idx == BEFORE_BEGIN {
            self.before_begin_next
        } else {
            self.nodes[idx].as_ref().expect("live node").next
        }
    }

    #[inline]
    fn set_node_next(&mut self, idx: usize, next: Option<usize>) {
        if idx == BEFORE_BEGIN {
            self.before_begin_next = next;
        } else {
            self.nodes[idx].as_mut().expect("live node").next = next;
        }
    }

    fn alloc_node(&mut self, key: K, value: V, hash: u64) -> usize {
        let node = Node {
            key,
            value,
            hash,
            next: None,
        };
        if let Some(idx) = self.free_list.pop() {
            self.nodes[idx] = Some(node);
            idx
        } else {
            let idx = self.nodes.len();
            self.nodes.push(Some(node));
            idx
        }
    }

    fn insert_bucket_begin(&mut self, bkt: usize, node_idx: usize) {
        if let Some(prev) = self.buckets[bkt] {
            let after = self.node_next(prev);
            self.set_node_next(node_idx, after);
            self.set_node_next(prev, Some(node_idx));
        } else {
            let old_head = self.before_begin_next;
            self.set_node_next(node_idx, old_head);
            self.before_begin_next = Some(node_idx);
            if let Some(old_head_idx) = old_head {
                let old_hash = self.nodes[old_head_idx].as_ref().expect("live node").hash;
                let old_bkt = Self::bucket_index(old_hash, self.buckets.len());
                self.buckets[old_bkt] = Some(node_idx);
            }
            self.buckets[bkt] = Some(BEFORE_BEGIN);
        }
    }

    fn rehash_aux(&mut self, new_bkt_count: usize) {
        self.buckets = vec![None; new_bkt_count];
        let mut cur = self.before_begin_next;
        self.before_begin_next = None;
        while let Some(node_idx) = cur {
            let next = self.nodes[node_idx].as_ref().expect("live node").next;
            let hash = self.nodes[node_idx].as_ref().expect("live node").hash;
            let bkt = Self::bucket_index(hash, new_bkt_count);
            self.insert_bucket_begin(bkt, node_idx);
            cur = next;
        }
    }

    /// Reserves buckets for at least `total_elements` elements, matching `std::unordered_map::reserve`.
    pub fn reserve(&mut self, total_elements: usize) {
        let target = total_elements.max(self.len + 1);
        let new_bkt = self.policy.next_bkt(target);
        if new_bkt != self.buckets.len() {
            self.rehash_aux(new_bkt);
        }
    }

    /// Iterates over `(&K, &V)` in `libstdc++` bucket/list order.
    #[must_use]
    pub fn iter(&self) -> Iter<'_, K, V> {
        Iter {
            nodes: &self.nodes,
            cur: self.before_begin_next,
        }
    }

    /// Iterates over keys in `libstdc++` bucket/list order.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }

    /// Iterates over values in `libstdc++` bucket/list order.
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, v)| v)
    }
}

impl<K, V, H> UnorderedMap<K, V, H>
where
    K: Eq,
    H: StdHasher<K>,
{
    fn find_node<Q>(&self, key: &Q) -> Option<(usize, usize, usize)>
    where
        K: Borrow<Q>,
        Q: Eq + ?Sized,
        H: StdHasher<Q>,
    {
        let hash = self.hasher.hash_key(key);
        let bkt = Self::bucket_index(hash, self.buckets.len());
        let mut prev = self.buckets[bkt]?;
        let mut cur = self.node_next(prev)?;
        loop {
            let node = self.nodes[cur].as_ref().expect("live node");
            if Self::bucket_index(node.hash, self.buckets.len()) != bkt {
                return None;
            }
            if node.hash == hash && node.key.borrow() == key {
                return Some((bkt, prev, cur));
            }
            prev = cur;
            cur = node.next?;
        }
    }

    /// Inserts `(key, value)` if `key` is absent (does not overwrite), returning `true` if inserted.
    pub fn insert(&mut self, key: K, value: V) -> bool {
        if self.find_node(&key).is_some() {
            return false;
        }
        let hash = self.hasher.hash_key(&key);
        if let Some(new_bkt) = self.policy.need_rehash(self.buckets.len(), self.len, 1) {
            self.rehash_aux(new_bkt);
        }
        let bkt = Self::bucket_index(hash, self.buckets.len());
        let node_idx = self.alloc_node(key, value, hash);
        self.insert_bucket_begin(bkt, node_idx);
        self.len += 1;
        true
    }

    /// Inserts `(key, value)` or overwrites an existing value, returning the previous value if any.
    pub fn insert_or_assign(&mut self, key: K, value: V) -> Option<V> {
        if let Some((_, _, idx)) = self.find_node(&key)
            && let Some(Some(node)) = self.nodes.get_mut(idx)
        {
            return Some(std::mem::replace(&mut node.value, value));
        }
        self.insert(key, value);
        None
    }

    /// Looks up `key`.
    #[must_use]
    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Eq + ?Sized,
        H: StdHasher<Q>,
    {
        let (_, _, idx) = self.find_node(key)?;
        self.nodes.get(idx)?.as_ref().map(|node| &node.value)
    }

    /// Looks up `key` mutably.
    pub fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Eq + ?Sized,
        H: StdHasher<Q>,
    {
        let (_, _, idx) = self.find_node(key)?;
        self.nodes
            .get_mut(idx)?
            .as_mut()
            .map(|node| &mut node.value)
    }

    /// Returns `true` if `key` is present.
    #[must_use]
    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Eq + ?Sized,
        H: StdHasher<Q>,
    {
        self.find_node(key).is_some()
    }

    /// Removes `key` if present, preserving `libstdc++` bucket and list invariants.
    pub fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Eq + ?Sized,
        H: StdHasher<Q>,
    {
        let (bkt, prev, idx) = self.find_node(key)?;
        let next = self.nodes.get(idx)?.as_ref()?.next;
        let is_bucket_head = self.buckets[bkt] == Some(prev);
        let next_bkt = next.and_then(|nx| {
            let h = self.nodes.get(nx)?.as_ref()?.hash;
            Some(Self::bucket_index(h, self.buckets.len()))
        });

        if is_bucket_head {
            if next_bkt != Some(bkt) {
                self.buckets[bkt] = None;
                if let Some(nb) = next_bkt {
                    self.buckets[nb] = Some(prev);
                }
            }
        } else if let Some(nb) = next_bkt
            && nb != bkt
        {
            self.buckets[nb] = Some(prev);
        }

        self.set_node_next(prev, next);
        let removed = self.nodes.get_mut(idx)?.take()?;
        self.free_list.push(idx);
        self.len -= 1;
        Some(removed.value)
    }
}

/// Borrowing iterator over [`UnorderedMap`].
pub struct Iter<'a, K, V> {
    nodes: &'a [Option<Node<K, V>>],
    cur: Option<usize>,
}

impl<'a, K, V> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<Self::Item> {
        let idx = self.cur?;
        let node = self.nodes[idx].as_ref().expect("live node");
        self.cur = node.next;
        Some((&node.key, &node.value))
    }
}

impl<'a, K, V, H> IntoIterator for &'a UnorderedMap<K, V, H> {
    type Item = (&'a K, &'a V);
    type IntoIter = Iter<'a, K, V>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// `std::unordered_set` translation preserving GCC 14 `libstdc++` iteration order.
#[derive(Debug, Clone)]
pub struct UnorderedSet<K, H = DefaultStdHash> {
    inner: UnorderedMap<K, (), H>,
}

impl<K> Default for UnorderedSet<K, DefaultStdHash> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K> UnorderedSet<K, DefaultStdHash> {
    /// Creates an empty set with `DefaultStdHash`.
    #[must_use]
    pub fn new() -> Self {
        Self::with_hasher(DefaultStdHash)
    }
}

impl<K, H> UnorderedSet<K, H> {
    /// Creates an empty set with the given hasher.
    #[must_use]
    pub fn with_hasher(hasher: H) -> Self {
        Self {
            inner: UnorderedMap::with_hasher(hasher),
        }
    }

    /// Number of stored elements.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.inner.len()
    }

    /// Returns `true` when the set is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Current bucket array length.
    #[must_use]
    pub const fn bucket_count(&self) -> usize {
        self.inner.bucket_count()
    }

    /// Reserves buckets for at least `total_elements` elements.
    pub fn reserve(&mut self, total_elements: usize) {
        self.inner.reserve(total_elements);
    }

    /// Removes all elements.
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    /// Iterates over elements in `libstdc++` bucket/list order.
    pub fn iter(&self) -> impl Iterator<Item = &K> {
        self.inner.keys()
    }
}

impl<K, H> UnorderedSet<K, H>
where
    K: Eq,
    H: StdHasher<K>,
{
    /// Inserts `key`, returning `true` if newly inserted.
    pub fn insert(&mut self, key: K) -> bool {
        self.inner.insert(key, ())
    }

    /// Returns `true` if `key` is present.
    #[must_use]
    pub fn contains<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Eq + ?Sized,
        H: StdHasher<Q>,
    {
        self.inner.contains_key(key)
    }

    /// Removes `key`, returning `true` if it was present.
    pub fn remove<Q>(&mut self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Eq + ?Sized,
        H: StdHasher<Q>,
    {
        self.inner.remove(key).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_bytes_matches_libstdc_murmur2() {
        assert_eq!(
            <DefaultStdHash as StdHasher<str>>::hash_key(&DefaultStdHash, ""),
            6_142_509_188_972_423_790
        );
        assert_eq!(
            <DefaultStdHash as StdHasher<str>>::hash_key(&DefaultStdHash, "a"),
            4_993_892_634_952_068_459
        );
        assert_eq!(
            <DefaultStdHash as StdHasher<str>>::hash_key(&DefaultStdHash, "hello"),
            2_762_169_579_135_187_400
        );
        assert_eq!(
            <DefaultStdHash as StdHasher<str>>::hash_key(&DefaultStdHash, "0.20mm SPEED @MK4IS"),
            2_000_303_048_304_747_529
        );
        assert_eq!(
            <DefaultStdHash as StdHasher<f64>>::hash_key(&DefaultStdHash, &-0.0),
            0
        );
        assert_eq!(
            <DefaultStdHash as StdHasher<f64>>::hash_key(&DefaultStdHash, &1.0),
            8_386_164_645_967_068_059
        );
    }

    #[test]
    fn bucket_growth_and_probe_order_match_gcc14() {
        let mut map = UnorderedMap::new();
        assert_eq!(map.bucket_count(), 1);
        let mut growths = Vec::new();
        let mut prev = map.bucket_count();
        for i in 0..300_i32 {
            assert!(map.insert(i, i));
            if map.bucket_count() != prev {
                prev = map.bucket_count();
                growths.push((map.len(), prev));
            }
        }
        assert_eq!(
            growths,
            vec![
                (1, 13),
                (14, 29),
                (30, 59),
                (60, 127),
                (128, 257),
                (258, 541)
            ]
        );

        let mut m1 = UnorderedMap::new();
        for k in [5, 18, 31, 1, 14, 27, 2, 15, 28, 3, 16, 29, 4, 17, 30] {
            m1.insert(k, k * 10);
        }
        let order: Vec<i32> = m1.keys().copied().collect();
        assert_eq!(
            order,
            vec![17, 5, 18, 30, 1, 14, 27, 31, 2, 15, 28, 3, 16, 29, 4]
        );
    }

    #[test]
    fn erase_and_reserve_preserve_invariants() {
        let mut set = UnorderedSet::new();
        set.reserve(20);
        assert_eq!(set.bucket_count(), 23);
        for k in [0, 23, 46, 1, 24, 2] {
            assert!(set.insert(k));
        }
        assert!(set.remove(&46)); // bucket 0 head (and list head)
        assert!(set.remove(&23)); // bucket 0 middle
        assert!(set.remove(&0)); // bucket 0 last
        assert!(set.remove(&1)); // bucket 1 tail
        let remaining: Vec<i32> = set.iter().copied().collect();
        assert_eq!(remaining, vec![2, 24]);
        assert!(!set.contains(&23));
        assert!(set.contains(&24));

        let mut shrink = UnorderedMap::new();
        for k in [0, 1, 2] {
            assert!(shrink.insert(k, k));
        }
        shrink.reserve(100);
        assert_eq!(shrink.bucket_count(), 103);
        assert_eq!(shrink.keys().copied().collect::<Vec<_>>(), vec![0, 1, 2]);
        shrink.reserve(3);
        assert_eq!(shrink.bucket_count(), 5);
        assert_eq!(shrink.keys().copied().collect::<Vec<_>>(), vec![2, 1, 0]);
    }
}
