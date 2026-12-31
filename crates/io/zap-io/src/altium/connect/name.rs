//! What nets and parts are called: ranges, channels, the order of names.

/// What gives a net its name, the strongest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Rank {
    FirstPower,
    Harness,
    Label,
    Power,
    Port,
}

impl Rank {
    pub(super) fn power(first: bool) -> Rank {
        if first { Rank::FirstPower } else { Rank::Power }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Candidate {
    pub rank: Rank,
    pub text: String,
    pub instance: usize,
}

/// `AD[0..7]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Range {
    pub text: String,
    /// In upper case.
    pub prefix: String,
    suffix: String,
    from: i64,
    to: i64,
}

/// More members than any bus has.
const MAX_MEMBERS: i64 = 4_096;

impl Range {
    pub(super) fn parse(text: &str) -> Option<Range> {
        let (prefix, rest) = text.trim().split_once('[')?;
        let (inside, suffix) = rest.split_once(']')?;
        let (from, to) = inside.split_once("..").or_else(|| inside.split_once(':'))?;
        let (from, to) = (from.trim().parse().ok()?, to.trim().parse().ok()?);
        let count = i64::checked_sub(to, from)?.checked_abs()?;
        (count < MAX_MEMBERS).then(|| Range {
            text: text.trim().to_owned(),
            prefix: prefix.to_ascii_uppercase(),
            suffix: suffix.to_ascii_uppercase(),
            from,
            to,
        })
    }

    /// What its members have in common.
    pub(super) fn name(&self) -> String {
        format!("{}{}", self.prefix, self.suffix)
    }

    pub(super) fn members(&self) -> impl Iterator<Item = String> + '_ {
        let range = self.from.min(self.to)..=self.from.max(self.to);
        range.map(|n| format!("{}{n}{}", self.prefix, self.suffix))
    }
}

/// A piece of a text for the natural order: digits count as a number.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Piece {
    Number(u64),
    Text(String),
}

pub(super) fn natural(text: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for c in text.chars() {
        match (c.to_digit(10), out.last_mut()) {
            (Some(d), Some(Piece::Number(n))) => *n = n.saturating_mul(10).saturating_add(u64::from(d)),
            (Some(d), _) => out.push(Piece::Number(u64::from(d))),
            (None, Some(Piece::Text(t))) => t.push(c.to_ascii_uppercase()),
            (None, _) => out.push(Piece::Text(c.to_ascii_uppercase().to_string())),
        }
    }
    out
}

/// The order of designators and pin numbers: `R9` before `R11`, numbers before names, punctuation before letters.
pub(super) fn designator_key(text: &str) -> Vec<Piece> {
    natural(text)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(t) => Piece::Text(t.replace('_', "\u{1}")),
            number => number,
        })
        .collect()
}

/// `$ChannelAlpha`: after `Z` the characters go on as they are in ASCII.
pub(super) fn letter(n: usize) -> String {
    let code = u32::try_from(n).ok().and_then(|n| n.checked_add(64));
    code.and_then(char::from_u32)
        .map_or_else(|| n.to_string(), String::from)
}

/// The name of a part or net in a channel of a repeated sheet.
pub(super) fn in_channel(format: &str, name: &str, number: usize, room: &str) -> String {
    let digits = name.bytes().rev().take_while(u8::is_ascii_digit).count();
    let (prefix, index) = name.split_at(name.len() - digits);
    let number_text = number.to_string();
    let letter = letter(number);
    // The longest first: `$ComponentPrefix` is not `$Component` and `Prefix`.
    let tokens = [
        ("$ComponentPrefix", prefix),
        ("$ComponentIndex", index),
        ("$ChannelIndex", number_text.as_str()),
        ("$ChannelAlpha", letter.as_str()),
        ("$Component", name),
        ("$RoomName", room),
    ];
    let mut out = String::new();
    let mut rest = format;
    'text: while let Some(c) = rest.chars().next() {
        for (token, value) in tokens {
            if let Some(after) = rest.strip_prefix(token) {
                out.push_str(value);
                rest = after;
                continue 'text;
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// A name and its `_P` or `_N`, which stays last.
pub(super) fn pair_suffix(name: &str) -> (&str, &str) {
    let at = name.len().saturating_sub(2);
    match name.get(at..) {
        Some(end) if at > 0 && matches!(end, "_P" | "_N" | "_p" | "_n") => name.split_at(at),
        _ => (name, ""),
    }
}

pub(super) fn with_suffix(name: &str, suffix: &str) -> String {
    let (stem, pair) = pair_suffix(name);
    format!("{stem}{suffix}{pair}")
}
