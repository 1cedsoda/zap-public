use super::*;

fn mm(v: f64) -> Nm {
    Nm((v * 1e6).round() as i64)
}

#[test]
fn the_window_comes_before_the_project_and_the_project_before_the_built_in() {
    let mut grids = Grids::default();
    let sheet = grids.settings(Canvas::Schematic);
    assert_eq!((sheet.step, sheet.snap), (mm(2.54), mm(1.27)));
    let board = grids.settings(Canvas::Board);
    assert_eq!((board.step, board.snap), (mm(0.1), mm(0.1)));

    grids.project.board = GridChoice {
        snap: Some(mm(0.25)),
        unit: Some(LengthUnit::Mil),
        ..GridChoice::default()
    };
    grids.own_mut(Canvas::Board).snap = Some(mm(0.5));
    let board = grids.settings(Canvas::Board);
    assert_eq!(
        (board.step, board.snap, board.unit),
        (mm(0.1), mm(0.5), LengthUnit::Mil)
    );
}

#[test]
fn a_sheet_snaps_to_multiples_of_its_raster_only() {
    let mut grids = Grids::default();
    for (asked, got) in [(0.1, 1.27), (2.0, 2.54), (5.08, 5.08)] {
        grids.own_mut(Canvas::Schematic).snap = Some(mm(asked));
        assert_eq!(grids.settings(Canvas::Schematic).snap, mm(got), "{asked}");
    }
}

#[test]
fn guides_catch_each_axis_for_itself() {
    let view = ViewKey::Board;
    let mut grids = Grids::default();
    grids.guides.insert(
        view.clone(),
        vec![
            Guide {
                axis: GuideAxis::X,
                at: mm(10.0),
                pinned: false,
            },
            Guide {
                axis: GuideAxis::Y,
                at: mm(-3.0),
                pinned: true,
            },
        ],
    );
    let at = |x: f64, y: f64| Point2 { x: mm(x), y: mm(y) };
    assert_eq!(grids.snap(&view, at(10.23, 5.04), mm(0.3)), at(10.0, 5.0));
    assert_eq!(grids.snap(&view, at(10.36, -2.8), mm(0.3)), at(10.4, -3.0));
    assert_eq!(grids.guide_at(&view, at(0.0, -2.9), mm(0.3)), Some(1));
    assert_eq!(grids.guide_at(&view, at(0.0, 0.0), mm(0.3)), None);
    // Another view has its own.
    let sheet = ViewKey::root_sheet();
    assert_eq!(grids.snap(&sheet, at(10.0, 0.0), mm(0.3)), at(10.16, 0.0));
}
