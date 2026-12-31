//! Whether a PDF is a datasheet at all: makers publish more certificates and catalogues than sheets.

use super::site::re;
use zs_extract::PageText;

/// More pages are reference manuals or whole catalogues.
pub const MAX_PAGES: usize = 600;

pub fn page_string(t: &PageText, page: usize) -> String {
    t.pages.get(page).map_or(String::new(), |p| {
        p.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

pub fn word_count(t: &PageText) -> usize {
    t.pages.iter().flat_map(|p| &p.lines).map(|l| l.words.len()).sum()
}

/// The first page's largest and topmost words: what the document calls itself.
pub fn title(t: &PageText) -> String {
    let Some(p) = t.pages.first() else {
        return String::new();
    };
    let height = |l: &zs_extract::Line| {
        let mut h: Vec<f32> = l.words.iter().map(|w| w.bbox[3] - w.bbox[1]).collect();
        h.sort_by(f32::total_cmp);
        h.get(h.len() / 2).copied().unwrap_or(0.0)
    };
    let mut big: Vec<(f32, &str)> = p.lines.iter().map(|l| (height(l), l.text.as_str())).collect();
    big.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<&str> = big.iter().take(5).map(|(_, t)| *t).collect();
    out.extend(
        p.lines
            .iter()
            .filter(|l| l.bbox[1] < p.height * 0.2)
            .take(8)
            .map(|l| l.text.as_str()),
    );
    out.join(" | ").chars().take(600).collect()
}

/// What a first page calls itself when it is no sheet. Narrower than the words of a link: a sheet's own head
/// may well say "profile", "company" or "environment".
fn titled_otherwise(head: &str) -> bool {
    re!(concat!(
        r"catalogu?e?\b|katalog|brochure|broschüre|certificat|zertifikat|application ?note|user(?:'s)? ?(?:guide|manual)|instruction manual",
        r"|reference manual|white ?paper|declaration of|konformit|press release|annual report|financial|policy|safety data|product change",
        r"|selection guide|news ?release|terms and conditions|meeting|questionnaire|material composition|composition declaration|test report",
        r"|\bpcn\b|discontinu(?:ation|ance) notice|case study|infographic|product (?:brief|flash|news)|newsletter|(?:mrl|company) news|t[eé]rminos|condiciones|geschäftsbedingungen|user'?s? manual|evaluation (?:kit|board)|dev(?:elopment)?.?kits?\b|training|introduction to|technical note|\babstract\b|success case|part ?list\b|change notice|naming convention|name specification|\bnews ?\d|programmer board|decade (?:box|resist|capaci)|announce|naming rules|soldering conditions|precautions|注意事項|包装",
        r"|株主|期\s*報|pamphlet|白皮书|证书|目录|应用笔记|选型指南|检测报告|カタログ|アプリケーションノート|決算|お知らせ|証明書|取扱説明書|議事|財務|股東"
    ))
    .is_match(head)
}
/// Numbers with a unit or a decimal place on the first pages: a sheet is full of them, a letter to
/// shareholders, a change notice or terms of sale are not.
fn measured(t: &PageText) -> usize {
    (0..t.pages.len().min(6))
        .map(|p| {
            re!(r"\d ?(?:[µμumkMnpG]?(?:V|VAC|VDC|A|W|F|H|Hz|Ω|J|N|Pa)\b|mm\b|cm\b|nm\b|ms\b|ns\b|℃|° ?C|Ohm|dB|Kbit|Mbit|bit\b)|\d[.,]\d{1,3}\b")
                .find_iter(&page_string(t, p))
                .count()
        })
        .sum()
}

/// What only papers for shareholders, buyers, the press and conferences say.
fn of_the_company(front: &str) -> bool {
    re!(r"shareholder|\babstract ?[-–—:]|presented at the|originally published in|net sales|revenue|fiscal year|dear customer|issue date.{0,80}pcn|hereby (?:certif|declare)|for immediate release|株主|売上高|营业收入|股东|purchase order|general terms")
        .is_match(front)
}
/// Why a document is not taken, or nothing. `name` is what the link and the file call it, `linked` whether a
/// library names it as a part's datasheet, `drawings` whether the maker's sheets are drawings of a page
/// ([`draws`]).
pub fn reject(t: &PageText, name: &str, linked: bool, drawings: bool) -> Option<&'static str> {
    if t.pages.is_empty() {
        return Some("unreadable PDF");
    }
    if t.pages.len() > MAX_PAGES {
        return Some("more than 600 pages");
    }
    let name = name.to_lowercase();
    let calls_itself = |t: &str| {
        re!(r"data ?-?_?sheet|datenblatt|数据手册|规格书|規格書|データシート|仕様書|承认书|承認書|技術資料|specification")
            .is_match(t)
    };
    let named = calls_itself(&name);
    if !linked
        && re!(r"precaution|tech.?paper|schematic|part.?list|poster|infographic|product.?brief|news|training|conference|comparison|certificat|brochure|catalog|white.?paper|trends|declaration|seminar|appendix|app(?:lication)?.?note|_an_|application.?note|taping|soldering|how.?to|guide|job.?description")
            .is_match(name.rsplit('/').next().unwrap_or(&name))
    {
        return Some("another kind of document");
    }
    let short = drawings && t.pages.len() <= 2;
    if word_count(t) < if short { 10 } else { 25 * t.pages.len().min(10) } {
        // Nothing to read: only its name speaks for a scan.
        return (!linked && !named).then_some("no text and no telling name");
    }
    let head = title(t).to_lowercase();
    let says = calls_itself(&head);
    if !says && !named && !linked && titled_otherwise(&head) {
        return Some("another kind of document");
    }
    let front = page_string(t, 0).to_lowercase();
    if !linked
        && !says
        && (of_the_company(&front) || measured(t) < if short { 3 } else { (4 * t.pages.len() + 1).min(10) })
    {
        return Some("another kind of document");
    }
    let body: String = (0..t.pages.len().min(15))
        .map(|p| page_string(t, p).to_lowercase())
        .collect();
    let signs = [
        re!(r"absolute max|maximum rating|rated (?:voltage|current|power|load)|contact rating|current rating|voltage rating|定格|额定|極限|极限|nennspannung|nennstrom|bemessungs"),
        re!(r"electrical (?:char|spec|data)|electro-optical|电气|电性|電気的|電氣|elektrische|characteristics|kennwerte"),
        re!(r"dimension|outline|drawing|外形|尺寸|寸法|abmessung|unit ?: ?mm|\(mm\)|in mm|scale"),
        re!(r"\bpins?\b|terminal|contacts?\b|引脚|管脚|端子|ピン|接続|anschl|pinout"),
        re!(r"ordering|part ?(?:no|num)|p/n|order (?:code|no)|型号|型號|品番|型番|品名|形名|bestell|artikel|catalog no|model"),
        re!(r"operating temp|temperature range|storage temp|温度|temperatur|℃|°c"),
        re!(r"features|applications?\b|特性|特点|特長|特徴|用途|merkmale|anwendung|description|概要|概述"),
        re!(r"toleran|resistance|capacitance|inductance|frequency|insulation|material|绝缘|阻抗|抵抗|容量|材料|材質|周波数"),
    ]
    .map(|r| r.is_match(&body));

    // A drawing of one page has fewer words than a sheet, but it has these.
    let drawing = t.pages.len() <= 3 && (signs[0] || signs[2]);
    let need = match (says || named || linked, drawing) {
        (true, _) => 2,
        (_, true) if short => 2,
        (_, true) => 3,
        _ => 4,
    };
    let signs = signs.iter().filter(|s| **s).count();
    (signs < need).then_some("not a datasheet by its words")
}

/// Tables of `makers.toml` whose makers describe a part by one drawing: a spacer has no more to say.
pub fn draws(kind: &str) -> bool {
    matches!(kind, "mechanical" | "holder")
}

#[cfg(test)]
pub fn text_of(pages: &[&str]) -> PageText {
    let line = |t: &str, i: usize| {
        let y = 40.0 + i as f32 * 14.0;
        zs_extract::Line {
            text: t.to_owned(),
            bbox: [30.0, y, 500.0, y + 10.0],
            words: t
                .split_whitespace()
                .enumerate()
                .map(|(k, w)| zs_extract::Word {
                    text: w.to_owned(),
                    bbox: [30.0 + k as f32 * 30.0, y, 55.0 + k as f32 * 30.0, y + 10.0],
                })
                .collect(),
        }
    };
    PageText {
        pages: pages
            .iter()
            .enumerate()
            .map(|(n, p)| zs_extract::Page {
                number: n as u32 + 1,
                width: 600.0,
                height: 800.0,
                lines: p.lines().enumerate().map(|(i, l)| line(l, i)).collect(),
            })
            .collect(),
        ocr: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheets_and_other_papers() {
        let sheet = "XR5 power relay\nFeatures and applications of the relay for general use in the home and more\n\
            Contact rating 10 A 250 VAC, coil resistance 70 Ohm at 23 °C and insulation 4 kV between all\nDimensions in mm\nOrdering code XR5-12\nOperating temperature -40 to 85 °C";
        assert_eq!(reject(&text_of(&[sheet]), "xr5.pdf", false, false), None);
        let cert = "Certificate of conformity\nThe model XR5 with contact rating 10 A meets the standard, part no 5, \
            temperature range and dimensions of the features were tested by us in the year of the application date here";
        assert_eq!(
            reject(&text_of(&[cert]), "xr5.pdf", false, true),
            Some("another kind of document")
        );
        assert!(reject(&text_of(&[""]), "scan.pdf", false, true).is_some());
        assert_eq!(reject(&text_of(&[""]), "scan.pdf", true, false), None);
        let drawing = "SPACER M3x10\nMaterial: brass, nickel plated\n10.0 ±0.1  5.5  Ø3.2\nUnless otherwise specified dimensions in mm\nPart no. 1310";
        assert_eq!(reject(&text_of(&[drawing]), "1310.pdf", false, true), None);
        assert!(reject(&text_of(&[drawing]), "1310.pdf", false, false).is_some());
    }
}
