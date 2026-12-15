/// Production: `out[i] = a * x[i]`. rustc autovectorizes this loop.
pub fn scale(a: f32, x: &[f32], out: &mut [f32]) {
    assert_eq!(x.len(), out.len());
    for (o, &xi) in out.iter_mut().zip(x) {
        *o = a * xi;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_is_scale() {
        let x: Vec<f32> = (0..100).map(|k| k as f32 * 0.5 - 7.0).collect();
        let mut out = vec![0.0f32; 100];
        scale(2.5, &x, &mut out);
        for i in 0..100 {
            assert_eq!(out[i], 2.5 * x[i]);
        }
    }
}
