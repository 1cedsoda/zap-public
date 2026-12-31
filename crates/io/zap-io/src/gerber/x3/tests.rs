use crate::gerber::bom::{BomSupplier, BomSupply, Chosen, PartName};
use crate::gerber::tests::{board, design, footprints};
use crate::gerber::{FabInput, Options, export};

/// Everything is bought as one part, whose number has a character that Gerber keeps for itself.
#[derive(Debug)]
struct Shop;

impl BomSupplier for Shop {
    fn supply(&self, _: &[String]) -> Option<BomSupply> {
        Some(BomSupply {
            manufacturer: "Maker".to_owned(),
            mpn: "R*1,0".to_owned(),
            distributor: "LCSC".to_owned(),
            sku: "C1".to_owned(),
            ordered: 10,
            currency: "USD".to_owned(),
            unit_price: None,
            extended_price: None,
            alternates: Vec::new(),
        })
    }

    fn chosen(&self, _: &str) -> Option<Chosen> {
        Some(Chosen {
            part: PartName {
                manufacturer: "Maker".to_owned(),
                mpn: "R*1,0".to_owned(),
            },
            named: None,
            source: String::new(),
        })
    }
}

fn files() -> Vec<(String, String)> {
    let (d, b, f) = (design(), board(), footprints());
    let input = FabInput {
        supply: Some(&Shop),
        ..FabInput::new("demo", &d, &b, &f)
    };
    let fab = export(&input, &Options::default());
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    fab.files.into_iter().map(|f| (f.name, text(f.bytes))).collect()
}

#[test]
fn each_side_with_parts_has_its_component_layer() {
    let files = files();
    let of = |name: &str| {
        files
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, text)| text.as_str())
    };
    let top = of("demo-pnp_top.gbr").unwrap();
    assert!(top.contains("%TF.FileFunction,Component,L1,Top*%"), "{top}");
    let bottom = of("demo-pnp_bottom.gbr").unwrap();
    assert!(bottom.contains("%TF.FileFunction,Component,L2,Bot*%"), "{bottom}");
    assert!(!top.contains("%TO.C,r2*%") && bottom.contains("%TO.C,r2*%"));
    // One flash with what is known of the part, then its outline, then its pins.
    let r2 = [
        "D10*",
        "%TO.C,r2*%",
        "%TO.CRot,225*%",
        "%TO.CMfr,Maker*%",
        "%TO.CMPN,R\\u002A1\\u002C0*%",
        "%TO.CVal,10k*%",
        "%TO.CMnt,SMD*%",
        "%TO.CFtp,R_0402*%",
    ];
    assert!(bottom.contains(&r2.join("\n")), "{bottom}");
    assert!(
        bottom.contains("%TO.CSup,LCSC,C1*%\nX15000000Y10000000D03*\n%TD.CRot*%"),
        "{bottom}"
    );
    assert_eq!(top.matches("%TO.P,").count(), 4, "{top}");
    assert!(top.contains("D12*\n%TO.P,r1,1,a*%\n%TO.N,sig*%\n"), "{top}");
    assert!(top.contains("D13*\n%TO.P,j1,2,p2*%\n%TO.N,j1.p2*%\n"), "{top}");
    assert!(top.contains("%TO.CMnt,TH*%"), "{top}");
    let job = of("demo-job.gbrjob").unwrap();
    assert!(job.contains("\"FileFunction\": \"Component,L2,Bot\""), "{job}");
    assert!(!crate::gerber::is_board_file("demo-pnp_top.gbr"));
}
