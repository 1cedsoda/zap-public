//! Swapping pins and gates: the server proposes, a menu shows by how much the connections get shorter, and the entry
//! chosen is written into the source.

use gpui::{Context, Pixels, Point, Window};
use zap_base::num::Nm;
use zap_client::layout::Notice;
use zap_protocol::command::text as argument;
use zap_protocol::op::{ObjectPath, Operation};
use zap_protocol::query::SwapInfo;
use zap_protocol::{Query, QueryResult, RequestId};

use super::CanvasView;
use super::rulers::length;
use super::tools::Call;
use crate::kit::MenuItem;
use crate::model::Selected;
use crate::session::SessionEvent;

/// What was asked and where its menu opens, then the menu for the next frame.
pub(super) enum Swaps {
    Asked(RequestId, Point<Pixels>),
    Ready(Point<Pixels>, Vec<SwapInfo>),
}

impl CanvasView {
    /// Swaps the two members a call names, or asks for proposals for the selected part.
    pub(super) fn swap_pins(&mut self, call: &Call, cx: &mut Context<Self>) {
        let given = |name| argument(&call.args, name).map(str::to_owned);
        if let (Some(path), Some(a), Some(b)) = (given("path"), given("a"), given("b")) {
            let instance = ObjectPath::parse(&path);
            self.board_edit(cx, |c| {
                c.apply(vec![Operation::SwapPins { instance, a, b }]).map(Some)
            });
            return;
        }
        let Some(Selected::Instance(path)) = self.session.read(cx).selected().cloned() else {
            return;
        };
        let at = self.menu_place(call);
        let asked = self
            .session
            .update(cx, |s, cx| s.query(Query::Swaps { prefix: Some(path) }, cx));
        self.swaps = asked.map(|id| Swaps::Asked(id, at));
    }

    pub(super) fn swaps_event(&mut self, event: &SessionEvent, cx: &mut Context<Self>) {
        let SessionEvent::Answered { id, answer } = event else {
            return;
        };
        let QueryResult::Swaps(found) = &answer.result else {
            return;
        };
        let Some(Swaps::Asked(_, at)) = self
            .swaps
            .take_if(|s| matches!(s, Swaps::Asked(asked, _) if asked == id))
        else {
            return;
        };
        if found.is_empty() {
            self.session.update(cx, |s, cx| {
                s.client_mut().layout.message = Some(Notice::NoSwap);
                cx.notify();
            });
        } else {
            self.swaps = Some(Swaps::Ready(at, found.clone()));
        }
        cx.notify();
    }

    pub(super) fn swaps_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Swaps::Ready(at, found)) = self.swaps.take_if(|s| matches!(s, Swaps::Ready(..))) else {
            return;
        };
        let unit = self.grid_settings(cx).unit;
        let mut items = Vec::new();
        for swap in found {
            // The connections are straight lines here: a hundredth of a millimetre says more than they know.
            let saved = Nm(swap.before_nm.saturating_sub(swap.after_nm));
            let saved = length(zap_base::grid::snap(saved, Nm(10_000)), unit);
            items.push(MenuItem::Header(t!("swap-saves", length = saved)));
            let pairs: Vec<String> = swap.swaps.iter().map(|(a, b)| format!("{a} ↔ {b}")).collect();
            let this = cx.entity().downgrade();
            items.push(MenuItem::action(pairs.join(", "), move |_, cx| {
                let ops = swap.ops.clone();
                let _ = this.update(cx, |this, cx| this.board_edit(cx, |c| c.apply(ops).map(Some)));
            }));
        }
        self.show_menu(items, at, window, cx);
    }
}
