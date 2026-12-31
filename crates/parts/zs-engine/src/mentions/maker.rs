//! Whose part a KiCad symbol draws. The library has no field for it; its datasheet link, the name of its
//! library and its description tell.

use crate::util::text;
use zs_derive::Reader;
use zs_identity::manufacturer_slug;
use zs_model::Id;

/// A maker, the words that stand for it in a host name or a library name, and its name in running text.
/// `power`, `analog` and `diodes` are ordinary words there, so those need the full name.
const MAKERS: &[(&str, &[&str], &[&str])] = &[
    (
        "advanced-monolithic-systems",
        &["advanced-monolithic"],
        &["advanced monolithic systems"],
    ),
    ("allegro", &["allegromicro"], &["allegro microsystems"]),
    (
        "analog-devices",
        &["analog", "analogdevices", "maximintegrated", "maxim-ic"],
        &["analog devices", "maxim integrated", "linear technology"],
    ),
    ("bosch", &["bosch-sensortec"], &["bosch sensortec"]),
    ("bourns", &["bourns"], &["bourns"]),
    ("broadcom", &["broadcom", "avagotech"], &["broadcom"]),
    ("cypress", &["cypress"], &["cypress semiconductor"]),
    ("diodes", &["diodes"], &["diodes incorporated", "diodes inc"]),
    ("diotec", &["diotec"], &["diotec"]),
    ("espressif", &["espressif"], &["espressif"]),
    ("ftdi", &["ftdichip"], &["ftdi"]),
    (
        "infineon",
        &["infineon", "irf"],
        &["infineon", "international rectifier"],
    ),
    ("kemet", &["kemet"], &["kemet"]),
    ("littelfuse", &["littelfuse"], &["littelfuse"]),
    ("macronix", &["macronix"], &["macronix"]),
    ("microchip", &["microchip", "atmel"], &["microchip", "atmel"]),
    ("micro-commercial", &["mccsemi"], &["micro commercial"]),
    (
        "monolithic-power-systems",
        &["monolithicpower"],
        &["monolithic power systems"],
    ),
    ("murata", &["murata"], &["murata"]),
    ("nexperia", &["nexperia"], &["nexperia"]),
    ("nordic", &["nordicsemi", "nordic"], &["nordic semiconductor"]),
    ("nxp", &["nxp"], &["nxp"]),
    (
        "onsemi",
        &["onsemi", "fairchildsemi"],
        &["onsemi", "on semiconductor", "fairchild"],
    ),
    ("panasonic", &["panasonic"], &["panasonic"]),
    (
        "power-integrations",
        &["powerint", "power"],
        &["power integrations"],
    ),
    ("puya", &["puya", "puyasemi"], &["puya"]),
    ("raspberry-pi", &["raspberrypi"], &["raspberry pi"]),
    (
        "renesas",
        &["renesas", "intersil", "idt"],
        &["renesas", "intersil"],
    ),
    ("richtek", &["richtek"], &["richtek"]),
    ("rohm", &["rohm"], &["rohm"]),
    (
        "silicon-labs",
        &["silabs", "siliconlabs"],
        &["silicon labs", "silicon laboratories"],
    ),
    ("skyworks", &["skyworksinc"], &["skyworks"]),
    ("st", &["st"], &["stmicroelectronics"]),
    ("te", &["te"], &["te connectivity"]),
    ("ti", &["ti", "texas"], &["texas instruments"]),
    ("torex", &["torexsemi", "torex"], &["torex"]),
    ("toshiba", &["toshiba"], &["toshiba"]),
    ("vishay", &["vishay"], &["vishay"]),
    ("wch", &["wch", "wch-ic"], &["qinheng"]),
    ("winbond", &["winbond"], &["winbond"]),
    ("wolfspeed", &["wolfspeed"], &["wolfspeed", "cree"]),
    ("xilinx", &["xilinx"], &["xilinx"]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Maker {
    Same,
    Other,
    Unknown,
}

fn by_word(word: &str) -> Option<&'static str> {
    let of = |(slug, words, _): &(&'static str, &[&str], _)| words.contains(&word).then_some(*slug);
    MAKERS.iter().find_map(of)
}

/// `MCU_ST_STM32F1`. Only the libraries of processors and logic are sorted by maker; in the others the
/// second word is a function, as in `Regulator_Linear`.
fn by_library(library: &str) -> Option<&'static str> {
    let library = library.to_lowercase();
    let (kind, rest) = library.split_once('_')?;
    ["mcu", "cpu", "dsp", "fpga", "cpld"]
        .contains(&kind)
        .then(|| rest.split('_').find_map(by_word))?
}

fn by_name(text: &str) -> Option<&'static str> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let text = format!(" {} ", words.join(" "));
    MAKERS
        .iter()
        .find(|(_, _, names)| names.iter().any(|n| text.contains(&format!(" {n} "))))
        .map(|(slug, _, _)| *slug)
}

/// Distributors name one maker as `Torex Semicon` and as `Torex`.
fn is_same(a: &str, b: &str) -> bool {
    let begins = |long: &str, short: &str| {
        long.strip_prefix(short)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    };
    begins(a, b) || begins(b, a)
}

fn compare(url: &str, library: &str, description: &str, manufacturer: &str) -> Maker {
    let wanted = manufacturer_slug(manufacturer);
    let (host, path) = url
        .split_once("//")
        .map_or(("", ""), |(_, rest)| rest.split_once('/').unwrap_or((rest, "")));
    let host = host.to_lowercase();
    // From the right: `power.murata.com` is Murata's.
    let labels: Vec<&str> = host.split('.').rev().skip(1).collect();
    let stated = labels
        .iter()
        .find_map(|label| by_word(label))
        .or_else(|| by_library(library))
        .or_else(|| by_name(path))
        .or_else(|| by_name(description));
    match stated {
        Some(slug) if is_same(slug, &wanted) => Maker::Same,
        Some(_) => Maker::Other,
        // A maker that is not in the table still has its name in its own host.
        None if labels.iter().any(|l| l.len() > 3 && is_same(l, &wanted)) => Maker::Same,
        None => Maker::Unknown,
    }
}

/// Whether the symbol is one of a part of this manufacturer.
pub(super) fn of_symbol(p: &Reader, symbol: &Id, manufacturer: &str) -> Maker {
    let said = |property: &str| text(p, symbol, property).unwrap_or_default();
    compare(
        &said("datasheet_url"),
        &said("library"),
        &said("description"),
        manufacturer,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_link_the_library_or_the_text_names_the_maker() {
        let ams = "http://www.advanced-monolithic.com/pdf/ds1117.pdf";
        let lcsc = "https://datasheet.lcsc.com/lcsc/2005251035_Diodes-Incorporated-AP2112K_C51118.pdf";
        for (url, library, description, maker, expected) in [
            (
                ams,
                "Regulator_Linear",
                "",
                "Advanced Monolithic Systems",
                Maker::Same,
            ),
            (
                ams,
                "Regulator_Linear",
                "",
                "UMW(Youtai Semiconductor Co., Ltd.)",
                Maker::Other,
            ),
            (
                "https://www.st.com/resource/en/datasheet/usblc6-2.pdf",
                "Power_Protection",
                "",
                "STMicroelectronics",
                Maker::Same,
            ),
            (
                "https://www.ti.com.cn/x.pdf",
                "",
                "",
                "Texas Instruments",
                Maker::Same,
            ),
            (
                "https://power.murata.com/x.pdf",
                "",
                "",
                "Murata Electronics",
                Maker::Same,
            ),
            (
                "https://www.torexsemi.com/x.pdf",
                "",
                "",
                "Torex Semicon",
                Maker::Same,
            ),
            ("https://www.semtech.com/x.pdf", "", "", "Semtech", Maker::Same),
            (lcsc, "Regulator_Linear", "", "Diodes Incorporated", Maker::Same),
            (lcsc, "Regulator_Linear", "", "Richtek", Maker::Other),
            ("", "MCU_ST_STM32F1", "", "STMicroelectronics", Maker::Same),
            ("", "Diode", "Switching diode, Nexperia", "Nexperia", Maker::Same),
            (
                "",
                "Diode",
                "Diodes with low power",
                "Diodes Incorporated",
                Maker::Unknown,
            ),
            (
                "https://www.farnell.com/x.pdf",
                "Diode",
                "100V diode",
                "Nexperia",
                Maker::Unknown,
            ),
        ] {
            let got = compare(url, library, description, maker);
            assert_eq!(got, expected, "{url} {library} {description} for {maker}");
        }
    }
}
