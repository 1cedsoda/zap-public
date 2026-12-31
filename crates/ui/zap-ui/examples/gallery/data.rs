//! Deterministic demo data: a small design's hierarchy, nets, a BOM, findings, commands.

use gpui::SharedString;
use zap_ui::kit::{Cell, Column, Command, IconName, ListItem, SelectOption, TableModel, TreeNode};
use zap_ui::theme::EdaPalette;

fn part(path: &str, name: &str, value: &str) -> TreeNode {
    TreeNode::new(path.to_owned(), name.to_owned())
        .icon(IconName::Cpu)
        .detail(value.to_owned())
}

pub fn hierarchy() -> Vec<TreeNode> {
    vec![
        TreeNode::new("top", "top: Board")
            .icon(IconName::Layers)
            .children([
                TreeNode::new("top/psu", "psu: Buck3V3")
                    .icon(IconName::Folder)
                    .children([
                        part("top/psu/U1", "U1", "TPS62130"),
                        part("top/psu/L1", "L1", "2.2µH"),
                        part("top/psu/C1", "C1", "10µF"),
                        part("top/psu/C2", "C2", "22µF"),
                        part("top/psu/R1", "R1", "100kΩ ± 1%"),
                        part("top/psu/R2", "R2", "31.6kΩ ± 1%"),
                    ]),
                TreeNode::new("top/mcu", "mcu: Rp2040Core")
                    .icon(IconName::Folder)
                    .children([
                        part("top/mcu/U2", "U2", "RP2040"),
                        part("top/mcu/Y1", "Y1", "12MHz"),
                        part("top/mcu/U3", "U3", "W25Q16"),
                        TreeNode::new("top/mcu/decoupling", "decoupling: Caps[6]")
                            .icon(IconName::Folder)
                            .children((1..=6).map(|i| {
                                part(
                                    &format!("top/mcu/decoupling/C{}", 10 + i),
                                    &format!("C{}", 10 + i),
                                    "100nF",
                                )
                            })),
                    ]),
                TreeNode::new("top/usb", "usb: UsbC")
                    .icon(IconName::Folder)
                    .children([
                        part("top/usb/J1", "J1", "USB-C"),
                        part("top/usb/R5", "R5", "5.1kΩ"),
                        part("top/usb/R6", "R6", "5.1kΩ"),
                    ]),
                part("top/J2", "J2", "Header 2x5"),
            ]),
    ]
}

pub fn nets(palette: &EdaPalette) -> Vec<ListItem> {
    let names = [
        "GND",
        "+3V3",
        "+5V",
        "VBUS",
        "USB_DP",
        "USB_DM",
        "QSPI_SCLK",
        "QSPI_SS",
        "SWDIO",
        "SWCLK",
        "XIN",
        "XOUT",
        "RUN",
        "FB",
        "SW",
    ];
    let mut items: Vec<ListItem> = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            ListItem::new(format!("net/{n}"), *n)
                .swatch(palette.net(i))
                .detail(format!("{} pins", 2 + (i * 7) % 23))
        })
        .collect();
    // Many more, to show virtualization.
    items.extend((0..5000).map(|i| {
        ListItem::new(format!("net/GPIO{i}"), format!("GPIO{i}"))
            .swatch(palette.net(i + names.len()))
            .detail("2 pins")
    }));
    items
}

pub fn layers(palette: &EdaPalette) -> Vec<ListItem> {
    let l = palette.layers;
    [
        ("F.Cu", l.copper_top),
        ("In1.Cu", palette.inner_copper(0)),
        ("In2.Cu", palette.inner_copper(1)),
        ("B.Cu", l.copper_bottom),
        ("F.Silkscreen", l.silkscreen_top),
        ("B.Silkscreen", l.silkscreen_bottom),
        ("F.Mask", l.mask_top),
        ("B.Mask", l.mask_bottom),
        ("F.Paste", l.paste),
        ("F.Courtyard", l.courtyard),
        ("F.Fab", l.fabrication),
        ("Edge.Cuts", l.edge_cuts),
    ]
    .iter()
    .map(|(name, colour)| ListItem::new(format!("layer/{name}"), *name).swatch(*colour))
    .collect()
}

/// A bill of materials with `parts` rows.
pub fn bom(parts: usize) -> TableModel {
    let values: [(&str, f64, &str, &str); 8] = [
        ("10kΩ", 1e4, "0402", "Yageo RC0402FR-0710KL"),
        ("100nF", 1e-7, "0402", "Samsung CL05B104KO5NNNC"),
        ("4.7kΩ", 4.7e3, "0402", "Yageo RC0402FR-074K7L"),
        ("22µF", 2.2e-5, "0805", "Murata GRM21BR61A226ME44L"),
        ("2.2µH", 2.2e-6, "2016", "TDK VLS201612CX-2R2M"),
        ("5.1kΩ", 5.1e3, "0402", "Yageo RC0402FR-075K1L"),
        ("1µF", 1e-6, "0402", "Murata GRM155R61A105KE15D"),
        ("27Ω", 27.0, "0402", "Yageo RC0402FR-0727RL"),
    ];
    let rows = (0..parts)
        .map(|i| {
            let (value, number, footprint, mpn) = values[(i * 5 + i / 7) % values.len()];
            let prefix = if value.ends_with('F') {
                "C"
            } else if value.ends_with('H') {
                "L"
            } else {
                "R"
            };
            let qty = 1 + (i * 3) % 7;
            vec![
                Cell::text(format!("{prefix}{}", i + 1)),
                Cell::number(value, number),
                Cell::text(footprint),
                Cell::text(mpn),
                Cell::number(qty.to_string(), qty as f64),
            ]
        })
        .collect();
    TableModel::new(
        vec![
            Column::new("Ref", 70.0),
            Column::new("Value", 90.0).align_end(),
            Column::new("Footprint", 90.0),
            Column::new("MPN", 230.0).min_width(80.0),
            Column::new("Qty", 50.0).align_end(),
        ],
        rows,
    )
}

pub fn findings() -> TableModel {
    let rows = [
        (
            "Error",
            "erc.unconnected_pin",
            "U2.GPIO25 is not connected",
            "top/mcu/U2",
        ),
        (
            "Warning",
            "drc.clearance",
            "Clearance 0.09mm < 0.1mm between +3V3 and SW",
            "top/psu",
        ),
        (
            "Warning",
            "parts.lifecycle",
            "W25Q16 is not recommended for new designs",
            "top/mcu/U3",
        ),
        (
            "Info",
            "bom.alternates",
            "3 alternates found for 100nF 0402",
            "top/mcu/decoupling",
        ),
        ("Hint", "style.net_name", "Net N$12 could be named", "top/usb"),
    ]
    .iter()
    .map(|(sev, code, msg, path)| {
        vec![
            Cell::text(*sev),
            Cell::text(*code),
            Cell::text(*msg),
            Cell::text(*path),
        ]
    })
    .collect();
    TableModel::new(
        vec![
            Column::new("Severity", 80.0),
            Column::new("Code", 150.0),
            Column::new("Message", 340.0),
            Column::new("Where", 160.0),
        ],
        rows,
    )
}

pub fn commands() -> Vec<Command> {
    [
        ("file.open", "File: Open Project…", Some("ctrl-o")),
        ("edit.undo", "Edit: Undo", Some("ctrl-z")),
        ("view.zoom_in", "View: Zoom In", Some("ctrl-=")),
        ("view.zoom_out", "View: Zoom Out", Some("ctrl--")),
        ("view.zoom_fit", "View: Zoom to Fit", Some("ctrl-0")),
        ("view.toggle_left", "View: Toggle Left Dock", Some("ctrl-b")),
        ("view.toggle_right", "View: Toggle Right Dock", Some("ctrl-alt-b")),
        ("view.toggle_theme", "View: Toggle Dark Mode", None),
        ("board.route", "Board: Route Selected Net", Some("x")),
        ("board.drc", "Board: Run Design Rule Check", None),
        ("schematic.add_resistor", "Schematic: Add Resistor", Some("r")),
        ("schematic.add_capacitor", "Schematic: Add Capacitor", Some("c")),
        ("bom.export", "BOM: Export CSV…", None),
        ("help.keys", "Help: Keyboard Shortcuts", Some("ctrl-k ctrl-s")),
    ]
    .iter()
    .map(|(id, title, keys)| {
        let command = Command::new(*id, *title);
        match keys {
            Some(k) => command.keys(*k),
            None => command,
        }
    })
    .collect()
}

pub fn footprints() -> Vec<SelectOption> {
    [
        "0201",
        "0402",
        "0603",
        "0805",
        "1206",
        "SOT-23",
        "SOT-23-5",
        "SOIC-8",
        "QFN-56 7x7",
        "TSSOP-20",
    ]
    .iter()
    .map(|f| SelectOption::from(SharedString::from(*f)))
    .collect()
}

pub fn kinds() -> Vec<SelectOption> {
    vec![
        SelectOption::new("res", "Resistor").icon(IconName::Zap),
        SelectOption::new("cap", "Capacitor").icon(IconName::Cable),
        SelectOption::new("ic", "Integrated circuit").icon(IconName::Cpu),
        SelectOption::new("conn", "Connector").icon(IconName::Cable),
    ]
}
