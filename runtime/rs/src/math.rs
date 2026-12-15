#[inline(always)] pub fn almide_rt_math_sin(x: f64) -> f64 { almide_rt_libm_sin(x) }
#[inline(always)] pub fn almide_rt_math_cos(x: f64) -> f64 { almide_rt_libm_cos(x) }
#[inline(always)] pub fn almide_rt_math_tan(x: f64) -> f64 { almide_rt_libm_tan(x) }
#[inline(always)] pub fn almide_rt_math_atan(x: f64) -> f64 { almide_rt_libm_atan(x) }
#[inline(always)] pub fn almide_rt_math_tanh(x: f64) -> f64 { almide_rt_libm_tanh(x) }

#[inline(always)] pub fn almide_rt_math_log(x: f64) -> f64 { almide_rt_libm_log(x) }
#[inline(always)] pub fn almide_rt_math_log2(x: f64) -> f64 { almide_rt_libm_log2(x) }
#[inline(always)] pub fn almide_rt_math_log10(x: f64) -> f64 { almide_rt_libm_log10(x) }
#[inline(always)] pub fn almide_rt_math_exp(x: f64) -> f64 { almide_rt_libm_exp(x) }
/// `Error: <msg>` + exit-1 abort message for a negative `math.__pow` exponent.
/// Same wording byte-for-byte as the wasm `__pow_trap` so the two targets'
/// stderr is identical (the C-001 totality discipline).
pub const ALMIDE_POW_NEGATIVE_EXPONENT_MSG: &str = "negative exponent";
#[inline(always)]
pub fn almide_rt_math_pow(base: i64, exp: i64) -> i64 {
    if exp < 0 {
        almide_abort(ALMIDE_POW_NEGATIVE_EXPONENT_MSG);
    }
    let mut result: i64 = 1;
    let mut b = base;
    let mut e = exp as u64;
    while e > 0 {
        if e & 1 == 1 {
            result = result.wrapping_mul(b);
        }
        e >>= 1;
        if e > 0 {
            b = b.wrapping_mul(b);
        }
    }
    result
}

#[inline(always)] pub fn almide_rt_math_ceil(x: f64) -> f64 { x.ceil() }
#[inline(always)] pub fn almide_rt_math_floor(x: f64) -> f64 { x.floor() }
#[inline(always)] pub fn almide_rt_math_round(x: f64) -> f64 { x.round() }
#[inline(always)] pub fn almide_rt_math_sqrt(x: f64) -> f64 { let r = x.sqrt(); if x < 0.0 { r.abs() } else { r } }

#[inline(always)] pub fn almide_rt_math_pi() -> f64 { std::f64::consts::PI }
#[inline(always)] pub fn almide_rt_math_e() -> f64 { std::f64::consts::E }
#[inline(always)] pub fn almide_rt_math_inf() -> f64 { f64::INFINITY }
#[inline(always)] pub fn almide_rt_math_is_nan(x: f64) -> bool { x.is_nan() }

#[inline(always)] pub fn almide_rt_math_sign(n: i64) -> i64 { if n > 0 { 1 } else if n < 0 { -1 } else { 0 } }

#[inline(always)] pub fn almide_rt_math_fpow(base: f64, exp: f64) -> f64 { almide_rt_libm_pow(base, exp) }

pub fn almide_rt_math_factorial(n: i64) -> i64 {
    if n >= 66 { return 0; }
    (1..=n).fold(1i64, |acc, x| acc.wrapping_mul(x))
}
pub fn almide_rt_math_choose(n: i64, k: i64) -> i64 {
    if k < 0 || k > n { return 0; }
    let k = k.min(n - k);
    if k > 64 { return almide_rt_math_choose_odd_factorials(n as u64, k as u64) as i64; }
    let mut odd_num: u64 = 1;
    let mut odd_den: u64 = 1;
    let mut twos: u32 = 0;
    for i in 0..k {
        let a = (n - i) as u64;
        let b = (i + 1) as u64;
        let (ta, tb) = (a.trailing_zeros(), b.trailing_zeros());
        odd_num = odd_num.wrapping_mul(a >> ta);
        odd_den = odd_den.wrapping_mul(b >> tb);
        twos = twos + ta - tb;
    }
    let odd = odd_num.wrapping_mul(almide_rt_math_choose_inv(odd_den));
    (if twos >= 64 { 0 } else { odd << twos }) as i64
}
fn almide_rt_math_choose_inv(a: u64) -> u64 {
    let mut inv = a;
    for _ in 0..5 {
        inv = inv.wrapping_mul(2u64.wrapping_sub(a.wrapping_mul(inv)));
    }
    inv
}
fn almide_rt_math_choose_odd_factorials(n: u64, k: u64) -> u64 {
    let t = k.count_ones() + (n - k).count_ones() - n.count_ones();
    if t >= 64 { return 0; }
    let g = almide_rt_math_choose_block_polys();
    let odd = almide_rt_math_choose_odd_fact(&g, n)
        .wrapping_mul(almide_rt_math_choose_inv(almide_rt_math_choose_odd_fact(&g, k)))
        .wrapping_mul(almide_rt_math_choose_inv(almide_rt_math_choose_odd_fact(&g, n - k)));
    odd << t
}
fn almide_rt_math_choose_block_polys() -> AlmideList<AlmideList<u64>> {
    let mut g: AlmideList<AlmideList<u64>> = almide_list![almide_list![1], almide_list![1, 2]];
    for s in 1..63usize {
        let c = &g[s];
        let a: AlmideList<u64> = c.iter().enumerate().map(|(i, &x)| x << i).collect();
        let mut b: AlmideList<u64> = AlmideList::new();
        for &x in c.iter().rev() {
            let mut nb = almide_list![0u64; b.len() + 1];
            for (j, &bj) in b.iter().enumerate() {
                nb[j] = nb[j].wrapping_add(bj);
                nb[j + 1] = nb[j + 1].wrapping_add(bj.wrapping_mul(2));
            }
            nb[0] = nb[0].wrapping_add(x);
            b = nb;
        }
        let d = 63 / (s + 1) + 1;
        let mut p = almide_list![0u64; d];
        for (i, &ai) in a.iter().enumerate().take(d) {
            for (j, &bj) in b.iter().enumerate().take(d - i) {
                p[i + j] = p[i + j].wrapping_add(ai.wrapping_mul(bj));
            }
        }
        g.push(p);
    }
    g
}
fn almide_rt_math_choose_odd_fact(g: &[AlmideList<u64>], m: u64) -> u64 {
    let mut r: u64 = 1;
    let mut x = m;
    while x > 0 {
        let big_n = x + 1;
        let mut base: u64 = 0;
        for s in (1..64u32).rev() {
            if (big_n >> s) & 1 == 1 {
                let y = base >> s;
                let v = g[s as usize].iter().rev().fold(0u64, |acc, &c| acc.wrapping_mul(y).wrapping_add(c));
                r = r.wrapping_mul(v);
                base += 1u64 << s;
            }
        }
        x >>= 1;
    }
    r
}
const ALMIDE_LANCZOS_G_OFFSET: f64 = 7.5;
const ALMIDE_HALF_LN_2PI: f64 = 0.9189385332046727;
/// `ln|Γ(x)|` over the whole real line (#2493). The Lanczos series below is only
/// valid for `x >= 0.5`: under it the log arguments reach zero or go negative, and
/// `log_gamma(-0.5)` was NaN, `log_gamma(-6.5)` inf, `log_gamma(-1)` NaN. Below 0.5
/// the REFLECTION formula `ln|Γ(x)| = ln(π / |sin(πx)|) - ln Γ(1 - x)` moves the
/// work to `1 - x > 0.5`. `|sin(πx)|` is computed on the reduced fraction
/// (`f = frac(|x|)`, folded to `min(f, 1 - f)`, both exact), so it keeps full
/// relative accuracy next to the integers where `π·x` itself would round away the
/// answer. The non-positive integers are poles: `f = 0` gives `+inf`, and so does
/// `-inf` (its fraction is NaN) and `+inf` (the series would compute `inf - inf`),
/// matching C `lgamma`. NaN stays NaN (it fails the `< 0.5` test and the series
/// propagates it). Every op is shared with stdlib/math_lgamma.almd — the vendored
/// musl `sin` and `log` on both sides — so the result stays bit-identical (C-051).
pub fn almide_rt_math_log_gamma(x: f64) -> f64 {
    if x < 0.5 {
        let y = if x < 0.0 { -x } else { x };
        let f = y - y.floor();
        let f = if f > 0.5 { 1.0 - f } else { f };
        let s = almide_rt_libm_sin(std::f64::consts::PI * f);
        if !(s > 0.0) { return f64::INFINITY; }
        return almide_rt_libm_log(std::f64::consts::PI / s) - almide_rt_math_log_gamma_lanczos(1.0 - x);
    }
    if x == f64::INFINITY { return f64::INFINITY; }
    almide_rt_math_log_gamma_lanczos(x)
}
fn almide_rt_math_log_gamma_lanczos(x: f64) -> f64 {
    let x = x - 1.0;
    let coeffs = [
        0.99999999999980993, 676.5203681218851, -1259.1392167224028,
        771.32342877765313, -176.61502916214059, 12.507343278686905,
        -0.13857109526572012, 9.9843695780195716e-6, 1.5056327351493116e-7,
    ];
    let mut ag = coeffs[0];
    for (i, &c) in coeffs[1..].iter().enumerate() {
        ag += c / (x + (i + 1) as f64);
    }
    let t = x + ALMIDE_LANCZOS_G_OFFSET;
    ALMIDE_HALF_LN_2PI + (x + 0.5) * almide_rt_libm_log(t) - t + almide_rt_libm_log(ag)
}
