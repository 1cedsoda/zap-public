use super::{Mat, lstsq, null_space, rank, rref};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-12
}

#[test]
fn lstsq_solves_a_square_system() {
    let a = Mat::from_rows(&[vec![2.0, 1.0], vec![1.0, 3.0]], 2);
    let x = lstsq(&a, &[3.0, 5.0]);
    assert!(close(x[0], 0.8) && close(x[1], 1.4), "{x:?}");
}

#[test]
fn lstsq_fits_an_overdetermined_system() {
    // x = 1, x = 3: the least-squares answer is the mean.
    let a = Mat::from_rows(&[vec![1.0], vec![1.0]], 1);
    let x = lstsq(&a, &[1.0, 3.0]);
    assert!(close(x[0], 2.0), "{x:?}");
}

#[test]
fn rank_and_null_space_of_dependent_rows() {
    let a = Mat::from_rows(&[vec![1.0, 2.0, 0.0], vec![2.0, 4.0, 0.0]], 3);
    assert_eq!(rank(&a, 1e-12), 1);
    let basis = null_space(&a, 1e-12);
    assert_eq!(basis.len(), 2);
    for v in &basis {
        let r0 = v[0] + 2.0 * v[1];
        assert!(close(r0, 0.0), "{v:?}");
    }
}

#[test]
fn a_vanishing_column_gets_no_change_at_any_scale() {
    // Two equal columns of size 1e6: the second gets nothing, the first all of it.
    let a = Mat::from_rows(&[vec![1e6, 1e6], vec![1e6, 1e6]], 2);
    let x = lstsq(&a, &[2e6, 2e6]);
    assert!(close(x[0], 2.0) && close(x[1], 0.0), "{x:?}");
    let a = Mat::from_rows(&[vec![1.0, 1.0], vec![1.0, 1.0], vec![0.0, 0.0]], 2);
    let x = lstsq(&a, &[2.0, 2.0, 5.0]);
    assert!(close(x[0], 2.0) && close(x[1], 0.0), "{x:?}");
    // Columns equal up to rounding: what is left of the second is noise, and it gets nothing.
    let a = Mat::from_rows(&[vec![1e6, 1e6], vec![1e6, 1e6 * (1.0 + 1e-15)]], 2);
    let x = lstsq(&a, &[2e6, 4e6]);
    assert!((x[0] - 3.0).abs() <= 1e-9 && x[1].abs() <= 1e-9, "{x:?}");
}

#[test]
fn lstsq_with_negative_and_zero_pivots() {
    let a = Mat::from_rows(&[vec![-2.0, 1.0], vec![1.0, 3.0]], 2);
    let x = lstsq(&a, &[-3.0, 4.0]);
    assert!(close(x[0], 13.0 / 7.0) && close(x[1], 5.0 / 7.0), "{x:?}");
    let a = Mat::from_rows(&[vec![0.0, 1.0], vec![1.0, 0.0], vec![1.0, 1.0]], 2);
    let x = lstsq(&a, &[1.0, 2.0, 3.0]);
    assert!(close(x[0], 2.0) && close(x[1], 1.0), "{x:?}");
}

#[test]
fn rank_tolerance_is_relative_to_the_largest_entry() {
    let a = Mat::from_rows(&[vec![1e3, 0.0], vec![0.0, 1e-7]], 2);
    assert_eq!(rank(&a, 1e-9), 1);
    assert_eq!(rank(&a, 1e-12), 2);
    let b = Mat::from_rows(&[vec![1.0, 2.0], vec![3.0, 4.0]], 2);
    assert_eq!(rank(&b, 1e-12), 2);
    assert_eq!(rank(&Mat::zeros(2, 3), 1e-12), 0);
}

#[test]
fn rref_pivots_rows_into_place() {
    let a = Mat::from_rows(&[vec![0.0, 2.0, 0.0], vec![4.0, 0.0, 0.0]], 3);
    let (r, pivots) = rref(&a, 1e-12);
    assert_eq!(pivots, vec![0, 1]);
    let want = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    assert!(r.a.iter().zip(want).all(|(g, w)| close(*g, w)), "{:?}", r.a);
    let basis = null_space(&a, 1e-12);
    assert_eq!(basis.len(), 1);
    assert!(close(basis[0][0], 0.0) && close(basis[0][1], 0.0) && close(basis[0][2], 1.0));
    // A dependent row ends as zeros.
    let a = Mat::from_rows(&[vec![0.0, 1.0], vec![0.0, 2.0], vec![3.0, 1.0]], 2);
    let (r, pivots) = rref(&a, 1e-12);
    assert_eq!(pivots, vec![0, 1]);
    assert!(close(r.at(2, 0), 0.0) && close(r.at(2, 1), 0.0), "{:?}", r.a);
    assert!(close(a.max_abs(), 3.0) && close(Mat::from_rows(&[vec![-5.0]], 1).max_abs(), 5.0));
}
