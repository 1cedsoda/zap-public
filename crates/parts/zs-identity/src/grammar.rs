use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A series part-number grammar: literal text with `{field}` slots, each slot a closed list of codes with
/// what they mean. `AP2112K-{vout}TRG1` with `vout = {1.2: "1.2 V", 3.3: "3.3 V"}` names every member.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grammar {
    pub series: String,
    pub pattern: String,
    pub fields: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
}

#[derive(Debug, PartialEq)]
pub struct GrammarError(pub String);

impl Grammar {
    fn regex(&self) -> Result<(Regex, Vec<String>), GrammarError> {
        let mut re = String::from("^");
        let mut names = Vec::new();
        let mut rest = self.pattern.as_str();
        while let Some(open) = rest.find('{') {
            re.push_str(&regex::escape(&rest[..open]));
            let close = rest[open..]
                .find('}')
                .ok_or_else(|| GrammarError("unclosed {".into()))?
                + open;
            let name = &rest[open + 1..close];
            let codes = self
                .fields
                .get(name)
                .ok_or_else(|| GrammarError(format!("no field {name}")))?;
            let mut alts: Vec<&String> = codes.keys().collect();
            alts.sort_by_key(|a| std::cmp::Reverse(a.len()));
            let alts: Vec<String> = alts.into_iter().map(|a| regex::escape(a)).collect();
            re.push_str(&format!("({})", alts.join("|")));
            names.push(name.to_owned());
            rest = &rest[close + 1..];
        }
        re.push_str(&regex::escape(rest));
        re.push('$');
        Ok((Regex::new(&re).map_err(|e| GrammarError(e.to_string()))?, names))
    }

    /// The field bindings if `mpn` is a member of the series.
    pub fn matches(&self, mpn: &str) -> Option<BTreeMap<String, String>> {
        let (re, names) = self.regex().ok()?;
        let caps = re.captures(mpn)?;
        Some(
            names
                .iter()
                .enumerate()
                .map(|(i, n)| (n.clone(), caps[i + 1].to_owned()))
                .collect(),
        )
    }

    /// Every member's part number with its bindings, in a stable order.
    pub fn expand(&self) -> Vec<(String, BTreeMap<String, String>)> {
        let mut out = vec![(String::new(), BTreeMap::new())];
        let mut rest = self.pattern.as_str();
        while !rest.is_empty() {
            match rest.find('{') {
                Some(open) => {
                    let lit = &rest[..open];
                    for (s, _) in &mut out {
                        s.push_str(lit);
                    }
                    let close = rest[open..].find('}').map_or(rest.len() - 1, |c| c + open);
                    let name = &rest[open + 1..close];
                    let codes: Vec<&String> = self
                        .fields
                        .get(name)
                        .map(|m| m.keys().collect())
                        .unwrap_or_default();
                    let mut next = Vec::new();
                    for (s, b) in &out {
                        for c in &codes {
                            let mut b = b.clone();
                            b.insert(name.to_owned(), (*c).clone());
                            next.push((format!("{s}{c}"), b));
                        }
                    }
                    out = next;
                    rest = &rest[close + 1..];
                }
                None => {
                    for (s, _) in &mut out {
                        s.push_str(rest);
                    }
                    rest = "";
                }
            }
        }
        out
    }

    /// What a member's codes mean, as `(field, meaning)`.
    pub fn meanings(&self, bindings: &BTreeMap<String, String>) -> Vec<(String, serde_json::Value)> {
        bindings
            .iter()
            .filter_map(|(f, code)| Some((f.clone(), self.fields.get(f)?.get(code)?.clone())))
            .collect()
    }
}
