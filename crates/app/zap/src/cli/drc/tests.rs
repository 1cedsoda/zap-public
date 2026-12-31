use zap_geom::layers::fab::PROFILES;

/// The `let <name> = FabProfile { .. }` block of `std/fab.zap`, as (field, value) pairs.
fn std_profile(text: &str, name: &str) -> Vec<(String, String)> {
    let start = text
        .find(&format!("let {name} = FabProfile {{"))
        .unwrap_or_else(|| panic!("std::fab has no `{name}`"));
    let body = &text[start..];
    let end = body.find("\n}").expect("end of the block");
    body[..end]
        .lines()
        .skip(1)
        .filter_map(|line| line.trim().trim_end_matches(',').split_once(": "))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

#[test]
fn std_fab_mirrors_the_compilers_profiles() {
    let text = include_str!("../../../../../../spec/std/fab.zap");
    for p in PROFILES {
        let mut fields = std_profile(text, &p.name);
        let maker = fields
            .iter()
            .find(|(name, _)| name == "maker")
            .map(|(_, v)| v.clone());
        let named = p
            .maker
            .as_deref()
            .map(|m| [m.to_owned(), format!("Custom(name: \"{m}\")")]);
        assert!(
            maker.zip(named).is_some_and(|(m, named)| named.contains(&m)),
            "{}",
            p.name
        );
        fields.retain(|(name, _)| !["process", "maker"].contains(&name.as_str()));
        let expected = [
            ("copper_layers", p.copper_layers.to_string()),
            ("board_thickness", zap_rules::drc::mm(p.board_thickness)),
            ("min_track", zap_rules::drc::mm(p.min_track)),
            ("min_clearance", zap_rules::drc::mm(p.min_clearance)),
            ("min_drill", zap_rules::drc::mm(p.min_drill)),
            ("min_annular_ring", zap_rules::drc::mm(p.min_annular_ring)),
            ("min_via_drill", zap_rules::drc::mm(p.min_via_drill)),
            ("min_via_annular_ring", zap_rules::drc::mm(p.min_via_annular_ring)),
            ("min_hole_to_hole", zap_rules::drc::mm(p.min_hole_to_hole)),
            ("min_via_hole_to_hole", zap_rules::drc::mm(p.min_via_hole_to_hole)),
            ("min_hole_to_copper", zap_rules::drc::mm(p.min_hole_to_copper)),
            ("min_edge_clearance", zap_rules::drc::mm(p.min_edge_clearance)),
            ("mask_expansion", zap_rules::drc::mm(p.mask_expansion)),
            ("min_mask_sliver", zap_rules::drc::mm(p.min_mask_sliver)),
            ("min_silk_width", zap_rules::drc::mm(p.min_silk_width)),
            ("min_silk_to_pad", zap_rules::drc::mm(p.min_silk_to_pad)),
            ("min_silk_gap", zap_rules::drc::mm(p.min_silk_gap)),
            ("track", zap_rules::drc::mm(p.track)),
            ("clearance", zap_rules::drc::mm(p.clearance)),
            ("via_drill", zap_rules::drc::mm(p.via_drill)),
            ("via_diameter", zap_rules::drc::mm(p.via_diameter)),
        ];
        let expected: Vec<(String, String)> = expected.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        assert_eq!(fields, expected, "{}", p.name);
    }
}
