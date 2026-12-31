/// Bumped when a rule below changes; keys written under an older version are re-normalized on sync.
/// 2: pitch and lead span in package keys where they differ from the family's plain name.
/// 3: TSSOP with a 3 mm body carries its 4.9 mm lead span.
/// 4: packages are outlines (`outline:…`), names lead to them.
pub const NORMALIZE_VERSION: u32 = 4;

/// Manufacturer names to one slug. Aliases are explicit: two makers are never joined by fuzzy text.
const ALIASES: &[(&str, &[&str])] = &[
    ("diodes", &["diodes incorporated", "diodes inc", "diodes"]),
    (
        "ti",
        &["texas instruments", "ti", "texas instruments incorporated"],
    ),
    ("st", &["stmicroelectronics", "st microelectronics", "st"]),
    ("onsemi", &["onsemi", "on semiconductor", "on semi", "on"]),
    ("nxp", &["nxp", "nxp semiconductors", "nxp usa inc"]),
    (
        "microchip",
        &["microchip", "microchip technology", "microchip tech", "atmel"],
    ),
    (
        "analog-devices",
        &[
            "analog devices",
            "adi",
            "linear technology",
            "maxim integrated",
            "analog devices inc",
        ],
    ),
    (
        "espressif",
        &["espressif", "espressif systems", "espressif systems (shanghai)"],
    ),
    (
        "wch",
        &[
            "wch",
            "wch jiangsu qin heng",
            "nanjing qinheng microelectronics",
            "qinheng",
        ],
    ),
    ("yageo", &["yageo"]),
    (
        "uniroyal",
        &["uni-royal", "uniroyal", "uniroyal elec", "uni royal"],
    ),
    (
        "samsung-em",
        &[
            "samsung",
            "samsung electro-mechanics",
            "samsung electro mechanics",
        ],
    ),
    (
        "murata",
        &["murata", "murata electronics", "murata manufacturing"],
    ),
    ("fh", &["fh", "guangdong fenghua advanced tech", "fenghua"]),
    ("tech-public", &["tech public", "techpublic"]),
    (
        "vishay",
        &[
            "vishay",
            "vishay intertech",
            "vishay siliconix",
            "vishay semiconductors",
        ],
    ),
    ("nexperia", &["nexperia", "nexperia usa inc"]),
    ("rohm", &["rohm", "rohm semiconductor"]),
    ("toshiba", &["toshiba"]),
    (
        "infineon",
        &["infineon", "infineon technologies", "international rectifier"],
    ),
    ("bosch", &["bosch", "bosch sensortec"]),
    ("silergy", &["silergy", "silergy corp"]),
    ("richtek", &["richtek", "richtek tech"]),
    ("korean-hroparts", &["korean hroparts elec", "hroparts"]),
    ("xkb", &["xkb connection", "xkb connectivity", "xkb"]),
    ("hrs", &["hirose", "hrs", "hirose electric", "hrs(hirose)"]),
    ("jst", &["jst", "jst sales america", "jst mfg"]),
    ("molex", &["molex"]),
    ("te", &["te connectivity", "te"]),
    ("lrc", &["lrc", "leshan radio"]),
    (
        "mdd",
        &["mdd", "microdiode electronics", "mdd(microdiode electronics)"],
    ),
    (
        "cj",
        &["cj", "jiangsu changjing electronics technology", "changjiang"],
    ),
    ("ldo", &[]),
];

fn clean(name: &str) -> String {
    let lower = name.to_lowercase();
    let mut s: String = lower
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' { c } else { ' ' })
        .collect();
    for suffix in [
        " co ltd",
        " ltd",
        " inc",
        " corp",
        " corporation",
        " co",
        " llc",
        " gmbh",
        " ag",
        " sa",
        " limited",
    ] {
        if let Some(stripped) = s.trim_end().strip_suffix(suffix) {
            s = stripped.to_owned();
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The manufacturer slug: an alias if one is listed, else the cleaned name with dashes.
pub fn manufacturer_slug(name: &str) -> String {
    let c = clean(name);
    // `(Brand)` suffixes like `HRS(Hirose)` are common in Chinese distributor data.
    let paren = name.find('(').map(|i| clean(&name[..i]));
    for (slug, names) in ALIASES {
        if names.iter().any(|n| *n == c || Some(n.to_string()) == paren) {
            return (*slug).to_owned();
        }
    }
    for (slug, names) in ALIASES {
        if names.iter().any(|n| c.starts_with(&format!("{n} "))) {
            return (*slug).to_owned();
        }
    }
    c.replace(' ', "-")
}

/// A manufacturer part number as compared: upper case, no whitespace.
pub fn mpn(raw: &str) -> String {
    raw.split_whitespace().collect::<String>().to_uppercase()
}

/// The MPN without common packaging and reel suffixes. Only for proposing candidates: `AP2112K-3.3TRG1`
/// and `AP2112K-3.3TR` are different orderable numbers of possibly the same part.
pub fn base_mpn(raw: &str) -> String {
    let mut s = mpn(raw);
    for suffix in [
        "/TR", "-TR", "TR", "-T", "#PBF", "-REEL", "-7", "-13", "G1", "TRG1", "TRPBF", "-ND",
    ] {
        if s.len() > suffix.len() + 3
            && let Some(stripped) = s.strip_suffix(suffix)
        {
            s = stripped.to_owned();
        }
    }
    s
}
