//! Differences by line: the smallest text edits between two versions of a file, and the three-way merge of text that
//! has no tree (a file with syntax errors, `zap.toml`).

use std::ops::Range;

use zap_base::diag::TextEdit;
use zap_base::diag::edits::replace_all;

/// Above this many differing lines the search for the smallest difference stops: one replacement then stands for all.
const EFFORT: usize = 1500;

/// The line ranges of `a` and `b` that differ, in order.
pub(super) fn hunks(a: &[&str], b: &[&str]) -> Vec<(Range<usize>, Range<usize>)> {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (a_mid, b_mid) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    if a_mid.is_empty() && b_mid.is_empty() {
        return Vec::new();
    }
    let whole = vec![(head..a.len() - tail, head..b.len() - tail)];
    let Some(matches) = matches(a_mid, b_mid) else {
        return whole;
    };
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (x, y) in matches.into_iter().chain([(a_mid.len(), b_mid.len())]) {
        if x > i || y > j {
            out.push((head + i..head + x, head + j..head + y));
        }
        (i, j) = (x + 1, y + 1);
    }
    out
}

/// The pairs of equal lines of a longest common subsequence (Myers); `None` when the texts differ too much.
fn matches(a: &[&str], b: &[&str]) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = (n + m).min(EFFORT as isize);
    let at = |k: isize| (k + max + 1) as usize;
    let mut v = vec![0isize; (2 * max + 3) as usize];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut found = None;
    'search: for d in 0..=max {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let down = k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]);
            let mut x = if down { v[at(k + 1)] } else { v[at(k - 1)] + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[at(k)] = x;
            if x >= n && y >= m {
                found = Some(d);
                break 'search;
            }
            k += 2;
        }
    }
    let mut out = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (0..=found?).rev() {
        let v = &trace[d as usize];
        let k = x - y;
        let down = k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]);
        let from = if down { k + 1 } else { k - 1 };
        let start = if d == 0 { 0 } else { v[at(from)] };
        let start_y = if d == 0 { 0 } else { start - from };
        while x > start && y > start_y && x > 0 && y > 0 && a[x as usize - 1] == b[y as usize - 1] {
            // The step itself comes before the run of equal lines it leads to.
            let step_end = if d == 0 {
                0
            } else if down {
                start
            } else {
                start + 1
            };
            if d > 0 && x <= step_end {
                break;
            }
            x -= 1;
            y -= 1;
            out.push((x as usize, y as usize));
        }
        (x, y) = (start, start_y);
    }
    out.reverse();
    Some(out)
}

pub(super) fn split(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// The edits that turn `old` into `new`, one per run of changed lines, trimmed to what differs.
pub fn edits(old: &str, new: &str) -> Vec<TextEdit> {
    let (a, b) = (split(old), split(new));
    let offsets = |lines: &[&str]| -> Vec<usize> {
        let mut at = 0;
        let mut out = vec![0];
        for line in lines {
            at += line.len();
            out.push(at);
        }
        out
    };
    let (oa, ob) = (offsets(&a), offsets(&b));
    let mut out = Vec::new();
    for (x, y) in hunks(&a, &b) {
        let start = oa[x.start];
        for mut edit in replace_all(&old[start..oa[x.end]], &new[ob[y.start]..ob[y.end]]) {
            edit.start += start as u32;
            edit.end += start as u32;
            out.push(edit);
        }
    }
    out
}

/// Lines both sides changed in different ways.
pub(super) struct Clash {
    /// The first line (from 1) in the base.
    pub line: usize,
    pub base: String,
    pub ours: String,
    pub theirs: String,
}

/// The three-way merge by lines; where both sides changed the same lines, `decide` says what stands.
pub(super) fn merge(base: &str, ours: &str, theirs: &str, decide: &mut dyn FnMut(Clash) -> String) -> String {
    let (b, o, t) = (split(base), split(ours), split(theirs));
    let (ho, ht) = (hunks(&b, &o), hunks(&b, &t));
    let mut out = String::new();
    let (mut i, mut j, mut at) = (0, 0, 0);
    // How far the lines of a side are ahead of the base's.
    let (mut shift_o, mut shift_t) = (0isize, 0isize);
    while i < ho.len() || j < ht.len() {
        let start = ho
            .get(i)
            .map(|h| h.0.start)
            .into_iter()
            .chain(ht.get(j).map(|h| h.0.start))
            .min()
            .unwrap_or(at);
        let mut end = start;
        let (from_i, from_j) = (i, j);
        // The run of hunks that touch each other.
        loop {
            if let Some(h) = ho.get(i).filter(|h| h.0.start <= end) {
                end = end.max(h.0.end);
                i += 1;
            } else if let Some(h) = ht.get(j).filter(|h| h.0.start <= end) {
                end = end.max(h.0.end);
                j += 1;
            } else {
                break;
            }
        }
        out.extend(b[at..start].iter().copied());
        let side = |lines: &[&str], hunks: &[(Range<usize>, Range<usize>)], shift: &mut isize| {
            let from = (start as isize + *shift) as usize;
            *shift += hunks
                .iter()
                .map(|(x, y)| y.len() as isize - x.len() as isize)
                .sum::<isize>();
            lines[from..(end as isize + *shift) as usize].concat()
        };
        let ours = side(&o, &ho[from_i..i], &mut shift_o);
        let theirs = side(&t, &ht[from_j..j], &mut shift_t);
        if from_i == i {
            out.push_str(&theirs);
        } else if from_j == j || ours == theirs {
            out.push_str(&ours);
        } else {
            out.push_str(&decide(Clash {
                line: start + 1,
                base: b[start..end].concat(),
                ours,
                theirs,
            }));
        }
        at = end;
    }
    out.extend(b[at..].iter().copied());
    out
}
