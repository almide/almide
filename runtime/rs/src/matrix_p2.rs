
pub fn almide_rt_matrix_to_bytes_f64_le(m: &AlmideMatrix) -> AlmideList<u8> {
    let rows = m.len();
    let cols = if rows == 0 { 0 } else { m[0].len() };
    let mut out: AlmideList<u8> = AlmideList::with_capacity(rows * cols * 8);
    for row in m.iter() {
        for v in row {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out.into()
}

pub fn almide_rt_matrix_to_bytes_f32_le(m: &AlmideMatrix) -> AlmideList<u8> {
    let rows = m.len();
    let cols = if rows == 0 { 0 } else { m[0].len() };
    let mut out: AlmideList<u8> = AlmideList::with_capacity(rows * cols * 4);
    for row in m.iter() {
        for v in row {
            out.extend_from_slice(&(*v as f32).to_le_bytes());
        }
    }
    out.into()
}

fn almide_f64_to_f16_bits(x: f64) -> u16 {
    let bits = x.to_bits();
    let sign = ((bits >> 63) as u16) << 15;
    let exp = ((bits >> 52) & 0x7ff) as i64;
    let mant = bits & ((1u64 << 52) - 1);
    if exp == 0x7ff {
        return if mant != 0 { 0x7E00 } else { sign | 0x7C00 };
    }
    if exp == 0 {
        return sign;
    }
    let e = exp - 1023 + 15;
    let m = (1u64 << 52) | mant;
    let shift = if e >= 1 { 42 } else { 42 + (1 - e) };
    if shift > 53 {
        return sign;
    }
    let q = m >> shift;
    let r = m & ((1u64 << shift) - 1);
    let half = 1u64 << (shift - 1);
    let q = if r > half || (r == half && (q & 1) == 1) { q + 1 } else { q };
    let out = if e >= 1 { (((e as u64) << 10) + (q - (1 << 10))) as u64 } else { q };
    if out >= 0x7C00 { sign | 0x7C00 } else { sign | out as u16 }
}

pub fn almide_rt_matrix_to_bytes_f16_le(m: &AlmideMatrix) -> AlmideList<u8> {
    let mut out: AlmideList<u8> = AlmideList::with_capacity(m.data.len() * 2);
    for v in m.data.iter() {
        out.extend_from_slice(&almide_f64_to_f16_bits(*v).to_le_bytes());
    }
    out.into()
}

pub fn almide_rt_matrix_from_bytes_f64_le(data: &AlmideList<u8>, offset: i64, rows: i64, cols: i64) -> Option<AlmideMatrix> {
    let (r, c) = almide_rt_matrix_dims(rows, cols);
    let need = r * c * 8;
    if !almide_rt_matrix_window_fits(data.len(), offset, need) {
        return None;
    }
    let mut result: AlmideList<AlmideList<f64>> = AlmideList::with_capacity(r);
    let off = offset as usize;
    let bytes = &data[off..off + need];
    for i in 0..r {
        let mut row: AlmideList<f64> = AlmideList::with_capacity(c);
        let row_base = i * c * 8;
        for j in 0..c {
            let p = row_base + j * 8;
            let v = f64::from_le_bytes([bytes[p], bytes[p+1], bytes[p+2], bytes[p+3], bytes[p+4], bytes[p+5], bytes[p+6], bytes[p+7]]);
            row.push(v);
        }
        result.push(row);
    }
    Some(result.into())
}

pub fn almide_rt_matrix_gather_rows(m: &AlmideMatrix, indices: &[i64]) -> AlmideMatrix {
    if m.is_empty() { return almide_list![].into(); }
    let cols = m[0].len();
    indices.iter().map(|&idx| {
        let i = idx as usize;
        if i < m.len() { m[i].to_vec() } else { ::std::vec![0.0f64; cols] }
    }).collect()
}

pub fn almide_rt_matrix_row_dot(m: &AlmideMatrix, r: i64, vec: &[f64]) -> f64 {
    let r = r as usize;
    if r >= m.len() { return 0.0; }
    let row = &m[r];
    let n = row.len().min(vec.len());
    let mut s = 0.0;
    for k in 0..n { s += row[k] * vec[k]; }
    s
}

pub fn almide_rt_matrix_mul_scaled(a: &AlmideMatrix, alpha: f64, b: &AlmideMatrix) -> AlmideMatrix {
    almide_rt_matrix_scale(&almide_rt_matrix_mul(a, b), alpha)
}

pub fn almide_rt_matrix_append_rows(a: &AlmideMatrix, b: &AlmideMatrix) -> AlmideMatrix {
    if a.is_empty() { return b.clone(); }
    if b.is_empty() { return a.clone(); }
    almide_rt_matrix_shape_eq(b.cols, a.cols);
    let mut out = AlmideList::<AlmideList<f64>>::with_capacity(a.len() + b.len());
    out.extend(a.iter().map(|r| AlmideList::from(r)));
    out.extend(b.iter().map(|r| AlmideList::from(r)));
    out.into()
}

pub fn almide_rt_matrix_concat_rows<M: std::ops::Deref<Target = AlmideMatrix>>(xs: &[M]) -> AlmideMatrix {
    let Some(first) = xs.iter().position(|m| !m.is_empty()) else {
        return xs.last().map_or_else(|| mk(0, 0, std::vec::Vec::new()), |m| (**m).clone());
    };
    let cols = xs[first].cols;
    let rest = || xs[first + 1..].iter().filter(|m| !m.is_empty());
    let mut data = ::std::vec::Vec::with_capacity(xs[first].data.len() + rest().map(|m| m.data.len()).sum::<usize>());
    data.extend_from_slice(&xs[first].data);
    let mut rows = xs[first].rows;
    for m in rest() {
        almide_rt_matrix_shape_eq(m.cols, cols);
        data.extend_from_slice(&m.data);
        rows += m.rows;
    }
    mk(rows, cols, data)
}

pub fn almide_rt_matrix_zip_with(a: &AlmideMatrix, b: &AlmideMatrix, f: std::rc::Rc<dyn Fn(f64, f64) -> f64>) -> AlmideMatrix {
    almide_rt_matrix_shape_eq(a.rows, b.rows);
    almide_rt_matrix_shape_eq(a.cols, b.cols);
    mk(a.rows, a.cols, a.data.iter().zip(b.data.iter()).map(|(x, y)| f(*x, *y)).collect())
}
