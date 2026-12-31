use zap_base::num::{Nm, Point2};

use super::*;
use crate::gerber::model::{Hole, ObjectAttrs};

fn hole(x: i64, d: i64, end: Option<Point2>) -> Hole {
    Hole {
        at: Point2::new(Nm(x), Nm(0)),
        end,
        diameter: Nm(d),
        function: DrillFunction::ComponentDrill,
        protection: None,
        attrs: ObjectAttrs::default(),
    }
}

#[test]
fn tools_by_size_and_slots_routed() {
    let set = DrillSet {
        plated: false,
        process: Default::default(),
        from: 1,
        to: 2,
        copper_count: 2,
        holes: vec![
            hole(1_000_000, 1_000_000, None),
            hole(0, 650_000, Some(Point2::new(Nm(0), Nm(500_000)))),
            hole(2_000_000, 1_000_000, None),
        ],
    };
    let text = write(&set, &crate::gerber::Software::default());
    assert!(text.starts_with("M48\n"));
    assert!(text.contains("; #@! TF.FileFunction,NonPlated,1,2,NPTH\n"));
    assert!(text.contains("T1C0.65\n"));
    assert!(text.contains("T2C1.0\n"));
    assert!(
        text.contains("T1\nG00X0.0Y0.0\nM15\nG01X0.0Y0.5\nM16\nG05\nT2\nX1.0Y0.0\nX2.0Y0.0\nM30\n"),
        "{text}"
    );
    assert_eq!(set.file_suffix(), "NPTH");
}

#[test]
fn layer_pairs_name_blind_and_buried_sets() {
    let set = |from, to| DrillSet {
        plated: true,
        process: Default::default(),
        from,
        to,
        copper_count: 4,
        holes: Vec::new(),
    };
    assert_eq!(set(1, 4).file_function(), "Plated,1,4,PTH");
    assert_eq!(set(1, 2).file_function(), "Plated,1,2,Blind");
    assert_eq!(set(2, 3).file_function(), "Plated,2,3,Buried");
    assert_eq!(set(2, 3).file_suffix(), "PTH-2-3");
}
