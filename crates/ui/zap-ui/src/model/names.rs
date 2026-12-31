//! From a name in the source to what the views call it (`code.go_to_view`).

use zap_client::Replica;
use zap_client::focus::NetIndex;
use zap_protocol::scene::PickKind;

use super::Selected;

/// The design path written at the byte `at` of `text`, up to the segment `at` is in: on `vcc` of `u1.vcc` the whole,
/// on `u1` only that.
pub fn path_at(text: &str, at: usize) -> Option<&str> {
    let (before, after) = (text.get(..at)?, text.get(at..)?);
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| word(*c) || matches!(c, '.' | '[' | ']'))
        .last()
        .map_or(at, |(i, _)| i);
    let mut end = at + after.find(|c| !word(c)).unwrap_or(after.len());
    let index = text.get(end..)?;
    if index.starts_with('[')
        && let Some(close) = index.find(']')
        && index[1..close].chars().all(|c| c.is_ascii_digit())
        && close > 1
    {
        end += close + 1;
    }
    let path = text.get(start..end)?.trim_matches('.');
    path.starts_with(|c: char| c.is_alphabetic() || c == '_')
        .then_some(path)
}

/// What the views draw for `path`: that instance or net, else the first instance of this name in a block, else what
/// holds it.
pub fn find(replica: &Replica, path: &str) -> Option<Selected> {
    let scenes = || replica.scenes.values();
    let instances = || {
        scenes()
            .flat_map(|scene| &scene.picks)
            .filter(|(_, pick)| pick.kind == PickKind::Instance)
            .map(|(_, pick)| pick.name.as_str())
    };
    if instances().any(|name| name == path) {
        return Some(Selected::Instance(path.to_owned()));
    }
    let net = scenes().find_map(|scene| {
        let at = NetIndex::new(&scene.nets).at(path)?;
        Some(scene.nets.nets.get(at)?.name.clone())
    });
    if let Some(net) = net {
        return Some(Selected::Net(net));
    }
    let inside = instances()
        .filter(|name| name.strip_suffix(path).is_some_and(|rest| rest.ends_with('.')))
        .min_by(|a, b| crate::kit::natural_cmp(a, b));
    if let Some(name) = inside {
        return Some(Selected::Instance(name.to_owned()));
    }
    let (holder, _) = path.rsplit_once('.')?;
    find(replica, holder)
}

#[cfg(test)]
mod tests {
    use super::path_at;

    #[test]
    fn the_path_ends_with_the_segment_the_cursor_is_in() {
        let text = "    r1.a -> psu.led[2].k;";
        let at = |word: &str| text.find(word).map(|i| path_at(text, i + 1));
        assert_eq!(at("r1"), Some(Some("r1")));
        assert_eq!(at("a ->"), Some(Some("r1.a")));
        assert_eq!(at("led"), Some(Some("psu.led[2]")));
        assert_eq!(at("k;"), Some(Some("psu.led[2].k")));
        // Before the first letter and after the last one.
        assert_eq!(path_at(text, 4), Some("r1"));
        assert_eq!(path_at(text, text.len() - 1), Some("psu.led[2].k"));
    }

    #[test]
    fn numbers_and_gaps_name_nothing() {
        assert_eq!(path_at("a = 10.5", 6), None);
        assert_eq!(path_at("a  b", 2), None);
        assert_eq!(path_at("Ω", 1), None);
    }
}
