use super::{Ad, P};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-12
}

/// The value and the gradient, which must be exactly `want` in its variables.
fn is(a: &Ad, v: f64, want: &[(u32, f64)]) -> bool {
    close(a.v, v)
        && a.d.len() == want.len()
        && a.d.iter().zip(want).all(|(g, w)| g.0 == w.0 && close(g.1, w.1))
}

fn sum(terms: &[(u32, f64)]) -> Ad {
    terms.iter().fold(Ad::c(0.0), |s, &(i, v)| s + Ad::var(i, v))
}

#[test]
fn sparse_gradients_merge_by_variable() {
    let a = sum(&[(0, 1.0), (2, 2.0)]);
    let b = sum(&[(1, 3.0), (2, 4.0), (5, 1.0)]);
    assert!(is(&a, 3.0, &[(0, 1.0), (2, 1.0)]), "{a:?}");
    let s = &a + &b;
    assert!(is(&s, 11.0, &[(0, 1.0), (1, 1.0), (2, 2.0), (5, 1.0)]), "{s:?}");
    let s = &b + &a;
    assert!(is(&s, 11.0, &[(0, 1.0), (1, 1.0), (2, 2.0), (5, 1.0)]), "{s:?}");
    let d = &a - &b;
    assert!(is(&d, -5.0, &[(0, 1.0), (1, -1.0), (2, 0.0), (5, -1.0)]), "{d:?}");
    // (a · b)' = a' b + a b'.
    let m = &a * &b;
    assert!(is(&m, 24.0, &[(0, 8.0), (1, 3.0), (2, 11.0), (5, 3.0)]), "{m:?}");
    // (a / b)' = a' / b − a b' / b².
    let q = &a / &b;
    let k = 3.0 / 64.0;
    assert!(
        is(&q, 3.0 / 8.0, &[(0, 0.125), (1, -k), (2, 0.125 - k), (5, -k)]),
        "{q:?}"
    );
    // A zero divisor gives zero, not infinities.
    let z = &a / &Ad::c(0.0);
    assert!(is(&z, 0.0, &[(0, 0.0), (2, 0.0)]), "{z:?}");
    let n = -&a;
    assert!(is(&n, -3.0, &[(0, -1.0), (2, -1.0)]), "{n:?}");
    let f = &a * 2.0 - 1.0;
    assert!(is(&f, 5.0, &[(0, 2.0), (2, 2.0)]), "{f:?}");
}

#[test]
fn elementary_functions_and_their_derivatives() {
    let (y, x) = (Ad::var(0, 3.0), Ad::var(1, 4.0));
    let t = Ad::atan2(&y, &x);
    assert!(
        is(&t, 3f64.atan2(4.0), &[(0, 4.0 / 25.0), (1, -3.0 / 25.0)]),
        "{t:?}"
    );
    let t = Ad::atan2(&Ad::var(0, 0.0), &Ad::var(1, 0.0));
    assert!(is(&t, 0.0, &[(0, 0.0), (1, 0.0)]), "{t:?}");
    let h = Ad::hypot(&x, &y);
    assert!(is(&h, 5.0, &[(0, 0.6), (1, 0.8)]), "{h:?}");
    let h = Ad::hypot(&Ad::var(0, 0.0), &Ad::var(1, 0.0));
    assert!(is(&h, 0.0, &[(0, 0.0), (1, 0.0)]), "{h:?}");
    let a = Ad::var(0, -2.0).abs();
    assert!(is(&a, 2.0, &[(0, -1.0)]), "{a:?}");
    let a = Ad::var(0, 0.0).abs();
    assert!(is(&a, 0.0, &[(0, 1.0)]), "{a:?}");
    let s = Ad::var(0, 0.5).sin();
    assert!(is(&s, 0.5f64.sin(), &[(0, 0.5f64.cos())]), "{s:?}");
    let c = Ad::var(0, 0.5).cos();
    assert!(is(&c, 0.5f64.cos(), &[(0, -0.5f64.sin())]), "{c:?}");
    let s = Ad::var(0, 2.0).signed(-1.0);
    assert!(is(&s, -2.0, &[(0, -1.0)]), "{s:?}");
    let tau = core::f64::consts::TAU;
    let w = (Ad::var(0, 7.0) * 1.0).wrap_angle();
    assert!(is(&w, 7.0 - tau, &[(0, 1.0)]), "{w:?}");
    let w = Ad::var(0, -4.0).wrap_angle();
    assert!(is(&w, -4.0 + tau, &[(0, 1.0)]), "{w:?}");
    let w = Ad::var(0, 3.0).wrap_angle();
    assert!(is(&w, 3.0, &[(0, 1.0)]), "{w:?}");
}

#[test]
fn vector_operations() {
    let p = P::new(Ad::var(0, 3.0), Ad::var(1, 4.0));
    let q = P::new(Ad::var(2, 1.0), Ad::var(3, 2.0));
    let d = p.dot(&q);
    assert!(is(&d, 11.0, &[(0, 1.0), (1, 2.0), (2, 3.0), (3, 4.0)]), "{d:?}");
    let x = p.cross(&q);
    assert!(is(&x, 2.0, &[(0, 2.0), (1, -1.0), (2, -4.0), (3, 3.0)]), "{x:?}");
    let k = Ad::var(4, 2.0);
    let s = p.scale(&k);
    assert!(
        is(&s.x, 6.0, &[(0, 2.0), (4, 3.0)]) && is(&s.y, 8.0, &[(1, 2.0), (4, 4.0)]),
        "{s:?}"
    );
    let s = p.scale_f(-0.5);
    assert!(
        is(&s.x, -1.5, &[(0, -0.5)]) && is(&s.y, -2.0, &[(1, -0.5)]),
        "{s:?}"
    );
    let u = p.unit();
    assert!(is(&u.x, 0.6, &[(0, 0.128), (1, -0.096)]), "{u:?}");
    assert!(is(&u.y, 0.8, &[(0, -0.096), (1, 0.072)]), "{u:?}");
    // A quarter turn: (x, y) → (−y, x).
    let (c, s) = (Ad::var(5, 0.0), Ad::var(6, 1.0));
    let r = p.rot(&c, &s);
    assert!(
        is(&r.x, -4.0, &[(0, 0.0), (1, -1.0), (5, 3.0), (6, -4.0)]),
        "{r:?}"
    );
    assert!(is(&r.y, 3.0, &[(0, 1.0), (1, 0.0), (5, 4.0), (6, 3.0)]), "{r:?}");
    let m = p.perp();
    assert!(is(&m.x, -4.0, &[(1, -1.0)]) && is(&m.y, 3.0, &[(0, 1.0)]));
    let l = P::c(0.0, 0.0).lerp(&P::c(4.0, 8.0), 0.25);
    assert!(close(l.x.v, 1.0) && close(l.y.v, 2.0));
    assert!(close(p.norm().v, 5.0) && close(p.mid(&q).x.v, 2.0) && close(p.add(&q).y.v, 6.0));
    assert!(close(p.sub(&q).x.v, 2.0) && close(P::c(0.0, 0.0).unit().x.v, 0.0));
}
