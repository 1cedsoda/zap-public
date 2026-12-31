//! Invented makers, part numbers and prose. Nothing here is taken from a datasheet.

use crate::rng::Rng;
use std::path::Path;

pub struct Maker {
    pub name: &'static str,
    pub short: &'static str,
    /// Letters its part numbers start with.
    pub prefix: &'static str,
    pub site: &'static str,
}

const fn maker(name: &'static str, short: &'static str, prefix: &'static str, site: &'static str) -> Maker {
    Maker {
        name,
        short,
        prefix,
        site,
    }
}

pub const MAKERS: [Maker; 12] = [
    maker("Velmora Semiconductor", "Velmora", "VMQ", "velmora.example"),
    maker("Quorvane Devices", "QUORVANE", "QVX", "quorvane.example"),
    maker("Ostrelund Microsystems", "ostrelund", "OLM", "ostrelund.example"),
    maker("Tarnwick Circuit Works", "TARNWICK", "TWK", "tarnwick.example"),
    maker("Haldrixen Power", "Haldrixen", "HXP", "haldrixen.example"),
    maker("Brennmarck Elektronik", "BRENNMARCK", "BMK", "brennmarck.example"),
    maker("Zephandra Logic", "Zephandra", "ZDQ", "zephandra.example"),
    maker("Ulvenholt Analog", "ulvenholt", "UVH", "ulvenholt.example"),
    maker("Pellucidyne Inc.", "PELLUCIDYNE", "PYD", "pellucidyne.example"),
    maker("Corvastine Semi", "Corvastine", "KVE", "corvastine.example"),
    maker("Mirrowen Components", "MIRROWEN", "MWQ", "mirrowen.example"),
    maker(
        "Drosselhain Module GmbH",
        "Drosselhain",
        "DHQ",
        "drosselhain.example",
    ),
];

pub const MAKERS_ZH: [Maker; 3] = [
    maker("澄垣岫微电子有限公司", "澄垣岫 CYXIU", "QYX", "cyxiu.example"),
    maker("霁砚穹半导体股份公司", "霁砚穹 JYQON", "JYQ", "jyqon.example"),
    maker("沅棠朔电子科技", "沅棠朔 YTSHU", "YTQ", "ytshu.example"),
];

/// `VMQ` and four or five digits that do not end like a famous number, sometimes with a letter.
pub fn part_number(rng: &mut Rng, m: &Maker) -> String {
    let digits = rng.range(3, 4) as u32;
    let lo = 10_i64.pow(digits);
    let n = rng.range(lo + 1, lo * 10 - 1);
    let tail = *rng.pick(&["", "", "A", "Q", "L", "C"]);
    format!("{}{n}{tail}", m.prefix)
}

/// All symbol names of a KiCad checkout, upper case.
pub fn known_numbers(symbols: &Path) -> std::io::Result<Vec<String>> {
    let mut out = Vec::new();
    for lib in std::fs::read_dir(symbols)? {
        let lib = lib?.path();
        if !lib.is_dir() || lib.extension().is_none_or(|e| e != "kicad_symdir") {
            continue;
        }
        for s in std::fs::read_dir(lib)? {
            if let Some(n) = s?.path().file_stem() {
                out.push(n.to_string_lossy().to_uppercase());
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Whether a library holds the number or a part whose number starts with it.
pub fn exists(known: &[String], number: &str) -> bool {
    let n = number.to_uppercase();
    let at = known.partition_point(|k| *k < n);
    known.get(at).is_some_and(|k| k.starts_with(&n))
}

const SUBJECTS: [&str; 8] = [
    "The device",
    "This part",
    "The control loop",
    "The input stage",
    "The internal reference",
    "The protection block",
    "Each channel",
    "The output driver",
];
const VERBS: [&str; 8] = [
    "keeps its accuracy over the full temperature range",
    "recovers by itself once the fault has gone",
    "needs no external compensation network",
    "stays quiet while the host is asleep",
    "tolerates slow ramps at its supply",
    "limits the current before the package heats up",
    "is trimmed at wafer level",
    "settles within a few clock periods",
];
const TAILS: [&str; 8] = [
    ", which leaves more room for the layout",
    " and signals this to the host",
    " without a glitch at the load",
    ", as the curves on the next pages show",
    " even with a long cable at the connector",
    ". A small ceramic capacitor close to the leads is enough",
    ". See the application section for the choice of parts",
    " in both operating modes",
];

pub fn sentence(rng: &mut Rng) -> String {
    format!(
        "{} {}{}.",
        rng.pick(&SUBJECTS),
        rng.pick(&VERBS),
        rng.pick(&TAILS)
    )
}

pub fn paragraph(rng: &mut Rng, sentences: usize) -> String {
    (0..sentences)
        .map(|_| sentence(rng))
        .collect::<Vec<_>>()
        .join(" ")
}

const FEATURES: [&str; 14] = [
    "Wide supply range with undervoltage lockout",
    "Shutdown current below one microampere",
    "Short-circuit and thermal protection",
    "Few external components",
    "Start-up without overshoot",
    "Inputs withstand voltages above the supply",
    "Low electromagnetic emission",
    "Factory-programmed default configuration",
    "Open-drain fault output",
    "Halogen-free moulding compound",
    "Specified up to the full junction temperature",
    "Matched channel delays",
    "Hot-swap capable bus pins",
    "Extended input common-mode range",
];
const FEATURES_DISCRETE: [&str; 6] = [
    "Low thermal resistance to the board",
    "Suited to automatic placement",
    "Halogen-free moulding compound",
    "Lead finish withstands three reflow passes",
    "Fast switching",
    "Tested for every lot",
];
const USES: [&str; 10] = [
    "Building automation nodes",
    "Handheld meters",
    "Battery packs and chargers",
    "Industrial sensor heads",
    "Set-top equipment",
    "Motor and valve control",
    "Lighting ballasts",
    "Audio docks",
    "Point-of-load supplies",
    "Patient monitors",
];
const FEATURES_ZH: [&str; 7] = [
    "宽电源电压范围，内置欠压锁定",
    "关断电流低于一微安",
    "输出短路保护与过温保护",
    "外围元件少，便于布板",
    "上电过程无过冲",
    "无卤封装，符合环保要求",
    "开漏故障指示输出",
];
const USES_ZH: [&str; 5] = [
    "楼宇自动化节点",
    "手持式仪表",
    "电池充电设备",
    "工业传感器",
    "电机与阀门控制",
];

fn some(rng: &mut Rng, of: &[&str], n: usize) -> Vec<String> {
    let mut v: Vec<&str> = of.to_vec();
    rng.shuffle(&mut v);
    v.into_iter().take(n).map(str::to_owned).collect()
}

pub fn features(rng: &mut Rng, zh: bool, n: usize) -> Vec<String> {
    some(rng, if zh { &FEATURES_ZH } else { &FEATURES }, n)
}

pub fn discrete_features(rng: &mut Rng, zh: bool, n: usize) -> Vec<String> {
    let zh_list = [
        "体积小，适合自动贴装",
        "无卤封装，符合环保要求",
        "开关速度快",
        "热阻低",
    ];
    some(rng, if zh { &zh_list } else { &FEATURES_DISCRETE }, n)
}

pub fn uses(rng: &mut Rng, zh: bool, n: usize) -> Vec<String> {
    some(rng, if zh { &USES_ZH } else { &USES }, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_exists_with_its_longer_variants() {
        let known = vec!["LM317_TO-220".to_owned(), "VMQ1234A".to_owned()];
        assert!(exists(&known, "vmq1234"));
        assert!(!exists(&known, "VMQ1235"));
    }
}
