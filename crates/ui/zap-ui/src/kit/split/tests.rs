use super::model::{Pane, SavedPane, SplitSizes};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn sizes(split: &SplitSizes) -> Vec<i32> {
    split.sizes().iter().map(|s| s.round() as i32).collect()
}

#[test]
fn drag_moves_space_between_neighbours() {
    let mut s = SplitSizes::new(vec![Pane::new(200.0), Pane::new(600.0), Pane::new(200.0)]);
    assert!(close(s.drag(0, 50.0), 50.0));
    assert_eq!(sizes(&s), vec![250, 550, 200]);
    assert!(close(s.drag(1, -100.0), -100.0));
    assert_eq!(sizes(&s), vec![250, 450, 300]);
    assert!(close(s.total(), 1000.0));
}

#[test]
fn drag_respects_min_and_max() {
    let mut s = SplitSizes::new(vec![
        Pane::new(200.0).min(100.0).max(300.0),
        Pane::new(300.0).min(250.0),
    ]);
    assert!(
        close(s.drag(0, 500.0), 50.0),
        "the right pane stops at its minimum"
    );
    assert_eq!(sizes(&s), vec![250, 250]);
    assert!(
        close(s.drag(0, -500.0), -150.0),
        "the left pane stops at its minimum"
    );
    assert_eq!(sizes(&s), vec![100, 400]);
    let mut s = SplitSizes::new(vec![Pane::new(200.0).max(220.0), Pane::new(300.0)]);
    assert!(
        close(s.drag(0, 100.0), 20.0),
        "the left pane stops at its maximum"
    );
}

#[test]
fn dragging_a_collapsible_pane_shut_and_open_again() {
    let mut s = SplitSizes::new(vec![Pane::new(200.0).min(120.0).collapsible(), Pane::new(600.0)]);
    s.drag(0, -100.0);
    assert_eq!(sizes(&s), vec![120, 680], "stops at the minimum first");
    s.drag(0, -70.0);
    assert!(s.panes()[0].collapsed, "below half the minimum it collapses");
    assert_eq!(sizes(&s), vec![0, 800]);
    assert!(close(s.drag(0, 30.0), 0.0), "a small drag does not reopen it");
    s.drag(0, 70.0);
    assert!(!s.panes()[0].collapsed);
    assert_eq!(sizes(&s), vec![120, 680]);
}

#[test]
fn toggle_collapsed_restores_the_previous_size() {
    let mut s = SplitSizes::new(vec![
        Pane::new(240.0).min(100.0).collapsible(),
        Pane::new(760.0),
        Pane::new(200.0),
    ]);
    assert!(s.toggle_collapsed(0));
    assert_eq!(sizes(&s), vec![0, 1000, 200]);
    assert!(s.toggle_collapsed(0));
    assert_eq!(sizes(&s), vec![240, 760, 200]);
    assert!(!s.toggle_collapsed(1), "not collapsible");
    assert!(!s.toggle_collapsed(7));
}

#[test]
fn the_last_pane_collapses_into_the_previous_one() {
    let mut s = SplitSizes::new(vec![Pane::new(700.0), Pane::new(300.0).min(80.0).collapsible()]);
    assert!(s.toggle_collapsed(1));
    assert_eq!(sizes(&s), vec![1000, 0]);
    assert!(s.toggle_collapsed(1));
    assert_eq!(sizes(&s), vec![700, 300]);
}

#[test]
fn fit_shares_the_difference_within_limits() {
    let mut s = SplitSizes::new(vec![
        Pane::new(200.0).max(250.0),
        Pane::new(600.0),
        Pane::new(200.0).min(150.0),
    ]);
    s.fit(1300.0);
    assert!(close(s.total(), 1300.0));
    assert_eq!(sizes(&s), vec![250, 725, 325]);
    s.fit(600.0);
    assert!(close(s.total(), 600.0));
    assert!(s.panes()[2].size >= 150.0);
    let mut tight = SplitSizes::new(vec![Pane::new(100.0).min(100.0), Pane::new(100.0).min(100.0)]);
    tight.fit(50.0);
    assert_eq!(sizes(&tight), vec![100, 100], "limits win over the total");
}

#[test]
fn collapsed_panes_do_not_take_part_in_fit() {
    let mut s = SplitSizes::new(vec![
        Pane::new(200.0).collapsible().collapsed(true),
        Pane::new(500.0),
    ]);
    s.fit(800.0);
    assert_eq!(sizes(&s), vec![0, 800]);
    assert!(close(s.panes()[0].size, 200.0), "the size to restore is kept");
}

#[test]
fn fixed_panes_keep_their_size_until_the_others_cannot_give() {
    let mut s = SplitSizes::new(vec![
        Pane::new(240.0).min(160.0).fixed(),
        Pane::new(700.0).min(240.0),
        Pane::new(280.0).min(180.0).fixed(),
    ]);
    s.fit(1900.0);
    assert_eq!(sizes(&s), vec![240, 1380, 280]);
    s.fit(800.0);
    assert_eq!(sizes(&s), vec![240, 280, 280]);
    s.fit(700.0);
    assert_eq!(sizes(&s), vec![210, 240, 250], "the centre is at its minimum");
}

#[test]
fn saved_sizes_come_back_within_the_limits() {
    let fresh = || {
        SplitSizes::new(vec![
            Pane::new(200.0).min(100.0).max(300.0).collapsible(),
            Pane::new(600.0).min(200.0),
        ])
    };
    let mut s = fresh();
    s.drag(0, 50.0);
    s.toggle_collapsed(0);
    let saved = s.saved();
    let mut back = fresh();
    assert!(back.restore(&saved));
    assert_eq!(back, s);
    // Out of the limits: clamped; a pane that cannot collapse does not.
    let mut back = fresh();
    let odd = [
        SavedPane {
            size: 900.0,
            collapsed: false,
        },
        SavedPane {
            size: 10.0,
            collapsed: true,
        },
    ];
    assert!(back.restore(&odd));
    assert_eq!(sizes(&back), vec![300, 200]);
    // Another layout's sizes, or garbage: nothing changes.
    let mut back = fresh();
    assert!(!back.restore(&saved[..1]));
    assert!(!back.restore(
        &[SavedPane {
            size: f32::NAN,
            collapsed: false
        }; 2]
    ));
    assert_eq!(back, fresh());
}
