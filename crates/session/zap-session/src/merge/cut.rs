//! Leaves out what a merge need not look at: runs of whole statements that are the same in every version are taken out
//! before the texts are parsed, and put back into the result. A marker of white space holds the place; it stands in the
//! gap between two statements every version has, and the merge copies gaps as they are.
//!
//! What is left has the same parts, keys and order as the whole, so the result is that of merging whole files. Where a
//! run ends is read from the tokens alone, and only where that is beyond doubt ([`Mark`]); anything unusual leaves the
//! texts as they are.

use std::ops::Range;

use super::lines;
use super::outline::Grammar;

/// Smaller files are merged whole.
const WORTH: usize = 8 << 10;
/// The fewest lines taken out in one piece.
const PIECE: usize = 8;

/// What a token says about where statements end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Space,
    Comment,
    Open,
    Close,
    /// A word; `begins`: on a new line it starts a statement, `ends`: a statement may end with it.
    Word {
        begins: bool,
        ends: bool,
    },
    /// A literal, with which a statement may end.
    Literal,
    /// An operator or a separator: the statement may go on behind it.
    Other,
}

/// Versions of a text without what they share.
pub(super) struct Cut<'a, const N: usize> {
    pub texts: [String; N],
    pieces: Vec<&'a str>,
}

/// A line no source has: only white space, in a pattern.
const MARKER: &str = "\t \t\t  \t\t\t   ";
/// The digits of the number behind the pattern, a space for 0 and a tab for 1.
const DIGITS: usize = 24;

fn marker(index: usize) -> String {
    let digits = (0..DIGITS)
        .rev()
        .map(|bit| if index >> bit & 1 == 1 { '\t' } else { ' ' });
    MARKER.chars().chain(digits).chain(['\n']).collect()
}

impl<'a, const N: usize> Cut<'a, N> {
    /// `None` when there is nothing worth taking out.
    pub fn new<G: Grammar>(texts: [&'a str; N]) -> Option<Cut<'a, N>> {
        let [first, others @ ..] = texts.as_slice() else {
            return None;
        };
        if texts.iter().any(|t| t.len() < WORTH || t.contains(MARKER)) {
            return None;
        }
        let split = lines::split(first);
        let hunks: Vec<_> = others
            .iter()
            .map(|other| lines::hunks(&split, &lines::split(other)))
            .collect();
        // The runs of lines no version changed; an insertion ends a run too.
        let mut edges: Vec<Range<usize>> = hunks.iter().flatten().map(|(a, _)| a.clone()).collect();
        edges.sort_by_key(|r| (r.start, r.end));
        let mut runs = Vec::new();
        let mut at = 0;
        for edge in edges {
            if edge.start >= at + PIECE {
                runs.push(at..edge.start);
            }
            at = at.max(edge.end);
        }
        if split.len() >= at + PIECE {
            runs.push(at..split.len());
        }
        if runs.is_empty() {
            return None;
        }
        let mut starts = Vec::with_capacity(split.len() + 1);
        let mut offset = 0;
        for line in &split {
            starts.push(offset);
            offset += line.len();
        }
        starts.push(offset);
        let survey = survey::<G>(first, &starts)?;
        let cuts: Vec<Range<usize>> = runs.into_iter().flat_map(|run| cuts(&survey, run)).collect();
        if cuts.is_empty() || cuts.len() >= 1 << DIGITS {
            return None;
        }
        let pieces: Vec<&str> = cuts
            .iter()
            .map(|c| first.get(starts[c.start]..starts[c.end]).unwrap_or(""))
            .collect();
        let mut out = texts.map(|_| String::new());
        for (k, (out, text)) in out.iter_mut().zip(texts).enumerate() {
            let moved = k.checked_sub(1).and_then(|k| hunks.get(k));
            let mut at = 0;
            let mut passed = 0;
            // How far this version is ahead of the first one, in bytes.
            let mut shift = 0isize;
            let ends = line_ends(text, k > 0);
            for (index, cut) in cuts.iter().enumerate() {
                while let Some((a, b)) = moved
                    .and_then(|h| h.get(passed))
                    .filter(|(a, _)| a.end <= cut.start)
                {
                    let theirs = ends.get(b.end).copied().unwrap_or(text.len());
                    shift = theirs as isize - starts[a.end] as isize;
                    passed += 1;
                }
                let start = usize::try_from(starts[cut.start] as isize + shift).ok()?;
                let piece = pieces.get(index)?;
                if text.get(start..start + piece.len()) != Some(*piece) {
                    return None;
                }
                out.push_str(text.get(at..start)?);
                out.push_str(&marker(index));
                at = start + piece.len();
            }
            out.push_str(text.get(at..)?);
        }
        Some(Cut { texts: out, pieces })
    }

    pub fn views(&self) -> [&str; N] {
        std::array::from_fn(|i| self.texts[i].as_str())
    }

    /// `text` with every piece back in its place; `None` when one is missing or there twice.
    pub fn whole(&self, text: &str) -> Option<String> {
        let mut seen = vec![false; self.pieces.len()];
        let out = self.fill(text, |index| !std::mem::replace(&mut seen[index], true))?;
        seen.iter().all(|s| *s).then_some(out)
    }

    /// `text`, a part of a version, with the pieces that were in it.
    pub fn part(&self, text: String) -> String {
        if !text.contains(MARKER) {
            return text;
        }
        self.fill(&text, |_| true).unwrap_or(text)
    }

    fn fill(&self, text: &str, mut accept: impl FnMut(usize) -> bool) -> Option<String> {
        let mut out = String::with_capacity(text.len() + self.pieces.iter().map(|p| p.len()).sum::<usize>());
        let mut rest = text;
        while let Some(at) = rest.find(MARKER) {
            out.push_str(rest.get(..at)?);
            let digits = rest.get(at + MARKER.len()..)?;
            let index = digits
                .get(..DIGITS)?
                .chars()
                .fold(0, |n, c| n << 1 | usize::from(c == '\t'));
            out.push_str(self.pieces.get(index).filter(|_| accept(index))?);
            rest = digits.get(DIGITS..)?.strip_prefix('\n')?;
        }
        out.push_str(rest);
        Some(out)
    }
}

/// Where each line of `text` starts, and its end; nothing when not `wanted`.
fn line_ends(text: &str, wanted: bool) -> Vec<usize> {
    if !wanted {
        return Vec::new();
    }
    std::iter::once(0)
        .chain(text.split_inclusive('\n').scan(0, |at, line| {
            *at += line.len();
            Some(*at)
        }))
        .collect()
}

#[derive(Clone, Copy, Debug)]
struct Line {
    /// How many brackets are open at its start.
    depth: usize,
    /// The fewest open anywhere in it.
    low: usize,
    /// A statement starts here and the one before it is complete.
    begins: bool,
}

/// The lines of `text`; `None` when its brackets do not match.
fn survey<G: Grammar>(text: &str, starts: &[usize]) -> Option<Vec<Line>> {
    let mut out: Vec<Line> = Vec::with_capacity(starts.len());
    let mut open: Vec<u8> = Vec::new();
    // Whether a statement may end with the last token, and the line it is on.
    let (mut ends, mut last) = (false, usize::MAX);
    let mut matched = true;
    G::marks(text, &mut |mark, start| {
        if mark == Mark::Space || !matched {
            return;
        }
        while starts.get(out.len()).is_some_and(|s| *s <= start) {
            out.push(Line {
                depth: open.len(),
                low: open.len(),
                begins: false,
            });
        }
        let Some(line) = out.len().checked_sub(1) else {
            return;
        };
        let first = last != line;
        match mark {
            Mark::Space => {}
            Mark::Comment => {
                // Above a statement it belongs to that statement; behind one it changes nothing.
                if first {
                    ends = false;
                }
            }
            Mark::Open => {
                open.push(match text.as_bytes().get(start) {
                    Some(b'(') => b')',
                    Some(b'[') => b']',
                    _ => b'}',
                });
                ends = false;
            }
            Mark::Close => {
                matched = open.pop() == text.as_bytes().get(start).copied();
                out[line].low = out[line].low.min(open.len());
                ends = true;
            }
            Mark::Word {
                begins,
                ends: may_end,
            } => {
                if first {
                    out[line].begins = ends && begins && open.last().is_none_or(|b| *b == b'}');
                }
                ends = may_end;
            }
            Mark::Literal => ends = true,
            Mark::Other => ends = false,
        }
        last = line;
    });
    while out.len() < starts.len() {
        out.push(Line {
            depth: open.len(),
            low: open.len(),
            begins: false,
        });
    }
    (matched && open.is_empty()).then_some(out)
}

/// The pieces of `run` to take out: statements next to each other in one body, without the first and the last.
fn cuts(survey: &[Line], run: Range<usize>) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = run.start;
    while at < run.end {
        let here = survey[at];
        if !here.begins {
            at += 1;
            continue;
        }
        let mut statements = Vec::new();
        for (i, line) in survey.iter().enumerate().take(run.end).skip(at) {
            if line.begins && line.depth == here.depth {
                statements.push(i);
            }
            if line.low < here.depth {
                break;
            }
        }
        match statements.as_slice() {
            [_, from, .., to, last] if to - from >= PIECE => {
                out.push(*from..*to);
                at = *last;
            }
            _ => {}
        }
        at += 1;
    }
    out
}
