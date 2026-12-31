//! The editor client core (`zap-client`, docs 11 "Editor client and editor server"): the same code on web
//! and desktop, without a toolkit. It talks to an editor server through a [`Connection`] (the port: an
//! in-process channel or a WebSocket, both adapters live elsewhere), keeps a [`Replica`] of what it
//! subscribed to, and keeps the view state of its own ([`ViewState`]: cameras, selection, hover, tool).
//!
//! Flow: [`Client::hello`], then [`Client::subscribe`]; the adapter hands every message from the server to
//! [`Client::receive`], which applies it and returns [`Event`]s for the UI. A delta that does not start at
//! the replica's revision (a message lost in between) makes the client resubscribe by itself.
//!
//! Dragging a placed part ([`Client::begin_drag`], [`Client::drag_to`], [`Client::end_drag`]) is previewed
//! locally: [`Client::scene`] draws the part (its groups and bodies, the ends of its lines) at the dragged position
//! at once, a canvas moves only what [`Client::drag_preview`] took out of its scene; the move goes to the server as a `place` operation, and the preview stays until the server replies; by then
//! the server's delta has moved the part for real (or the move was refused and it snaps back).

pub mod command;
pub mod data;
pub mod drawing;
pub mod edit;
pub mod focus;
pub mod grid;
pub mod layers;
pub mod layout;
pub mod look;
pub mod measure;
mod replica;
pub mod source;
pub mod text;
pub mod view;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use zap_base::num::{Nm, Point2};
use zap_protocol::op::{ObjectPath, Operation, Side};
use zap_protocol::scene::{DragPreview, PlacedObject, within};
use zap_protocol::{
    Answer, Apply, ClientMessage, Delta, DesignatorChoice, EditText, FileChange, Hello, MergeChoice, MergeId,
    Presence, ProposalId, Query, Reply, Request, RequestId, Revision, ServerMessage, SessionInfo, Shown,
    Subscription, TrustScope, ViewKey,
};
use zap_scene::{PlanCamera, Scene};

pub use focus::{Canvas, FocusTarget};
pub use look::BoardMode;
pub use replica::Replica;
pub use view::{Tool, ViewState, Viewport};

/// The port to an editor server: sends one message. Receiving is the adapter's business: it calls
/// [`Client::receive`] with every message that arrives.
pub trait Connection {
    fn send(&mut self, message: ClientMessage) -> Result<(), ConnectionError>;
}

/// Why a message could not be sent.
#[inception::error]
pub enum ConnectionError {
    #[code("client.closed")]
    #[description("The connection to the editor server is closed.")]
    Closed { reason: String },
}

/// What happened, for the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The server accepted the hello.
    Joined(Box<SessionInfo>),
    /// A snapshot replaced the replica.
    Synced(Revision),
    /// The scenes have their meshes and bodies.
    Solids,
    /// A delta moved the replica to its revision.
    Changed(Box<Delta>),
    /// The answer to a request.
    /// The participant `by` runs a command of the registry in this window.
    Command {
        by: String,
        command: String,
        args: zap_protocol::registry::Args,
    },
    Replied {
        id: RequestId,
        reply: Reply,
    },
    /// The answer to a query ([`Client::query`]).
    Answered {
        id: RequestId,
        answer: Box<Answer>,
    },
    /// The statement at the code's cursor made other items than what was lit ([`ViewState::stated`]).
    Lit,
    /// It is known what the edit in hand would break ([`Client::broken`]).
    Judged,
    Participants,
    /// The answer to [`Client::open`]: the replica has the file's text from now on.
    Opened {
        id: RequestId,
        path: String,
    },
    /// Which documents the project has changed ([`Replica::documents`]).
    Documents,
    /// What Git says of the files changed ([`Replica::vcs`]).
    Vcs,
    /// The contexts, or what the session builds, changed ([`Replica::contexts`]).
    Contexts,
    /// [`Replica::modules`] changed.
    Modules,
    /// The server could not read a message.
    Fault {
        code: String,
        message: String,
    },
    /// A delta did not fit the replica; a new subscription was sent.
    Resync,
}

/// Parts being dragged together.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Drag {
    view: ViewKey,
    objects: Vec<PlacedObject>,
    offset: (Nm, Nm),
    /// The revision the parts were picked up at: where someone else moves one meanwhile, the drop is a proposal.
    base: Revision,
}

impl Drag {
    /// The design paths of the parts.
    fn paths(&self) -> Vec<&str> {
        self.objects.iter().map(|o| o.path.as_str()).collect()
    }
}

/// A preview shown until the server answers the request that makes it real.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Preview {
    view: ViewKey,
    paths: Vec<String>,
    offset: (Nm, Nm),
}

/// An editor client over a connection.
#[derive(Debug)]
pub struct Client<C> {
    connection: C,
    next: u64,
    info: Option<Box<SessionInfo>>,
    replica: Replica,
    subscription: Subscription,
    /// The local view state; the UI changes it directly.
    pub view: ViewState,
    drag: Option<Drag>,
    previews: BTreeMap<RequestId, Preview>,
    /// The part in hand ([`Tool::Place`]).
    placing: Option<edit::PlaceDraft>,
    /// The wire being drawn ([`Tool::Wire`]).
    wire: Option<edit::WireDraft>,
    /// The pointer on the sheet, on the grid.
    cursor: Option<Point2>,
    /// The board's layout tools ([`layout`]).
    pub layout: layout::LayoutTools,
    stated: source::Stated,
}

impl<C: Connection> Client<C> {
    pub fn new(connection: C) -> Client<C> {
        Client {
            connection,
            next: 0,
            info: None,
            replica: Replica::default(),
            subscription: Subscription::default(),
            view: ViewState::default(),
            drag: None,
            previews: BTreeMap::new(),
            placing: None,
            wire: None,
            cursor: None,
            layout: layout::LayoutTools::default(),
            stated: source::Stated::default(),
        }
    }

    pub fn connection(&self) -> &C {
        &self.connection
    }

    pub fn connection_mut(&mut self) -> &mut C {
        &mut self.connection
    }

    /// The session as the server described it on joining.
    pub fn info(&self) -> Option<&SessionInfo> {
        self.info.as_deref()
    }

    pub fn replica(&self) -> &Replica {
        &self.replica
    }

    fn send(&mut self, request: Request) -> Result<RequestId, ConnectionError> {
        self.next += 1;
        let id = RequestId(self.next);
        self.connection.send(ClientMessage { id, request })?;
        Ok(id)
    }

    pub fn hello(&mut self, hello: Hello) -> Result<RequestId, ConnectionError> {
        self.send(Request::Hello(hello))
    }

    /// Subscribes (replacing the previous subscription); the snapshot follows.
    pub fn subscribe(&mut self, subscription: Subscription) -> Result<RequestId, ConnectionError> {
        self.subscription = subscription.clone();
        self.send(Request::Subscribe(subscription))
    }

    /// Asks for what a 3D view shows, too ([`Request::Solids`]): the scenes have it after [`Event::Solids`].
    pub fn solids(&mut self) -> Result<RequestId, ConnectionError> {
        self.send(Request::Solids)
    }
    /// What was typed into the code view, against the replica's revision.
    pub fn edit_text(&mut self, files: Vec<FileChange>) -> Result<RequestId, ConnectionError> {
        self.send(Request::EditText(EditText {
            live: true,
            ..EditText::new(self.replica.revision, files)
        }))
    }

    /// A transaction of operations.
    pub fn apply(&mut self, ops: Vec<Operation>) -> Result<RequestId, ConnectionError> {
        self.send(Request::Apply(Apply::new(ops)))
    }

    /// Checks a transaction; the reply carries the findings it would cause.
    pub fn dry_run(&mut self, ops: Vec<Operation>) -> Result<RequestId, ConnectionError> {
        self.send(Request::Apply(Apply::dry(ops)))
    }

    pub fn undo(&mut self) -> Result<RequestId, ConnectionError> {
        self.send(Request::Undo)
    }

    pub fn redo(&mut self) -> Result<RequestId, ConnectionError> {
        self.send(Request::Redo)
    }

    /// Asks about the elaborated design; answered by [`Event::Answered`] (or a failed reply).
    pub fn query(&mut self, query: Query) -> Result<RequestId, ConnectionError> {
        self.send(Request::Query(query))
    }

    /// Commits a proposal; the undo takes it back.
    pub fn accept(&mut self, proposal: ProposalId) -> Result<RequestId, ConnectionError> {
        self.send(Request::Accept { proposal })
    }

    pub fn reject(&mut self, proposal: ProposalId) -> Result<RequestId, ConnectionError> {
        self.send(Request::Reject { proposal })
    }

    /// Asks for the text of a document ([`Replica::documents`]); answered by [`Event::Opened`] or a failed reply.
    pub fn open(&mut self, path: &str) -> Result<RequestId, ConnectionError> {
        self.send(Request::Open {
            path: path.to_owned(),
        })
    }

    /// Settles the open merge ([`Replica::vcs`]), with one choice for each conflict; the reply comes once the files
    /// are written and staged.
    pub fn resolve(
        &mut self,
        merge: MergeId,
        choices: Vec<MergeChoice>,
    ) -> Result<RequestId, ConnectionError> {
        self.send(Request::Resolve { merge, choices })
    }

    /// Chooses what the session builds, for everybody ([`Replica::contexts`]).
    pub fn show(&mut self, build: Shown) -> Result<RequestId, ConnectionError> {
        self.send(Request::Show { build })
    }

    /// Chooses whose designators the views show, for everybody ([`Replica::contexts`]).
    pub fn show_designators(&mut self, designators: DesignatorChoice) -> Result<RequestId, ConnectionError> {
        self.send(Request::ShowDesignators { designators })
    }
    /// Lets the modules with these checksums run ([`Replica::modules`]).
    pub fn trust(&mut self, modules: Vec<String>, scope: TrustScope) -> Result<RequestId, ConnectionError> {
        self.send(Request::Trust { modules, scope })
    }

    /// Has a new quote made for the context the session builds, and pinned; [`Query::Quote`] reads it.
    pub fn quote(&mut self) -> Result<RequestId, ConnectionError> {
        self.send(Request::Quote)
    }

    /// Tells the others what this participant looks at: the selection of the view state, and the `view` or the text of `file`.
    pub fn send_presence(
        &mut self,
        view: Option<ViewKey>,
        file: Option<String>,
    ) -> Result<RequestId, ConnectionError> {
        let presence = Presence {
            selection: self.view.selection.iter().cloned().collect(),
            view,
            viewport: None,
            file,
        };
        self.send(Request::Presence(presence))
    }

    /// Applies a message from the server.
    pub fn receive(&mut self, message: ServerMessage) -> Vec<Event> {
        match message {
            ServerMessage::Welcome { info, .. } => {
                self.replica.participants = info.participants.clone();
                self.view.grids.project = info.grids;
                self.info = Some(info.clone());
                vec![Event::Joined(info)]
            }
            ServerMessage::Snapshot { snapshot, .. } => {
                let revision = snapshot.revision;
                self.replica.reset(snapshot);
                vec![Event::Synced(revision)]
            }
            ServerMessage::Solids { solids, .. } => {
                self.replica.put_solids(solids);
                vec![Event::Solids]
            }
            ServerMessage::Delta(delta) => {
                self.stated.redrawn(delta.scenes.iter().map(|s| &s.view));
                if self.replica.apply(&delta) {
                    vec![Event::Changed(Box::new(delta))]
                } else {
                    let subscription = self.subscription.clone();
                    // A failed send shows up as the connection's own error; the next delta retries.
                    let _ = self.subscribe(subscription);
                    vec![Event::Resync]
                }
            }
            ServerMessage::Reply { id, reply } => {
                self.previews.remove(&id);
                if self.rules_reply(id, &reply) {
                    return vec![Event::Judged];
                }
                match self.stated_answer(id, None) {
                    Some(lit) => lit.then_some(Event::Lit).into_iter().collect(),
                    None => vec![Event::Replied { id, reply }],
                }
            }
            ServerMessage::Answer { id, answer } => {
                if let Some(lit) = self.stated_answer(id, Some(&answer.result)) {
                    return lit.then_some(Event::Lit).into_iter().collect();
                }
                self.layout_answer(id, &answer.result);
                vec![Event::Answered { id, answer }]
            }
            ServerMessage::Participants { participants } => {
                self.replica.participants = participants;
                vec![Event::Participants]
            }
            ServerMessage::Opened { id, file } => {
                let path = file.path.clone();
                self.replica.files.insert(path.clone(), file);
                vec![Event::Opened { id, path }]
            }
            ServerMessage::Documents { documents } => {
                let read_only = documents.iter().filter(|d| d.read_only);
                self.replica.read_only = read_only.map(|d| d.path.clone()).collect();
                self.replica.documents = documents.iter().map(|d| (d.path.clone(), d.bytes)).collect();
                let files = documents
                    .into_iter()
                    .filter_map(|d| Some((d.path, d.dependency?)));
                self.replica.dependencies = files.collect();
                vec![Event::Documents]
            }
            ServerMessage::Vcs { state } => {
                self.replica.vcs = Some(*state);
                vec![Event::Vcs]
            }
            ServerMessage::Contexts { state } => {
                self.replica.contexts = *state;
                vec![Event::Contexts]
            }
            ServerMessage::Modules { modules } => {
                self.replica.modules = modules;
                vec![Event::Modules]
            }
            ServerMessage::Command { by, command, args } => vec![Event::Command { by, command, args }],
            ServerMessage::Fault { code, message } => vec![Event::Fault { code, message }],
        }
    }

    /// Starts dragging the placed part `path` of `view`, with the other selected parts of the view when
    /// `path` is selected; `false` if the view has no such part or it is locked.
    pub fn begin_drag(&mut self, view: &ViewKey, path: &str) -> bool {
        let Some(scene) = self.replica.scenes.get(view) else {
            return false;
        };
        let Some(object) = scene.objects.iter().find(|o| o.path == path).cloned() else {
            return false;
        };
        if object.locked {
            return false;
        }
        let mut objects = vec![object];
        if self.view.selection.contains(path) {
            objects.extend(
                scene
                    .objects
                    .iter()
                    .filter(|o| o.path != path && !o.locked && self.view.selection.contains(&o.path))
                    .cloned(),
            );
        }
        // What lies in a dragged block goes with the block.
        let paths: Vec<String> = objects.iter().map(|o| o.path.clone()).collect();
        objects.retain(|o| !paths.iter().any(|p| *p != o.path && within(&o.path, p)));
        self.drag = Some(Drag {
            view: view.clone(),
            objects,
            offset: (Nm::ZERO, Nm::ZERO),
            base: self.replica.revision,
        });
        true
    }

    /// Moves the dragged part to `offset` from where the drag began.
    pub fn drag_to(&mut self, dx: Nm, dy: Nm) {
        if let Some(drag) = &mut self.drag {
            drag.offset = (dx, dy);
        }
    }

    /// Moves the dragged parts by about `(dx, dy)`: the one grabbed lands on the view's snap step or a guide,
    /// the others keep their distance to it. Less than half a step moves nothing. Returns the offset.
    pub fn drag_by(&mut self, dx: Nm, dy: Nm) -> (Nm, Nm) {
        let Some(drag) = &self.drag else {
            return (Nm::ZERO, Nm::ZERO);
        };
        let Some(lead) = drag.objects.first().map(|o| o.at) else {
            return (Nm::ZERO, Nm::ZERO);
        };
        let step = self.view.grids.settings(Canvas::from(&drag.view)).snap;
        let to = Point2 {
            x: Nm(lead.x.0.saturating_add(dx.0)),
            y: Nm(lead.y.0.saturating_add(dy.0)),
        };
        let to = self.snap(&drag.view, to);
        let offset = |d: Nm, from: Nm, to: Nm| {
            if d.0.abs() < step.0 / 2 {
                Nm::ZERO
            } else {
                Nm(to.0.saturating_sub(from.0))
            }
        };
        let moved = (offset(dx, lead.x, to.x), offset(dy, lead.y, to.y));
        self.drag_to(moved.0, moved.1);
        moved
    }
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn cancel_drag(&mut self) {
        self.drag = None;
    }

    /// Ends the drag: sends the moves as one transaction of `place` operations of the root component's
    /// instances (symbols land on the schematic grid) and keeps the preview until the reply. `None` when
    /// nothing was dragged or nothing moved.
    pub fn end_drag(&mut self) -> Result<Option<RequestId>, ConnectionError> {
        let Some(drag) = self.drag.take() else {
            return Ok(None);
        };
        if drag.offset == (Nm::ZERO, Nm::ZERO) {
            return Ok(None);
        }
        let ops = self.drag_ops(&drag);
        let id = self.send(Request::Apply(Apply {
            base: Some(drag.base),
            ..Apply::new(ops)
        }))?;
        self.previews.insert(
            id,
            Preview {
                view: drag.view,
                paths: drag.objects.into_iter().map(|o| o.path).collect(),
                offset: drag.offset,
            },
        );
        Ok(Some(id))
    }

    /// The operations that put the parts of `drag` where they are now; none where it began.
    fn drag_ops(&self, drag: &Drag) -> Vec<Operation> {
        if drag.offset == (Nm::ZERO, Nm::ZERO) {
            return Vec::new();
        }
        let moved = |object: &PlacedObject| {
            let at = Point2 {
                x: Nm(object.at.x.0.saturating_add(drag.offset.0.0)),
                y: Nm(object.at.y.0.saturating_add(drag.offset.1.0)),
            };
            self.move_op(&drag.view, object, at, object.rotation.0)
        };
        // The one that was grabbed comes last: of a part and its copies, which share one statement, it has the last word.
        drag.objects.iter().rev().map(moved).collect()
    }

    /// The operation that puts `object` of `view` at `at` turned by `rot_udeg`: a symbol in the schematic
    /// file (on the sheet's raster; on a block's sheet in the block's schematic), a part on the board.
    pub(crate) fn move_op(
        &self,
        view: &ViewKey,
        object: &PlacedObject,
        at: Point2,
        rot_udeg: i64,
    ) -> Operation {
        let instance = self.root_path(&object.path);
        match view {
            ViewKey::Schematic { .. } => {
                let raster = |v: Nm| zap_base::grid::snap(v, zap_base::grid::SHEET_RASTER);
                let at = object.home(at);
                let at = Point2 {
                    x: raster(at.x),
                    y: raster(at.y),
                };
                Operation::SetSymbolPlacement {
                    instance: object.place_as.as_deref().map_or(instance, ObjectPath::parse),
                    x_nm: at.x.0,
                    y_nm: at.y.0,
                    rot_udeg: (!object.automatic || rot_udeg != object.rotation.0)
                        .then(|| rot_udeg.rem_euclid(360_000_000)),
                    mirror: object.mirror,
                }
            }
            // Nobody moves anything in the image of a file or of a comparison.
            ViewKey::Board | ViewKey::File { .. } | ViewKey::Diff { .. } => Operation::SetPlacement {
                instance,
                x_nm: at.x.0,
                y_nm: at.y.0,
                rot_udeg,
                side: if object.bottom { Side::Bottom } else { Side::Top },
                locked: object.locked,
            },
        }
    }

    /// The root component's name (`Main`).
    pub fn root(&self) -> String {
        self.info
            .as_ref()
            .map(|i| i.root_component.clone())
            .unwrap_or_else(|| "Main".to_owned())
    }

    /// A design path relative to the root as an operation path (`r1` → `Main.r1`).
    pub fn root_path(&self, path: &str) -> ObjectPath {
        let mut segments = vec![self.root()];
        segments.extend(ObjectPath::parse(path).segments);
        ObjectPath::new(segments)
    }

    /// Whether a move is waiting for the server.
    pub fn is_pending(&self) -> bool {
        !self.previews.is_empty()
    }

    /// The scene of `view` as the UI draws it: [`Client::still_scene`] with the dragged parts where the pointer has
    /// them.
    pub fn scene(&self, view: &ViewKey) -> Option<Scene> {
        let mut scene = self.still_scene(view)?;
        let dragged = self.drag.as_ref().filter(|d| &d.view == view);
        if let (Some(drag), Some(snapshot)) = (dragged, self.replica.scenes.get(view)) {
            let lifted = snapshot.lift(&mut scene, &drag.paths());
            lifted.move_to(&mut scene, drag.offset);
            lifted.settle(&mut scene);
        }
        Some(scene)
    }

    /// Takes the parts being dragged out of `scene`, the [`Client::still_scene`] of `view` dressed as it is shown.
    /// `None` when nothing of the view is dragged. A move then costs [`DragPreview::move_to`] with
    /// [`Client::drag_offset`], until the replica or the look changes.
    pub fn drag_preview(&self, view: &ViewKey, scene: &mut Scene) -> Option<DragPreview> {
        let drag = self.drag.as_ref().filter(|d| &d.view == view)?;
        Some(self.replica.scenes.get(view)?.drag(scene, &drag.paths()))
    }

    /// The camera of the plan of `view`, fitted to its scene until it was moved by hand.
    pub fn plan_camera(&mut self, view: &ViewKey, viewport: Viewport) -> Option<PlanCamera> {
        let snapshot = self.replica.scenes.get(view)?;
        Some(self.view.camera(view, snapshot, viewport))
    }

    /// How far the dragged parts are from where the drag began.
    pub fn drag_offset(&self) -> (Nm, Nm) {
        self.drag.as_ref().map_or((Nm::ZERO, Nm::ZERO), |d| d.offset)
    }

    /// The scene of `view` with the parts being dragged where the drag began: the replica's, with the moves waiting
    /// for the server drawn where they go, and the draft of the active tool (a wire being drawn).
    pub fn still_scene(&self, view: &ViewKey) -> Option<Scene> {
        let snapshot = self.replica.scenes.get(view)?;
        let mut scene = snapshot.to_scene();
        for preview in self.previews.values().filter(|p| &p.view == view) {
            let paths: Vec<&str> = preview.paths.iter().map(String::as_str).collect();
            let lifted = snapshot.lift(&mut scene, &paths);
            lifted.move_to(&mut scene, preview.offset);
            lifted.settle(&mut scene);
        }
        for id in self.view.layers.hidden(view).into_iter().flatten() {
            if let Some(layer) = scene.layers.get_mut(id) {
                layer.visible = false;
            }
        }
        self.draw_drafts(view, &mut scene);
        if *view == ViewKey::Board {
            self.draw_layout(&mut scene);
        }
        Some(scene)
    }
}

impl<C> Client<C> {
    /// Makes `target` the sticky focus of every canvas: a net by any path it goes by, else an instance.
    /// `false` when the design has neither.
    pub fn focus_on(&mut self, target: &str) -> bool {
        let Some(scene) = self.replica.scenes.values().next() else {
            return false;
        };
        let index = focus::NetIndex::new(&scene.nets);
        let wiring = FocusTarget::Wiring(target.to_owned());
        let target = match index.at(target).and_then(|i| scene.nets.nets.get(i)) {
            Some(net) => FocusTarget::Net(net.name.clone()),
            None if !index.nets_of(&wiring).is_empty() => wiring,
            None => return false,
        };
        self.view.focus.stick(target, None);
        true
    }
}
