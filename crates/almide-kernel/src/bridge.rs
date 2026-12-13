use crate::transpose_f64::transpose_matrix_f64;

/// Almide's lightweight matrix ABI (row-major, nested, f64).
pub type AlmideMatrix = Vec<Vec<f64>>;

/// `almide_rt_matrix_transpose` realized through almide-kernel.
/// Bitwise-exact to a naive transpose (data movement, f64 throughout — no
/// rounding). Drop-in replacement for the runtime's transpose.
pub fn almide_matrix_transpose(m: &AlmideMatrix) -> AlmideMatrix {
    let rows = m.len();
    let cols = if rows > 0 { m[0].len() } else { 0 };
    if rows == 0 || cols == 0 {
        return Vec::new();
    }
    let mut flat = vec![0.0f64; rows * cols];
    for (i, row) in m.iter().enumerate() {
        debug_assert_eq!(row.len(), cols, "ragged AlmideMatrix");
        flat[i * cols..i * cols + cols].copy_from_slice(row);
    }
    let mut out_flat = vec![0.0f64; rows * cols];
    transpose_matrix_f64(&flat, rows, cols, &mut out_flat);
    (0..cols)
        .map(|j| out_flat[j * rows..j * rows + rows].to_vec())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive(m: &AlmideMatrix) -> AlmideMatrix {
        let rows = m.len();
        let cols = if rows > 0 { m[0].len() } else { 0 };
        (0..cols).map(|j| (0..rows).map(|i| m[i][j]).collect()).collect()
    }

    #[test]
    fn bridge_matches_naive_bitwise() {
        for &(rows, cols) in &[(8, 8), (16, 16), (13, 8), (8, 13), (37, 41), (1, 5), (100, 7)] {
            let m: AlmideMatrix = (0..rows)
                .map(|i| (0..cols).map(|j| (i * cols + j) as f64 * 0.3 - 5.0).collect())
                .collect();
            let via_kernel = almide_matrix_transpose(&m);
            let reference = naive(&m);
            assert_eq!(via_kernel.len(), cols);
            for j in 0..cols {
                for i in 0..rows {
                    assert_eq!(
                        via_kernel[j][i].to_bits(),
                        reference[j][i].to_bits(),
                        "{rows}x{cols} at [{j}][{i}]"
                    );
                }
            }
        }
    }
}
