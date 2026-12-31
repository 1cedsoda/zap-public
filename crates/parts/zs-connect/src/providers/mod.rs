pub mod digikey;
pub mod distributor;
pub mod ecb;
pub mod element14;
pub mod fake;
pub mod jlcparts;
pub mod jlcpcb;
pub mod kicad;
pub mod librepcb;
pub mod mouser;

use zs_model::{Licence, LicenceClass, Obligation, TermsRecord};

/// Distributor data under an API agreement: for the holder of the key only, shown live and dropped. With
/// a public scope every exit refuses it, which is what the agreements ask for.
fn live_only(attribution: &str, home: &str) -> Licence {
    Licence {
        spdx: None,
        class: LicenceClass::UserImportOnly,
        obligations: vec![
            Obligation::NoStore,
            Obligation::NoBulkExport,
            Obligation::Attribute {
                text: attribution.into(),
            },
            Obligation::LinkBack { url: home.into() },
        ],
    }
}
/// Terms records as checked. `verified` only where the licence text itself was read; the JLCPCB/LCSC terms are recorded as restrictive until a person reads them.
pub fn terms(id: &str) -> TermsRecord {
    let (url, licence, verified, note) = match id {
        "jlcpcb" => (
            "https://jlcpcb.com/help/article/terms-conditions",
            Licence {
                spdx: None,
                class: LicenceClass::NoRedistribution,
                obligations: vec![
                    Obligation::NoBulkExport,
                    Obligation::LinkBack {
                        url: "https://jlcpcb.com/parts".into(),
                    },
                ],
            },
            true,
            "Terms & Conditions VI read 2026-12-26: content only for personal, informational and \
               non-commercial purposes; no copying, distribution, display or derivative works. robots.txt \
               excludes /api, which the shop search uses. Paused since 2026-12-28; what was collected before \
               stays local until the Components API or JLCPCB's answer settles it.",
        ),
        "kicad" => (
            "https://gitlab.com/kicad/libraries/kicad-symbols/-/blob/master/LICENSE.md",
            Licence {
                spdx: Some("CC-BY-SA-4.0".into()),
                class: LicenceClass::ShareAlike,
                obligations: vec![
                    Obligation::ShareAlike {
                        spdx: "CC-BY-SA-4.0".into(),
                    },
                    Obligation::Attribute {
                        text: "KiCad Libraries, CC-BY-SA 4.0 with the design exception".into(),
                    },
                ],
            },
            true,
            "LICENSE.md read 2026-12-25: CC-BY-SA 4.0; designs using the data are exempt; redistributed \
             collections must stay CC-BY-SA with attribution.",
        ),
        "librepcb" => (
            "https://github.com/LibrePCB-Libraries/LibrePCB_Base.lplib/blob/master/LICENSE.txt",
            Licence {
                spdx: Some("CC0-1.0".into()),
                class: LicenceClass::Open,
                obligations: vec![],
            },
            true,
            "LICENSE.txt read 2026-12-25: CC0 1.0 Universal.",
        ),
        "jlcparts" => (
            "https://github.com/yaqwsx/jlcparts",
            Licence {
                spdx: None,
                class: LicenceClass::NoRedistribution,
                obligations: vec![Obligation::NoBulkExport],
            },
            false,
            "A mirror of JLCPCB data; the data keeps JLCPCB's terms whatever the tool's licence.",
        ),
        "digikey" => (
            "https://developer.digikey.com/api-user-agreement",
            live_only("Data from DigiKey", "https://www.digikey.com/"),
            true,
            "API User Agreement read 2026-12-26. Display on the user's own approved site or internal \
             application, attributed; no bulk download, no database built from it, no disclosure to third \
             parties, no page whose main purpose is not selling DigiKey products (5.2). Next to other \
             sources only if marked as DigiKey's (5.1b). A public comparison page needs DigiKey's written \
             approval. It does not name caching; not storing is our reading of 5.1(e).",
        ),
        "mouser" => (
            "https://www.mouser.com/en/apiterms/",
            live_only("Data from Mouser Electronics", "https://www.mouser.com/"),
            false,
            "Excerpts seen through a search index 2026-12-26; the page refuses automated fetching, so a \
             person must read it in full. Seen: no caching, recording or storing, no bulk download, display \
             only in the applicant's own application.",
        ),
        "element14" => (
            "https://partner.element14.com/terms",
            live_only("Data from Farnell / element14", "https://www.farnell.com/"),
            true,
            "API Terms of Use (July 2019) read 2026-12-26. No caching, recording, pre-fetching or storing \
             (4A), no database (4B); display only in the enrolled application, attributed (5); next to \
             other sources only if distinguished (1). An application whose main purpose is not selling \
             Farnell products is unsuitable (2a).",
        ),
        "ecb" => (
            "https://www.ecb.europa.eu/services/using-our-site/disclaimer/html/index.en.html",
            Licence {
                spdx: None,
                class: LicenceClass::Attribution,
                obligations: vec![Obligation::Attribute {
                    text: "Exchange rates: European Central Bank reference rates; conversions are ours"
                        .into(),
                }],
            },
            true,
            "Read 2026-12-26: free use with the ECB named as source; changes must be stated.",
        ),
        "zapsourcing" => (
            "https://github.com/1cedsoda/zap",
            Licence {
                spdx: None,
                class: LicenceClass::Open,
                obligations: vec![],
            },
            true,
            "Our own generators and rules.",
        ),
        "manufacturer" => (
            "",
            Licence {
                spdx: None,
                class: LicenceClass::NoRedistribution,
                obligations: vec![Obligation::NoBulkExport],
            },
            false,
            "Datasheets: shown and linked, facts extracted; the PDF itself is not redistributed.",
        ),
        "upload" => (
            "",
            Licence {
                spdx: None,
                class: LicenceClass::UserImportOnly,
                obligations: vec![],
            },
            true,
            "Files a user uploads: used for that user alone and passed on to nobody.",
        ),
        "review" => (
            "",
            Licence {
                spdx: None,
                class: LicenceClass::Open,
                obligations: vec![],
            },
            true,
            "Reviewer decisions are our own statements.",
        ),
        _ => (
            "",
            Licence {
                spdx: None,
                class: LicenceClass::Unknown,
                obligations: vec![],
            },
            false,
            "No terms recorded.",
        ),
    };
    TermsRecord {
        id: id.to_owned(),
        connection: id.to_owned(),
        version: 1,
        url: url.to_owned(),
        fetched: None,
        text_hash: None,
        licence,
        verified,
        note: note.to_owned(),
    }
}
