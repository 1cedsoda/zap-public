//! Whose site is whose: `data/truth/makers.toml` and the hosts of `data/eval/manufacturers.toml`.

use crate::net::host;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

/// Where makers put files that their own pages link: storage rented under the provider's name.
const STORAGE: &[&str] = &[
    "aliyuncs.com",
    "myqcloud.com",
    "cloudfront.net",
    "amazonaws.com",
    "azureedge.net",
    "azurefd.net",
    "windows.net",
    "googleapis.com",
    "akamaized.net",
    "b-cdn.net",
    "ctfassets.net",
    "prismic.io",
    "sanity.io",
    "shopify.com",
    "squarespace.com",
    "wixstatic.com",
    "filesusr.com",
    "usrfiles.com",
    "website-files.com",
    "webflow.com",
    "leadongcdn.com",
    "leadongcdn.cn",
    "thefastfile.com",
    "sofastcdn.com",
    "hubspotusercontent-na1.net",
    "hubspotusercontent-eu1.net",
    "hubspotusercontent00.net",
    "hubspotusercontent10.net",
    "hubspotusercontent20.net",
    "hubspotusercontent30.net",
    "hubspotusercontent40.net",
    "widen.net",
    "bynder.com",
    "yun300.cn",
    "300.cn",
    "myxypt.com",
    "qiniucdn.com",
    "clouddn.com",
    "faiusr.com",
    "faisys.com",
    "wsimg.com",
];

#[derive(Clone, Debug)]
pub struct Maker {
    pub slug: String,
    /// The table of the file: what it mostly makes.
    pub kind: String,
    pub sites: Vec<String>,
    pub want: usize,
    /// Addresses of sheets that no page has to lead to.
    pub links: Vec<String>,
}

pub struct Makers {
    pub all: Vec<Maker>,
    house: BTreeMap<String, String>,
    /// Domain to slug.
    hosts: BTreeMap<String, String>,
}

const WANT: usize = 45;

impl Makers {
    pub fn load(root: &Path) -> Result<Makers, String> {
        let read = |p: &str| {
            let p = root.join(p);
            std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))
        };
        Makers::parse(
            &read("data/truth/makers.toml")?,
            &read("data/eval/manufacturers.toml")?,
        )
    }

    pub fn parse(makers: &str, manufacturers: &str) -> Result<Makers, String> {
        let mut hosts: BTreeMap<String, String> =
            toml::from_str(manufacturers).map_err(|e| format!("manufacturers.toml: {e}"))?;
        let tables: BTreeMap<String, BTreeMap<String, toml::Value>> =
            toml::from_str(makers).map_err(|e| format!("makers.toml: {e}"))?;
        let mut all = Vec::new();
        let mut seen = HashSet::new();
        let house = tables
            .get("same")
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
            .collect();
        let want = tables.get("want");
        let given = |slug: &str| -> Vec<String> {
            let text = tables.get("links").and_then(|t| t.get(slug)?.as_str());
            let mut words = text.unwrap_or_default().split_whitespace();
            let form = words.next().unwrap_or_default();
            words.map(|w| form.replace("{}", w)).collect()
        };
        for (kind, list) in tables
            .iter()
            .filter(|(k, _)| !matches!(k.as_str(), "same" | "want" | "links"))
        {
            for (slug, sites) in list {
                let sites: Vec<String> = sites
                    .as_str()
                    .ok_or_else(|| format!("{slug}: sites are one string"))?
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
                if !seen.insert(slug.clone()) {
                    return Err(format!("{slug} stands twice in makers.toml"));
                }
                for s in &sites {
                    let h = host(&start(s)).unwrap_or_default();
                    hosts
                        .entry(h.strip_prefix("www.").unwrap_or(&h).to_owned())
                        .or_insert_with(|| slug.clone());
                }
                all.push(Maker {
                    slug: slug.clone(),
                    kind: kind.clone(),
                    sites,
                    want: want
                        .and_then(|w| w.get(slug))
                        .and_then(toml::Value::as_integer)
                        .map_or(WANT, |n| n as usize),
                    links: given(slug),
                });
            }
        }
        // Makers known from the library links alone have no start page.
        let more: Vec<String> = hosts.values().filter(|s| !seen.contains(*s)).cloned().collect();
        for slug in more {
            if seen.insert(slug.clone()) {
                all.push(Maker {
                    slug,
                    kind: "links".into(),
                    sites: Vec::new(),
                    want: WANT,
                    links: Vec::new(),
                });
            }
        }
        Ok(Makers { all, house, hosts })
    }

    /// The maker a host belongs to.
    pub fn of(&self, url: &str) -> Option<&str> {
        let h = host(url)?;
        let mut at = h.as_str();
        loop {
            if let Some(m) = self.hosts.get(at) {
                return Some(m);
            }
            at = at.split_once('.')?.1;
        }
    }

    /// The house a maker belongs to: bought brands count as one where a house style matters.
    pub fn house<'a>(&'a self, slug: &'a str) -> &'a str {
        let mut at = slug;
        for _ in 0..4 {
            match self.house.get(at) {
                Some(h) => at = h,
                None => break,
            }
        }
        at
    }

    /// Whether a request for `maker` may go to this URL: its own sites, those of its house, and the storage
    /// a page of its own pointed to.
    pub fn may_ask(&self, maker: &Maker, url: &str) -> bool {
        if storage(url) {
            return true;
        }
        self.of(url)
            .is_some_and(|m| self.house(m) == self.house(&maker.slug))
    }
}

/// The address of a site of the list: HTTPS unless it says otherwise.
pub fn start(site: &str) -> String {
    if site.contains("://") {
        site.to_owned()
    } else {
        format!("https://{site}")
    }
}
pub fn storage(url: &str) -> bool {
    host(url).is_some_and(|h| {
        STORAGE
            .iter()
            .any(|s| h.strip_suffix(s).is_some_and(|r| r.ends_with('.')))
    })
}

/// What a refusal holds for: the host, with and without `www`. Other hosts of the maker answer for themselves.
pub fn place(url: &str) -> String {
    let h = host(url).unwrap_or_default();
    h.strip_prefix("www.").map_or(h.clone(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_houses_and_refusals() {
        let m = Makers::parse(
            "[want]\nb = 9\n[links]\nb = \"https://b.co.jp/{}.pdf x y\"\n[passive]\na = \"www.a.com/x files.a.net\"\n[led]\nb = \"b.co.jp\"\n[same]\nb = \"a\"\n",
            "\"c.com\" = \"c\"\n",
        )
        .unwrap();
        assert_eq!(m.of("https://docs.a.com/1.pdf"), Some("a"));
        assert_eq!(m.of("https://c.com/1.pdf"), Some("c"));
        assert_eq!(m.of("https://nota.com/1.pdf"), None);
        let a = m.all.iter().find(|x| x.slug == "a").unwrap();
        assert!(m.may_ask(a, "https://www.b.co.jp/"));
        assert!(m.may_ask(a, "https://d1.cloudfront.net/x.pdf"));
        assert!(!m.may_ask(a, "https://www.mouser.com/x.pdf"));
        assert_eq!(m.all.iter().find(|x| x.slug == "b").unwrap().want, 9);
        assert_eq!(
            m.all.iter().find(|x| x.slug == "b").unwrap().links,
            ["https://b.co.jp/x.pdf", "https://b.co.jp/y.pdf"]
        );
        assert_eq!(place("https://www.b.co.jp/x"), "b.co.jp");
        assert_eq!(place("https://docs.b.co.jp/x"), "docs.b.co.jp");
    }
}
