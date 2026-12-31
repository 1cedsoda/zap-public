use gpui::SharedString;

/// A command as the palette lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// Stable id the owner dispatches on (`view.zoom_in`).
    pub id: SharedString,
    /// What the palette shows and matches (`View: Zoom In`).
    pub title: SharedString,
    /// Keybinding hint (`ctrl-=`), shown right-aligned.
    pub keys: Option<SharedString>,
}

impl Command {
    pub fn new(id: impl Into<SharedString>, title: impl Into<SharedString>) -> Command {
        Command {
            id: id.into(),
            title: title.into(),
            keys: None,
        }
    }

    pub fn keys(mut self, keys: impl Into<SharedString>) -> Command {
        self.keys = Some(keys.into());
        self
    }
}

/// One match: which command, how well, and which characters of its title matched (char indices).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub index: usize,
    pub score: i32,
    pub positions: Vec<usize>,
}

/// The commands whose title contains the characters of `query` in order (case-insensitive, spaces in the
/// query ignored), best first; ties keep the commands' order. An empty query matches everything in order.
///
/// Scoring favours matches at word starts (after a space, `:`, `-`, `_`, `.`, `/` or a lower-to-upper
/// change), consecutive runs and an early first match; each skipped character costs a little.
pub fn filter_commands(commands: &[Command], query: &str) -> Vec<Match> {
    let needle: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    let mut matches: Vec<Match> = commands
        .iter()
        .enumerate()
        .filter_map(|(index, command)| {
            if needle.is_empty() {
                return Some(Match {
                    index,
                    score: 0,
                    positions: Vec::new(),
                });
            }
            score(&command.title, &needle).map(|(score, positions)| Match {
                index,
                score,
                positions,
            })
        })
        .collect();
    matches.sort_by(|a, b| b.score.cmp(&a.score).then(a.index.cmp(&b.index)));
    matches
}

/// Best-effort greedy match with one look-ahead: prefer the next occurrence that starts a word.
fn score(title: &str, needle: &[char]) -> Option<(i32, Vec<usize>)> {
    let chars: Vec<char> = title.chars().collect();
    let lower: Vec<char> = chars
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    let word_start = |i: usize| {
        i == 0 || {
            let prev = chars[i - 1];
            matches!(prev, ' ' | ':' | '-' | '_' | '.' | '/')
                || (prev.is_lowercase() && chars[i].is_uppercase())
        }
    };
    let mut positions = Vec::with_capacity(needle.len());
    let mut at = 0;
    for (k, &n) in needle.iter().enumerate() {
        let first = (at..lower.len()).find(|&i| lower[i] == n)?;
        // If this character does not continue a run, jump to a later word start with the same letter
        // when the rest of the needle still fits after it.
        let continues = positions.last().is_some_and(|&p: &usize| p + 1 == first);
        let chosen = if continues || word_start(first) {
            first
        } else {
            (first + 1..lower.len())
                .find(|&i| lower[i] == n && word_start(i) && fits(&lower, i + 1, &needle[k + 1..]))
                .unwrap_or(first)
        };
        positions.push(chosen);
        at = chosen + 1;
    }
    let mut score = 0i32;
    for (k, &p) in positions.iter().enumerate() {
        score += 1;
        if word_start(p) {
            score += 8;
        }
        if k > 0 && positions[k - 1] + 1 == p {
            score += 5;
        }
    }
    score -= positions.first().map_or(0, |&p| p.min(20) as i32);
    let span = positions.last().map_or(0, |&l| l + 1) - positions.first().copied().unwrap_or(0);
    score -= (span - positions.len()) as i32;
    Some((score, positions))
}

fn fits(lower: &[char], from: usize, rest: &[char]) -> bool {
    let mut at = from;
    for &n in rest {
        match (at..lower.len()).find(|&i| lower[i] == n) {
            Some(i) => at = i + 1,
            None => return false,
        }
    }
    true
}
