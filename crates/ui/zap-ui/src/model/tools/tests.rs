use std::collections::BTreeSet;

use super::*;
use crate::model::commands::short_title;

fn shown(view: View) -> Vec<CommandId> {
    let bar = toolbar(view).iter().flat_map(|g| g.controls);
    bar.flat_map(|c| c.commands())
        .chain(palette(view).iter().copied())
        .collect()
}

#[test]
fn a_view_offers_only_tools_that_do_something_in_it() {
    for view in View::ALL {
        for command in shown(view) {
            assert!(command.spec().scope.covers(view), "{} in {view:?}", command.id());
        }
    }
}

#[test]
fn every_tool_that_draws_is_in_a_palette() {
    let offered: BTreeSet<CommandId> = View::ALL.into_iter().flat_map(palette).copied().collect();
    for command in CommandId::ALL {
        if mode(command).is_some() {
            assert!(offered.contains(&command), "{}", command.id());
        }
    }
}

#[test]
fn every_button_has_an_icon_and_a_name() {
    for view in View::ALL {
        for group in toolbar(view) {
            for control in group.controls {
                if let Control::Button(command) | Control::Menu(command) = control {
                    assert!(icon(*command).is_some(), "{}", command.id());
                }
            }
        }
        for command in shown(view) {
            assert!(!short_title(command).is_empty(), "{}", command.id());
        }
        for command in palette(view) {
            assert!(icon(*command).is_some(), "{}", command.id());
        }
    }
}

#[test]
fn tools_wait_for_something_to_act_on_and_for_the_writer() {
    let mut state = State {
        writer: true,
        parts: 1,
        ..State::default()
    };
    assert!(enabled(CommandId::RotateParts, &state));
    assert!(!enabled(CommandId::AlignX, &state));
    assert!(!enabled(CommandId::RemoveTracks, &state));
    state.parts = 2;
    assert!(enabled(CommandId::AlignX, &state));
    state.writer = false;
    assert!(!enabled(CommandId::AlignX, &state));
    assert!(!enabled(CommandId::RouteTool, &state));
    // Looking changes nothing.
    assert!(enabled(CommandId::FocusSelection, &state));
    assert!(enabled(CommandId::CopperByNet, &state));
}

#[test]
fn a_device_offers_no_tool_that_needs_the_copper_of_a_board() {
    let state = State {
        writer: true,
        device: true,
        parts: 2,
        nets: 1,
        ..State::default()
    };
    let on: Vec<&str> = palette(View::Board)
        .iter()
        .filter(|c| enabled(**c, &state))
        .map(|c| c.id())
        .collect();
    assert_eq!(on, [CommandId::SelectTool.id(), CommandId::MeasureTool.id()]);
    assert!(!enabled(CommandId::ActiveLayer, &state));
    assert!(!enabled(CommandId::AlignX, &state));
    assert!(enabled(CommandId::Fit, &state));
    assert!(!enabled(CommandId::Explode, &state));
    assert!(enabled(CommandId::Section, &state));

    let snapshot = |role| {
        let mut scene = zap_scene::Scene::default();
        let layer = zap_scene::Layer::new("a", role, zap_base::color::Rgba::BLACK, 0);
        scene.layers.insert(zap_scene::LayerId(1), layer);
        SceneSnapshot::new(zap_protocol::ViewKey::Board, &scene, Vec::new(), Vec::new())
    };
    assert!(is_device(&snapshot(LayerRole::Outline)));
    assert!(!is_device(&snapshot(LayerRole::Copper)));
}

#[test]
fn what_does_not_fit_leaves_room_for_the_menu_that_holds_it() {
    let widths = [50.0, 30.0, 40.0];
    assert_eq!(fitting(&widths, 120.0, 20.0), 3);
    assert_eq!(fitting(&widths, 119.0, 20.0), 2);
    assert_eq!(fitting(&widths, 99.0, 20.0), 1);
    assert_eq!(fitting(&widths, 10.0, 20.0), 0);
    assert_eq!(fitting(&[], 0.0, 20.0), 0);
}

#[test]
fn a_low_canvas_gets_a_wider_palette() {
    assert_eq!(columns(5, 200.0, 30.0), 1);
    assert_eq!(columns(5, 100.0, 30.0), 2);
    assert_eq!(columns(5, 10.0, 30.0), 5);
}
