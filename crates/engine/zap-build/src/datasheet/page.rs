//! The text of a page with the place of each word: lines, the numbers in them with their units, and the columns of a
//! table. A PDF has glyphs at places and nothing else, so all of this is read off the places.

/// A character as it is drawn, `y` downwards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub char: char,
    pub x0: f32,
    pub x1: f32,
    /// The baseline.
    pub y: f32,
    /// The height of the font.
    pub size: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn join(self, other: Rect) -> Rect {
        Rect {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    pub fn middle(self) -> f32 {
        f32::midpoint(self.x0, self.x1)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub at: Rect,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub words: Vec<Word>,
    pub y: f32,
    pub size: f32,
}

/// A number as it stands on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    pub value: f64,
    /// `±20`: the page states `-20` as well.
    pub is_either: bool,
    /// What stands right behind it, if that is a unit.
    pub unit: Option<Unit>,
    pub at: Rect,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    /// Counted from 1, as the PDF counts them.
    pub number: u32,
    pub width: f32,
    pub height: f32,
    pub lines: Vec<Line>,
}

/// A unit as a factor and what it measures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    pub scale: f64,
    pub of: &'static str,
}

const UNITS: [(&str, &str); 24] = [
    ("%", "%"),
    ("Volts", "V"),
    ("Volt", "V"),
    ("Amps", "A"),
    ("V", "V"),
    ("A", "A"),
    ("W", "W"),
    ("Ω", "Ω"),
    ("ohm", "Ω"),
    ("ohms", "Ω"),
    ("Ohm", "Ω"),
    ("Ohms", "Ω"),
    ("Hz", "Hz"),
    ("F", "F"),
    ("H", "H"),
    ("s", "s"),
    ("sec", "s"),
    ("m", "m"),
    ("°C", "°C"),
    ("℃", "°C"),
    ("degC", "°C"),
    ("°C/W", "°C/W"),
    ("K/W", "°C/W"),
    ("bps", "bps"),
];

impl Unit {
    /// `None` for what is no unit. `VRMS` and `VDC` are volts.
    pub fn read(text: &str) -> Option<Unit> {
        let text: String = text
            .trim_matches(|c: char| "()[],;.*:".contains(c))
            .chars()
            .map(even)
            .collect();
        let bare = ["RMS", "rms", "DC", "dc", "pp", "PP", "p-p"]
            .iter()
            .find_map(|end| text.strip_suffix(end));
        let text = bare.unwrap_or(&text);
        let plain = |text: &str| UNITS.iter().find(|(name, _)| *name == text).map(|(_, of)| *of);
        if let Some(of) = plain(text) {
            return Some(Unit { scale: 1.0, of });
        }
        let first = text.chars().next()?;
        let scale = match first {
            'p' => 1e-12,
            'n' => 1e-9,
            'u' => 1e-6,
            'm' => 1e-3,
            'c' if text == "cm" => 1e-2,
            'k' | 'K' => 1e3,
            'M' => 1e6,
            'G' => 1e9,
            _ => return None,
        };
        let of = plain(&text[first.len_utf8()..]).filter(|of| !["%", "°C", "°C/W"].contains(of))?;
        Some(Unit { scale, of })
    }
}

/// One way to write what documents write in several: dashes, micro, ohm.
fn even(c: char) -> char {
    match c {
        '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{f02d}' => '-',
        'µ' | 'μ' | '\u{f06d}' => 'u',
        '\u{2126}' | '\u{f057}' => 'Ω',
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201c}' | '\u{201d}' => '"',
        'º' | '˚' => '°',
        '\u{a0}' => ' ',
        c => c,
    }
}

/// `text` for a comparison: one way of writing, small letters, without spaces. They are the least certain thing in a PDF.
pub fn squash(text: &str) -> String {
    let text = text.replace('ﬁ', "fi").replace('ﬂ', "fl").replace("...", "…");
    let kept = text.chars().map(even).filter(|c| !c.is_whitespace());
    kept.flat_map(char::to_lowercase).collect()
}

/// Whether two values are the same but for how they were written.
pub fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs())
}

impl Line {
    fn of(mut glyphs: Vec<Glyph>) -> Line {
        glyphs.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        // Bold letters are often one letter drawn twice.
        glyphs.dedup_by(|b, a| a.char == b.char && (b.x0 - a.x0).abs() < 0.12 * a.size);
        let mut line = Line::default();
        let mut open: Option<(Word, f32)> = None;
        for glyph in glyphs {
            line.size = line.size.max(glyph.size);
            let ends = glyph.char.is_whitespace() || glyph.char.is_control();
            if let Some((word, size)) = &open
                && (ends || glyph.x0 - word.at.x1 > 0.18 * size.max(glyph.size))
            {
                line.words.extend(open.take().map(|(word, _)| word));
            }
            if ends {
                continue;
            }
            let at = Rect {
                x0: glyph.x0,
                y0: glyph.y - 0.8 * glyph.size,
                x1: glyph.x1,
                y1: glyph.y + 0.2 * glyph.size,
            };
            match &mut open {
                Some((word, size)) => {
                    word.text.push(glyph.char);
                    word.at = word.at.join(at);
                    *size = glyph.size;
                }
                None => {
                    let text = glyph.char.to_string();
                    open = Some((Word { text, at }, glyph.size));
                }
            }
        }
        line.words.extend(open.map(|(word, _)| word));
        line
    }

    /// The words with a space between them; wide gaps, as between the columns of a table, are three.
    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut end: Option<f32> = None;
        for word in &self.words {
            if let Some(end) = end {
                out.push_str(if word.at.x0 - end > 1.2 * self.size {
                    "   "
                } else {
                    " "
                });
            }
            out.push_str(&word.text);
            end = Some(word.at.x1);
        }
        out
    }

    /// Whether a table of values begins below it.
    pub fn is_heading(&self) -> bool {
        let text = self.squashed();
        [
            "characteristics",
            "ratings",
            "operatingconditions",
            "operatingranges",
        ]
        .iter()
        .any(|name| text.contains(name))
            && self.words.len() < 24
            && !text.contains("listedunder")
    }

    /// The words in front of its first number: what a line of a table is about.
    pub fn names(&self) -> &[Word] {
        let first = self.numbers().first().map(|n| n.at.x0);
        let end = first.and_then(|x| self.words.iter().position(|w| w.at.x0 >= x));
        &self.words[..end.unwrap_or(self.words.len())]
    }

    fn squashed(&self) -> String {
        self.words.iter().map(|w| squash(&w.text)).collect()
    }

    /// Where `words`, squashed, stand on it.
    fn find(&self, words: &str) -> Option<Rect> {
        let text = self.squashed();
        let start = text.find(words)?;
        let end = start + words.len();
        let mut at = 0;
        let mut found: Option<Rect> = None;
        for word in &self.words {
            let next = at + squash(&word.text).len();
            if at < end && next > start {
                found = Some(found.map_or(word.at, |f| f.join(word.at)));
            }
            at = next;
        }
        found
    }

    /// The numbers on it. Digits inside of a name (`AP2112`) are none.
    pub fn numbers(&self) -> Vec<Number> {
        let mut out = Vec::new();
        for (index, word) in self.words.iter().enumerate() {
            let chars: Vec<char> = word.text.chars().map(even).collect();
            let mut at = 0;
            while at < chars.len() {
                let is_name = at > 0 && (chars[at - 1].is_alphanumeric() || chars[at - 1] == '_');
                if !chars[at].is_ascii_digit() || is_name {
                    at += 1;
                    continue;
                }
                let start = at;
                while at < chars.len()
                    && (chars[at].is_ascii_digit()
                        || (chars[at] == '.' && chars.get(at + 1).is_some_and(char::is_ascii_digit)))
                {
                    at += 1;
                }
                let digits: String = chars[start..at].iter().collect();
                let Ok(mut value) = digits.parse::<f64>() else {
                    continue;
                };
                // A dash between two numbers is `to`.
                let before = (start > 0).then(|| chars[start - 1]);
                let is_first = start < 2 || !chars[start - 2].is_alphanumeric();
                let lone = |w: &Word, signs: &[&str]| signs.contains(&squash(&w.text).as_str());
                let alone = start == 0
                    && index > 0
                    && lone(&self.words[index - 1], &["-", "+-", "±"])
                    && word.at.x0 - self.words[index - 1].at.x1 < 0.5 * self.size
                    && (index < 2 || !self.words[index - 2].text.ends_with(|c: char| c.is_ascii_digit()));
                let is_either = before == Some('±') || (alone && lone(&self.words[index - 1], &["+-", "±"]));
                if !is_either && ((before == Some('-') && is_first) || alone) {
                    value = -value;
                }
                let rest: String = chars[at..]
                    .iter()
                    .take_while(|c| c.is_alphabetic() || "%°/Ω-".contains(**c))
                    .collect();
                let unit = match rest.is_empty() {
                    false => Unit::read(rest.trim_end_matches('-')),
                    true => self
                        .words
                        .get(index + 1)
                        .filter(|next| at == chars.len() && next.at.x0 - word.at.x1 < 0.6 * self.size)
                        .and_then(|next| Unit::read(&next.text)),
                };
                // `3V3` and `2D` are names.
                if !rest.is_empty() && unit.is_none() && rest.starts_with(char::is_alphabetic) {
                    continue;
                }
                out.push(Number {
                    value,
                    is_either,
                    unit,
                    at: word.at,
                });
            }
        }
        out
    }
}

/// The columns of a table of limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Min,
    Typical,
    Max,
}

/// What a table is about, by the heading above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    AbsoluteMaximum,
    Operating,
}

impl Page {
    pub fn of(number: u32, width: f32, height: f32, mut glyphs: Vec<Glyph>) -> Page {
        glyphs.retain(|g| g.size > 0.5);
        glyphs.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x0.total_cmp(&b.x0)));
        let mut lines: Vec<Line> = Vec::new();
        let mut open: Vec<Glyph> = Vec::new();
        let mut close = |open: &mut Vec<Glyph>| {
            // The letters that are no index say where the line is.
            let size = open.iter().map(|g| g.size).fold(0.0, f32::max);
            let base: Vec<f32> = open.iter().filter(|g| g.size > 0.9 * size).map(|g| g.y).collect();
            let y = base.get(base.len() / 2).copied().unwrap_or_default();
            let line = Line::of(std::mem::take(open));
            if !line.words.is_empty() {
                lines.push(Line { y, ..line });
            }
        };
        for glyph in glyphs {
            if let Some(last) = open.last()
                && glyph.y - last.y > 0.38 * glyph.size.min(last.size).max(4.0)
            {
                close(&mut open);
            }
            open.push(glyph);
        }
        close(&mut open);
        Page {
            number,
            width,
            height,
            lines,
        }
    }

    /// Lines for people and models, in reading order.
    pub fn text(&self) -> String {
        self.lines.iter().map(|l| l.text() + "\n").collect()
    }

    /// The lines with `words` on them, and where.
    pub fn find(&self, words: &str) -> Vec<(usize, Rect)> {
        let words = squash(words);
        if words.is_empty() {
            return Vec::new();
        }
        let lines = self.lines.iter().enumerate();
        lines.filter_map(|(i, l)| Some((i, l.find(&words)?))).collect()
    }

    /// The lines with the row that `words` were read from, where another program read it: the same words in another order, because it
    /// takes subscripts, stacked cells and the columns of a row in its own. Every word but one in ten has to stand within a line
    /// and a half of the place. A quotation that ends in `..` was cut there.
    pub fn find_row(&self, words: &str) -> Vec<(usize, Rect)> {
        let (cut, words) = match words.trim_end().strip_suffix("..") {
            Some(rest) => (true, rest.trim_end()),
            None => (false, words.trim()),
        };
        let mut wanted: Vec<String> = words
            .split_whitespace()
            .map(squash)
            .filter(|w| !w.is_empty())
            .collect();
        if cut {
            wanted.pop();
        }
        if wanted.len() < 2 || !wanted.iter().any(|w| w.chars().any(char::is_alphabetic)) {
            return Vec::new();
        }
        let scored = self.lines.iter().enumerate().map(|(i, line)| {
            let reach = 1.5 * line.size.max(1.0);
            let near = self.lines.iter().filter(|l| (l.y - line.y).abs() <= reach);
            let row: String = near.map(Line::squashed).collect();
            (
                wanted.iter().filter(|w| row.contains(w.as_str())).count(),
                i,
                line,
            )
        });
        let enough = wanted.len() - wanted.len() / 10;
        let scored: Vec<_> = scored.filter(|(count, ..)| *count >= enough).collect();
        // Of neighbours that reach the same row the one that itself has most of the words.
        let own = |line: &Line| {
            let text = line.squashed();
            wanted.iter().filter(|w| text.contains(w.as_str())).count()
        };
        let best = scored.iter().map(|(_, _, line)| own(line)).max().unwrap_or(0);
        let kept = scored.into_iter().filter(|(_, _, line)| own(line) == best);
        kept.filter_map(|(_, i, line)| {
            let at = line.words.iter().map(|w| w.at).reduce(Rect::join)?;
            Some((i, at))
        })
        .collect()
    }

    /// [`Page::find`], or else [`Page::find_row`].
    pub fn find_any(&self, words: &str) -> Vec<(usize, Rect)> {
        match self.find(words) {
            found if found.is_empty() => self.find_row(words),
            found => found,
        }
    }

    /// Whether `words` stand anywhere, also across two lines.
    pub fn has(&self, words: &str) -> bool {
        let all: String = self.lines.iter().map(Line::squashed).collect();
        all.contains(&squash(words))
    }

    /// The numbers of the lines near line `at`, with the distance in line heights.
    pub fn near(&self, at: usize, reach: f32) -> Vec<(f32, Number)> {
        let Some(line) = self.lines.get(at) else {
            return Vec::new();
        };
        let far = |l: &Line| (l.y - line.y).abs() / line.size.max(1.0);
        let lines = self.lines.iter().filter(|l| far(l) <= reach);
        lines
            .flat_map(|l| l.numbers().into_iter().map(move |n| (far(l), n)))
            .collect()
    }

    /// The units that may hold for the number at `at`: what stands behind it, else the column of units at its height, where
    /// one cell can be about several lines.
    pub fn units(&self, number: &Number) -> Vec<Unit> {
        if let Some(unit) = number.unit {
            return vec![unit];
        }
        let y = number.at.y1;
        let headers = self.lines.iter().filter(|l| l.y < number.at.y0);
        let header = headers.rev().find_map(|line| {
            let mut words = line.words.iter();
            words.find(|w| ["unit", "units"].contains(&squash(&w.text).as_str()))
        });
        let mut found: Vec<(f32, Unit)> = Vec::new();
        for line in &self.lines {
            for word in &line.words {
                let fits = match header {
                    Some(header) => {
                        word.at.y0 > header.at.y0
                            && word.at.x0 < header.at.x1 + line.size
                            && word.at.x1 > header.at.x0 - line.size
                    }
                    None => word.at.x0 > number.at.x1 && (word.at.y1 - y).abs() < 0.5 * line.size,
                };
                if fits && let Some(unit) = Unit::read(&word.text) {
                    found.push((word.at.y1 - y, unit));
                }
            }
        }
        let on_line = |d: f32| d.abs() < 0.45 * (number.at.y1 - number.at.y0);
        if found.iter().any(|(d, _)| on_line(*d)) {
            found.retain(|(d, _)| on_line(*d));
            return found.into_iter().map(|(_, u)| u).collect();
        }
        // The cell above or the one below is meant: a file does not say which.
        let above = found
            .iter()
            .filter(|(d, _)| *d < 0.0)
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let below = found
            .iter()
            .filter(|(d, _)| *d > 0.0)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        above.into_iter().chain(below).map(|(_, u)| *u).collect()
    }

    /// The unit in the head of the column that the number at `at` stands in. Weaker than [`Page::units`]: letters of a head
    /// are lost easily, a micro above all.
    pub fn head_unit(&self, at: Rect) -> Option<Unit> {
        let above = self.lines.iter().rev().filter(|l| l.y < at.y0);
        let mut words = above.flat_map(|l| &l.words);
        words.find_map(|w| {
            let is_over = w.at.x0 <= at.x1 && w.at.x1 >= at.x0;
            is_over.then(|| Unit::read(&w.text)).flatten()
        })
    }
    /// The column of the number at `at`, by the nearest line above with at least two of `Min`, `Typ` and `Max`.
    pub fn column(&self, at: Rect) -> Option<Column> {
        let name = |word: &Word| match squash(&word.text).trim_matches(|c: char| !c.is_alphabetic()) {
            "min" | "minimum" => Some(Column::Min),
            "typ" | "typical" | "nom" | "nominal" => Some(Column::Typical),
            "max" | "maximum" => Some(Column::Max),
            _ => None,
        };
        let above = self.lines.iter().rev().filter(|l| l.y < at.y0);
        let columns = above.map(|line| {
            let named = line.words.iter().filter_map(|w| Some((w.at.middle(), name(w)?)));
            named.collect::<Vec<_>>()
        });
        let columns = columns.into_iter().find(|c| c.len() >= 2)?;
        let gaps = columns.windows(2).map(|w| (w[1].0 - w[0].0).abs());
        let gap = gaps.fold(f32::INFINITY, f32::min);
        let far = |x: f32| (x - at.middle()).abs();
        let nearest = columns.iter().min_by(|a, b| far(a.0).total_cmp(&far(b.0)))?;
        (far(nearest.0) < 0.6 * gap).then_some(nearest.1)
    }

    /// The nearest heading above line `at` that says what kind of limits follow.
    pub fn section(&self, at: usize) -> Option<Section> {
        let starts = |line: &Line| {
            let text = line.squashed();
            let text = text.trim_start_matches(|c: char| !c.is_alphabetic());
            if text.starts_with("absolutemaximum") || text.starts_with("maximumratings") {
                return Some(Section::AbsoluteMaximum);
            }
            let operating = [
                "recommendedoperating",
                "electricalcharacteristics",
                "operatingconditions",
                "operatingranges",
                "dcelectrical",
                "supplycharacteristics",
            ];
            let is_operating = operating.iter().any(|name| text.starts_with(name));
            is_operating.then_some(Section::Operating)
        };
        self.lines.get(..=at)?.iter().rev().find_map(starts)
    }
}
