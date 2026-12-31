//! The layers a canvas shows, by command: one copper layer alone, some of them, and the named sets
//! (`zap_client::layers`).

use gpui::{Context, SharedString, Window};
use zap_protocol::CommandId;
use zap_protocol::command::{text as argument, texts};

use super::tools::Call;
use super::{CanvasEvent, CanvasView, Mode};
use crate::kit::MenuItem;
use crate::model::commands::short_title;

use CommandId as C;

impl CanvasView {
    /// Shows the copper layer worked on and dims the others; the other of what it is now without `on`.
    pub(super) fn show_single_layer(&mut self, on: Option<bool>, cx: &mut Context<Self>) {
        let on = on.unwrap_or(!self.session.read(cx).client().view.layers.single);
        if on {
            // In 3D the copper lies on its board.
            self.set_mode(Mode::Plan, cx);
        }
        self.session.update(cx, |s, cx| {
            s.client_mut().view.layers.single = on;
            cx.notify();
        });
        self.changed(cx);
    }

    /// The commands about which layers are shown, and the sets of them.
    pub(super) fn layers_command(
        &mut self,
        command: CommandId,
        call: &Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.view.clone();
        let name = argument(&call.args, "name").map(|n| n.trim().to_owned());
        if command == C::ShowLayers {
            let wanted = texts(&call.args, "layers");
            let unknown = self.session.update(cx, |s, cx| {
                cx.notify();
                let client = s.client_mut();
                if wanted.is_empty() {
                    client.view.layers.show_all(&view);
                    return Vec::new();
                }
                client.show_only_layers(&view, &wanted)
            });
            if !unknown.is_empty() {
                cx.emit(CanvasEvent::Say(t!("layers-unknown", names = unknown.join(", "))));
            }
            return self.changed(cx);
        }
        let Some(name) = name.filter(|n| !n.is_empty()) else {
            if !call.by_hand {
                return;
            }
            return match command {
                C::SaveLayerSet => cx.emit(CanvasEvent::Value(command)),
                _ => self.layer_sets_menu(command, call, window, cx),
            };
        };
        let is_done = self.session.update(cx, |s, cx| {
            cx.notify();
            let client = s.client_mut();
            match command {
                C::SaveLayerSet => client.save_layer_set(&view, &name),
                C::RemoveLayerSet => client.view.layers.remove(&view, &name),
                _ => client.show_layer_set(&view, &name),
            }
        });
        if !is_done {
            cx.emit(CanvasEvent::Say(t!("layer-set-unknown", name = name)));
        } else if command != C::LayerSet {
            // The sets are kept with the arrangement of the window.
            cx.emit(CanvasEvent::Arranged);
        }
        self.changed(cx);
    }

    /// The sets of this canvas, to show or to remove one.
    fn layer_sets_menu(
        &mut self,
        command: CommandId,
        call: &Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.menu_place(call);
        let client = self.session.read(cx).client();
        let shown = client.layer_set_shown(&self.view).map(str::to_owned);
        let sets = client.view.layers.sets(&self.view).iter();
        let names: Vec<String> = sets.map(|set| set.name.clone()).collect();
        let mut items = vec![MenuItem::Header(short_title(command))];
        if names.is_empty() {
            items.push(MenuItem::action(t!("layer-sets-none"), |_, _| {}).disabled(true));
        }
        for name in names {
            let now = command == C::LayerSet && shown.as_ref() == Some(&name);
            let call = Call::by_hand(Some(at)).with("name", &name);
            let entry = self.entry(SharedString::from(name), command, call, cx);
            items.push(entry.checked(now));
        }
        if command == C::LayerSet {
            items.push(MenuItem::Separator);
            for command in [C::ShowLayers, C::SaveLayerSet] {
                items.push(self.entry(short_title(command), command, Call::by_hand(Some(at)), cx));
            }
        }
        self.show_menu(items, at, window, cx);
    }
}
