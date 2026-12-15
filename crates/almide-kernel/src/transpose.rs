/// Algorithm: `out[j*8 + i] = in[i*8 + j]` (the spec every schedule must match).
pub fn transpose_8x8_naive(input: &[f32; 64]) -> [f32; 64] {
    let mut out = [0.0f32; 64];
    for i in 0..8 {
        for j in 0..8 {
            out[j * 8 + i] = input[i * 8 + j];
        }
    }
    out
}

/// Public entry. The simd128 schedule on wasm; the algorithm itself, left to
/// the autovectorizer, everywhere else. The x86 AVX shuffle network that
/// stood here was `unsafe` and served no Almide program (only
/// `transpose_f64` and `matmul` are reached from the runtime), so it was
/// removed (#4342): no program's time moves. On its own 8x8 bench the plain
/// tile measured 1.28x the shuffle network (512x512: 1.43x).
pub fn transpose_8x8(input: &[f32; 64]) -> [f32; 64] {
    #[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
    {
        return transpose_8x8_simd128(input);
    }
    #[allow(unreachable_code)]
    transpose_8x8_naive(input)
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[inline(always)]
fn transpose_4x4(
    r0: std::arch::wasm32::v128,
    r1: std::arch::wasm32::v128,
    r2: std::arch::wasm32::v128,
    r3: std::arch::wasm32::v128,
) -> [std::arch::wasm32::v128; 4] {
    use std::arch::wasm32::*;
    let t0 = i32x4_shuffle::<0, 4, 1, 5>(r0, r1);
    let t1 = i32x4_shuffle::<2, 6, 3, 7>(r0, r1);
    let t2 = i32x4_shuffle::<0, 4, 1, 5>(r2, r3);
    let t3 = i32x4_shuffle::<2, 6, 3, 7>(r2, r3);
    [
        i32x4_shuffle::<0, 1, 4, 5>(t0, t2),
        i32x4_shuffle::<2, 3, 6, 7>(t0, t2),
        i32x4_shuffle::<0, 1, 4, 5>(t1, t3),
        i32x4_shuffle::<2, 3, 6, 7>(t1, t3),
    ]
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
fn transpose_8x8_simd128(input: &[f32; 64]) -> [f32; 64] {
    use crate::simd_wasm::{load_f32x4, store_f32x4};
    let (w, _) = input.as_chunks::<4>();
    let ld = |half: usize| load_f32x4(&w[half]);
    let (l0, r0) = (ld(0), ld(1));
    let (l1, r1) = (ld(2), ld(3));
    let (l2, r2) = (ld(4), ld(5));
    let (l3, r3) = (ld(6), ld(7));
    let (l4, r4) = (ld(8), ld(9));
    let (l5, r5) = (ld(10), ld(11));
    let (l6, r6) = (ld(12), ld(13));
    let (l7, r7) = (ld(14), ld(15));
    let a = transpose_4x4(l0, l1, l2, l3);
    let b = transpose_4x4(l4, l5, l6, l7);
    let c = transpose_4x4(r0, r1, r2, r3);
    let d = transpose_4x4(r4, r5, r6, r7);
    let mut out = [0.0f32; 64];
    let (ow, _) = out.as_chunks_mut::<4>();
    for j in 0..4 {
        store_f32x4(&mut ow[j * 2], a[j]);
        store_f32x4(&mut ow[j * 2 + 1], b[j]);
        store_f32x4(&mut ow[(j + 4) * 2], c[j]);
        store_f32x4(&mut ow[(j + 4) * 2 + 1], d[j]);
    }
    out
}

/// Transpose an arbitrary `rows × cols` row-major f32 matrix into `out`
/// (`cols × rows`). This is what `almide_rt` actually needs — Almide's matrices
/// aren't 8x8. Full 8x8 tiles go through `transpose_8x8`; the ragged right/bottom
/// edges are scalar. Bitwise-exact (data movement, no reassoc).
pub fn transpose_matrix(input: &[f32], rows: usize, cols: usize, out: &mut [f32]) {
    assert_eq!(input.len(), rows * cols);
    assert_eq!(out.len(), rows * cols);
    let rt = rows / 8 * 8;
    let ct = cols / 8 * 8;
    for ti in (0..rt).step_by(8) {
        for tj in (0..ct).step_by(8) {
            transpose_tile(input, rows, cols, out, ti, tj);
        }
    }
    transpose_edges(input, rows, cols, out, rt, ct);
}

fn transpose_tile(input: &[f32], rows: usize, cols: usize, out: &mut [f32], ti: usize, tj: usize) {
    let mut tile = [0.0f32; 64];
    for r in 0..8 {
        let base = (ti + r) * cols + tj;
        tile[r * 8..r * 8 + 8].copy_from_slice(&input[base..base + 8]);
    }
    let t = transpose_8x8(&tile);
    for r in 0..8 {
        let base = (tj + r) * rows + ti;
        out[base..base + 8].copy_from_slice(&t[r * 8..r * 8 + 8]);
    }
}

fn transpose_edges(input: &[f32], rows: usize, cols: usize, out: &mut [f32], rt: usize, ct: usize) {
    for i in 0..rows {
        let first_col = if i < rt { ct } else { 0 };
        for j in first_col..cols {
            out[j * rows + i] = input[i * cols + j];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_transpose_arbitrary_sizes() {
        for &(rows, cols) in &[(8, 8), (16, 16), (13, 8), (8, 13), (37, 41), (1, 5), (100, 7)] {
            let input: Vec<f32> = (0..rows * cols).map(|k| k as f32 * 0.5 - 1.0).collect();
            let mut out = vec![0.0f32; rows * cols];
            transpose_matrix(&input, rows, cols, &mut out);
            for i in 0..rows {
                for j in 0..cols {
                    assert_eq!(out[j * rows + i].to_bits(), input[i * cols + j].to_bits(), "{rows}x{cols} at {i},{j}");
                }
            }
        }
    }

    #[test]
    fn matrix_schedule_is_transpose_permutation_all_inputs() {
        for &(rows, cols) in &[(16, 16), (13, 8), (8, 13), (37, 41), (100, 7), (256, 256)] {
            let index: Vec<f32> = (0..rows * cols).map(|k| k as f32).collect();
            let mut out = vec![0.0f32; rows * cols];
            transpose_matrix(&index, rows, cols, &mut out);
            for i in 0..rows {
                for j in 0..cols {
                    let source = out[j * rows + i] as usize;
                    assert_eq!(source, i * cols + j, "{rows}x{cols} permutation wrong at {i},{j}");
                }
            }
        }
    }

    #[test]
    fn naive_is_a_transpose() {
        let input: [f32; 64] = std::array::from_fn(|k| k as f32);
        let out = transpose_8x8_naive(&input);
        for i in 0..8 {
            for j in 0..8 {
                assert_eq!(out[j * 8 + i], input[i * 8 + j]);
            }
        }
        assert_eq!(transpose_8x8_naive(&out), input);
    }

    #[test]
    fn schedule_matches_algorithm_bitwise() {
        for seed in 0..100u32 {
            let input: [f32; 64] = std::array::from_fn(|k| {
                let h = (k as u32).wrapping_mul(2654435761).wrapping_add(seed.wrapping_mul(40503));
                (h as f32) * 0.0009765625 - 11.0
            });
            let scheduled = transpose_8x8(&input);
            let algorithm = transpose_8x8_naive(&input);
            for k in 0..64 {
                assert_eq!(
                    scheduled[k].to_bits(),
                    algorithm[k].to_bits(),
                    "seed {seed} index {k}"
                );
            }
        }
    }

    #[test]
    fn schedule_is_the_transpose_permutation_for_all_inputs() {
        let index_input: [f32; 64] = std::array::from_fn(|k| k as f32);
        let out = transpose_8x8(&index_input);
        for p in 0..64 {
            let source = out[p] as usize;
            let (i, j) = (p % 8, p / 8);
            let spec_source = i * 8 + j;
            assert_eq!(source, spec_source, "permutation wrong at output position {p}");
        }
    }
}
