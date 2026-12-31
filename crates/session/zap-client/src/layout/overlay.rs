//! What the design rules say about an edit while it is made: a part or a node being dragged, a zone being drawn, a part held
//! to a pad. The server is asked what the operations would cause that the tool is about to send ([`Client::dry_run`]), one
//! question at a time; the places it answers with are framed on the board as long as the edit is the one they are about. The
//! routing tools hear of the rules with their preview ([`super::routing`]).

use zap_base::color::Rgba;
use zap_base::diag::{Report, Severity, Value};
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2};
use zap_protocol::op::{LayoutStatement, Operation};
use zap_protocol::routing::RouteMarker;
use zap_protocol::scene::{Pick, PickKind};
use zap_protocol::{Reply, RequestId, Revision, ViewKey};
use zap_scene::{Cap, Item, Polyline};

use crate::focus::NetIndex;
use crate::{Client, Connection, ConnectionError};

/// The net a zone gets when none is selected.
pub const ZONE_NET: &str = "gnd";

pub(super) const BROKEN: Rgba = Rgba {
    r: 0xe5,
    g: 0x48,
    b: 0x4d,
    a: 240,
};
const WARNED: Rgba = Rgba {
    r: 0xf2,
    g: 0x99,
    b: 0x2e,
    a: 240,
};

/// What an edit would break.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Broken {
    /// What the rules find on the board, with its place.
    pub markers: Vec<RouteMarker>,
    /// Why the edit cannot be made at all, or the first error of the design it leaves.
    pub refused: Option<String>,
}

/// An edit of the design at a revision.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Edit {
    revision: Revision,
    operations: Vec<Operation>,
}

#[derive(Clone, Debug, Default)]
pub struct Overlay {
    /// The question that is out.
    asked: Option<(RequestId, Edit)>,
    /// The last answer.
    told: Option<(Edit, Broken)>,
    /// The pad under the pointer, for the part the `near` tool holds.
    near: Option<String>,
}

/// The frame around what `marker` names; `nm` is the size of a pixel.
pub(super) fn frame(marker: &RouteMarker, nm: i64) -> Item {
    let room = nm * 4;
    let (a, b) = (
        Point2::new(Nm(marker.min.0 - room), Nm(marker.min.1 - room)),
        Point2::new(Nm(marker.max.0 + room), Nm(marker.max.1 + room)),
    );
    let mut frame = Item::new(Polyline {
        points: vec![a, Point2::new(b.x, a.y), b, Point2::new(a.x, b.y)],
        width: Nm(nm * 2),
        cap: Cap::Round,
        closed: true,
    });
    frame.style.color = Some(if marker.is_error { BROKEN } else { WARNED });
    frame
}

/// The place of a finding of a design rule, which has it in millimeters among its arguments; `None` for another finding.
fn marker(report: &Report) -> Option<RouteMarker> {
    let nm = |name: &str| {
        let arg = report.args.iter().find(|a| a.name == name)?;
        let Value::Number(mm) = &arg.value else {
            return None;
        };
        round_f64_to_i64(mm.parse::<f64>().ok()? * 1e6)
    };
    let (x, y) = (nm("x")?, nm("y")?);
    Some(RouteMarker {
        code: report.code.clone(),
        message: report.message.clone(),
        is_error: report.severity == Severity::Error,
        min: (x, y),
        max: (x + nm("width")?, y + nm("height")?),
    })
}

impl From<&Reply> for Broken {
    fn from(reply: &Reply) -> Broken {
        match reply {
            Reply::Done { findings, .. } => Broken {
                markers: findings.iter().filter_map(marker).collect(),
                refused: findings
                    .iter()
                    .find(|f| f.severity == Severity::Error && marker(f).is_none())
                    .map(|f| f.message.clone()),
            },
            Reply::Failed { message, .. } => Broken {
                markers: Vec::new(),
                refused: Some(message.clone()),
            },
            Reply::Proposed { .. } => Broken::default(),
        }
    }
}

impl<C: Connection> Client<C> {
    /// The net a zone would get now: the selected one, else [`ZONE_NET`] where the board has it.
    pub fn zone_net(&self) -> Option<String> {
        let index = NetIndex::new(&self.board()?.nets);
        let selected = self.view.selection.iter().map(String::as_str);
        let net = selected.chain([ZONE_NET]).find_map(|name| index.at(name))?;
        Some(index.name(net).to_owned())
    }

    /// What the edit in hand would send if it ended here.
    fn edit_in_hand(&self) -> Vec<Operation> {
        let tools = &self.layout;
        if let Some(drag) = self.drag.as_ref().filter(|d| d.view == ViewKey::Board) {
            return self.drag_ops(drag);
        }
        if let Some(drag) = &tools.node_drag {
            return vec![self.node_op(drag)];
        }
        let statement = if let Some(zone) = &tools.zone {
            let to = self.cursor.map(|at| self.board_snap(at));
            zone.area(to)
                .zip(tools.layer.side())
                .zip(self.zone_net())
                .map(|((area, side), net)| LayoutStatement::Zone {
                    net,
                    side,
                    area,
                    clearance_nm: None,
                })
        } else {
            let held = tools.near_part.clone().zip(tools.rules.near.clone());
            held.map(|(part, anchor)| LayoutStatement::Near {
                part,
                anchor,
                within_nm: None,
            })
        };
        let operation = statement.map(|statement| self.layout_op(None, statement));
        operation.into_iter().collect()
    }

    /// The pointer of the `near` tool is over `pick`, a thing of the part `owner`.
    pub fn near_hover(&mut self, pick: Option<&Pick>, owner: Option<&str>) {
        let held = self.layout.near_part.as_deref();
        let is_other =
            |p: &&Pick| held.is_some() && matches!(p.kind, PickKind::Pad | PickKind::Pin) && owner != held;
        self.layout.rules.near = pick.filter(is_other).map(|p| p.name.clone());
    }

    /// Asks what the edit in hand would break, unless that is known or another question is out. Whoever draws the board
    /// calls it with every frame, so no tool can be without it.
    pub fn ask_rules(&mut self) -> Result<Option<RequestId>, ConnectionError> {
        let edit = Edit {
            revision: self.replica.revision,
            operations: self.edit_in_hand(),
        };
        let rules = &mut self.layout.rules;
        if edit.operations.is_empty() {
            rules.told = None;
            return Ok(None);
        }
        if rules.asked.is_some() || rules.told.as_ref().is_some_and(|(of, _)| *of == edit) {
            return Ok(None);
        }
        let id = self.dry_run(edit.operations.clone())?;
        self.layout.rules.asked = Some((id, edit));
        Ok(Some(id))
    }

    /// Takes the reply to the question that is out; `false` when it is another's.
    pub(crate) fn rules_reply(&mut self, id: RequestId, reply: &Reply) -> bool {
        let rules = &mut self.layout.rules;
        let Some((_, edit)) = rules.asked.take_if(|(asked, _)| *asked == id) else {
            return false;
        };
        rules.told = Some((edit, Broken::from(reply)));
        true
    }

    /// What the edit in hand would break, whichever tool makes it; `None` as long as that is not known of the edit as it is
    /// now. A routing tool goes by what it shows.
    pub fn broken(&self) -> Option<Broken> {
        if let Some(draft) = &self.layout.routing.draft {
            return draft.preview.as_ref().map(|preview| Broken {
                markers: preview.markers.clone(),
                refused: None,
            });
        }
        let (edit, broken) = self.layout.rules.told.as_ref()?;
        let is_now = edit.revision == self.replica.revision && edit.operations == self.edit_in_hand();
        is_now.then(|| broken.clone())
    }
}
