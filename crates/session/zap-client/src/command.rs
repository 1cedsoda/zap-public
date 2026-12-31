//! Runs the commands of the registry that change the design ([`zap_protocol::command`]) with arguments instead of a
//! selection: for the forms of the editor and for whoever has no window, an agent or the command line. The gestures of
//! the canvas and these end in the same functions of [`Client`], so both send the same transactions.

use zap_protocol::command::{Invoke, text, texts};
use zap_protocol::op::{Area, Axis, ObjectPath, Operation};

use zap_protocol::order::{NoOrder, OrderInfo, Solvable};
use zap_protocol::registry::Args;
use zap_protocol::{
    Change, CommandId, EditText, Exchange, FileChange, FileData, Request, RequestId, ViewKey,
};
use zap_syntax::format::FormatOptions;
use zap_syntax::spelling::Spelling;

use crate::data::{Data, Format, read};
use crate::drawing::Wrong;
use crate::edit::name_prefix;
use crate::layout::Notice;
use crate::{Client, Connection, ConnectionError, Replica};

#[cfg(test)]
mod tests;

/// What a command had nothing to act on. A type and not a text: the editor says it in its language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Nothing {
    /// The command of this id is not one that changes the design.
    ChangesNothing(&'static str),
    /// The view shows no such object, or it is locked.
    NotFound(&'static str),
    /// The text is not `width height radius`.
    NotOutline(String),
    /// The argument of this name is not three numbers.
    NotNumbers(&'static str, String),
    /// The project has no text of this path.
    NoText(String),
    /// The file of this path has syntax errors.
    Syntax(String),
    /// The file of this path is formatted already.
    Formatted(String),
    Drawing(Wrong),
    /// Neither or both of a path and a content.
    OneFile,
    /// The content is no base64.
    NotBase64,
    NoOrder(NoOrder),
    Notice(Notice),
}

/// In English, for those without a window.
impl std::fmt::Display for Nothing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Nothing::ChangesNothing(id) => write!(f, "`{id}` changes nothing in the design"),
            Nothing::NotFound(id) => write!(
                f,
                "`{id}` found nothing to change: the view shows no such object, or it is locked"
            ),
            Nothing::NotOutline(text) => write!(f, "`{text}` is not `width height radius`"),
            Nothing::NotNumbers(name, text) => write!(f, "`{name}` is not three numbers: `{text}`"),
            Nothing::NoText(path) => write!(f, "the project has no text `{path}`"),
            Nothing::Syntax(path) => write!(f, "`{path}` has syntax errors"),
            Nothing::Formatted(path) => write!(f, "`{path}` is formatted already"),
            Nothing::Notice(notice) => notice.fmt(f),
            Nothing::NoOrder(NoOrder::NoFab) => write!(f, "name a fab: `fab`"),
            Nothing::NoOrder(NoOrder::NotAssembled) => {
                write!(
                    f,
                    "std knows no assembly of this fab: order the boards alone, or choose another one"
                )
            }
            Nothing::NoOrder(NoOrder::OwnStages) => {
                write!(
                    f,
                    "the context states stages of its own: change `stages` where they are written"
                )
            }
            Nothing::Drawing(wrong) => wrong.fmt(f),
            Nothing::OneFile => write!(f, "either `path` or `data` names the file"),
            Nothing::NotBase64 => write!(f, "`data` is no base64"),
        }
    }
}
/// Why a command sent nothing.
#[inception::error]
pub enum CommandError {
    #[code("command.nothing_to_do")]
    #[description("The command has nothing to act on.")]
    Nothing { reason: Nothing },
    #[code("command.connection")]
    #[description("The command could not be sent.")]
    Connection {
        #[caused_by(inception)]
        source: ConnectionError,
    },
}

/// The views whose scenes [`perform`] reads: the client must be subscribed to them.
pub fn views(command: CommandId, args: &Args) -> Vec<ViewKey> {
    match command {
        CommandId::RotateSelection
        | CommandId::MirrorSelection
        | CommandId::DeleteSelection
        | CommandId::NoConnect
        | CommandId::Rename
        | CommandId::NameNet
        | CommandId::JoinNets
        | CommandId::LabelNet
        | CommandId::ExpandBlock
        | CommandId::InsertPart => vec![sheet(args)],
        CommandId::FlipSide
        | CommandId::RotateParts
        | CommandId::ToggleLock
        | CommandId::AlignX
        | CommandId::AlignY
        | CommandId::Row
        | CommandId::Column
        | CommandId::RemoveConstraints
        | CommandId::RemoveTracks
        | CommandId::SetOutline => vec![ViewKey::Board],
        _ => Vec::new(),
    }
}

/// Whether [`perform`] reads the layout statements ([`Client::refresh_layout`]).
pub fn needs_layout(command: CommandId) -> bool {
    matches!(command, CommandId::RemoveConstraints | CommandId::RemoveTracks)
}

fn sheet(args: &Args) -> ViewKey {
    ViewKey::Schematic {
        sheet: text(args, "sheet").unwrap_or_default().to_owned(),
    }
}

/// The flag `name`; the editor's palette hands every argument on as text.
fn flag(args: &Args, name: &str) -> Option<bool> {
    let given = args.get(name)?;
    given.as_bool().or_else(|| given.as_str()?.parse().ok())
}
/// The number `given`, which the editor's palette hands on as text.
fn number(given: &serde_json::Value) -> Option<u64> {
    given.as_u64().or_else(|| given.as_str()?.trim().parse().ok())
}
/// Sends what the [`Invoke::Edit`] command `command` changes with `args` (as [`CommandId::read`] gives them).
pub fn perform<C: Connection>(
    client: &mut Client<C>,
    command: CommandId,
    args: &Args,
) -> Result<RequestId, CommandError> {
    let given = |name: &str| text(args, name).unwrap_or_default().trim().to_owned();
    if command.spec().invoke != Invoke::Edit {
        return Err(CommandError::nothing(Nothing::ChangesNothing(command.id())));
    }
    if command.spec().args.iter().any(|a| a.name == "paths") {
        let paths = texts(args, "paths");
        client.view.selection = paths.into_iter().collect();
    }
    let sheet = sheet(args);
    match command {
        CommandId::ImportDrawing => return client.import_drawing(args),
        CommandId::ImportBoard => return client.import_board(args),
        _ => {}
    }
    let sent = match command {
        CommandId::Undo => client.undo().map(Some),
        CommandId::Redo => client.redo().map(Some),
        CommandId::InsertPart => {
            let name = Some(given("name")).filter(|n| !n.is_empty());
            client
                .insert(&given("component"), name, &given("value"))
                .map(Some)
        }
        CommandId::AddPart => {
            let (source, id) = (given("source"), given("id"));
            client.send(Request::AddPart { source, id }).map(Some)
        }
        CommandId::AddPort => client.declare(&given("name"), false).map(Some),
        CommandId::AddNet => client.declare(&given("name"), true).map(Some),
        CommandId::AddCheck => {
            let in_component = Some(client.root());
            let condition = given("condition");
            client
                .apply(vec![Operation::AddAssert {
                    condition,
                    in_component,
                }])
                .map(Some)
        }
        CommandId::EditParts => {
            let paths = texts(args, "paths");
            client
                .apply(vec![Operation::SetArguments {
                    instances: paths.iter().map(|p| ObjectPath::parse(p)).collect(),
                    param: given("param"),
                    value_text: given("value"),
                }])
                .map(Some)
        }
        CommandId::SymbolStyle => {
            let style = given("style");
            client.apply(vec![Operation::SetSymbolStyle { style }]).map(Some)
        }
        CommandId::GenerateDocumentation => {
            let template = given("template");
            client.send(Request::AddDocument { template }).map(Some)
        }
        CommandId::ExportFab => {
            let with_errors = flag(args, "with_errors") == Some(true);

            client.send(Request::Export { with_errors }).map(Some)
        }
        CommandId::SetOrder => {
            let now = client.replica().contexts.order.clone();
            let fab = given("fab");
            let quantity = args.get("quantity").and_then(number);
            let to = OrderInfo {
                fab: Some(fab).filter(|f| !f.is_empty()).or_else(|| now.fab.clone()),
                quantity: quantity.map_or_else(|| now.quantity.clone(), |q| vec![q]),
                assembled: flag(args, "assembled").unwrap_or(now.assembled),
                by_hand: {
                    let more = texts(args, "by_hand").into_iter();
                    let more = more.filter(|part| !now.by_hand.contains(part));
                    now.by_hand.iter().cloned().chain(more).collect()
                },
                ..now
            };
            let now = &client.replica().contexts.order;
            match now.becomes(&to) {
                Ok(op) => client.apply(op.into_iter().collect()).map(Some),
                Err(why) => return Err(CommandError::nothing(Nothing::NoOrder(why))),
            }
        }
        CommandId::Solve => {
            let of = Solvable::parse(&given("of")).unwrap_or_default();
            let fresh = flag(args, "fresh") == Some(true);
            client.send(Request::Solve { of, fresh }).map(Some)
        }
        CommandId::FetchOffers => client.send(Request::FetchOffers).map(Some),
        CommandId::RotateSelection => client.rotate_selection(&sheet),
        CommandId::MirrorSelection => client.mirror_selection(&sheet),
        CommandId::DeleteSelection => client.delete_selection(&sheet),
        CommandId::Rename => client.rename(&sheet, &given("path"), &given("name")),
        CommandId::NameNet => client.name_net(&sheet, &given("net"), &given("name")),
        CommandId::JoinNets => client.join_nets(&sheet, &given("net"), &given("with")),
        CommandId::LabelNet => client.label(&sheet, &given("net"), &given("style")),
        CommandId::ExpandBlock => client.expand(&sheet, &given("path"), flag(args, "on")),
        CommandId::NoConnect => client.mark_nc(&sheet, &given("pin")),
        CommandId::RotateParts => client.rotate_selection(&ViewKey::Board),
        CommandId::RemoveTracks => client.remove_tracks_of(&given("net")),
        CommandId::FormatFile => {
            let path = given("path");
            let Some(text) = client.replica().text(&path) else {
                return Err(CommandError::nothing(Nothing::NoText(path)));
            };
            let Some(formatted) = client.formatted(text) else {
                return Err(CommandError::nothing(Nothing::Syntax(path)));
            };
            let Some(edit) = crate::text::diff(text, &formatted) else {
                return Err(CommandError::nothing(Nothing::Formatted(path)));
            };
            let change = FileChange {
                path,
                change: Change::Edit { edits: vec![edit] },
            };
            let request = EditText::new(client.replica().revision, vec![change]);
            client.send(Request::EditText(request)).map(Some)
        }
        CommandId::FlipSide => client.flip_selection(),
        CommandId::ToggleLock => client.lock_selection(),
        CommandId::AlignX => client.align_selection(Axis::X),
        CommandId::AlignY => client.align_selection(Axis::Y),
        CommandId::Row => client.distribute_selection(false),
        CommandId::Column => client.distribute_selection(true),
        CommandId::RouteNetAuto => {
            let length = |name| text(args, name).and_then(zap_base::grid::parse_step).map(|l| l.0);
            client
                .route_net_auto(text(args, "net"), length("width"), length("clearance"))
                .map(Some)
        }
        CommandId::RemoveConstraints => client.remove_constraints_of(&given("path")),
        CommandId::SwapPins => client
            .apply(vec![Operation::SwapPins {
                instance: ObjectPath::parse(&given("path")),
                a: given("a"),
                b: given("b"),
            }])
            .map(Some),
        CommandId::MoveToModule => client
            .apply(vec![Operation::MoveToModule {
                instance: ObjectPath::parse(&given("path")),
            }])
            .map(Some),
        CommandId::SetModel => {
            let triple = |name: &'static str| match given(name) {
                text if text.is_empty() => Ok([0; 3]),
                text => {
                    millionths(&text).ok_or_else(|| CommandError::nothing(Nothing::NotNumbers(name, text)))
                }
            };
            let op = Operation::SetModel {
                instance: ObjectPath::parse(&given("path")),
                path: given("file"),
                at_nm: triple("at")?,
                rot_udeg: triple("turn")?,
            };
            client.apply(vec![op]).map(Some)
        }
        CommandId::SetOutline => match outline(&given("size"), client.replica()) {
            Some((area, radius)) => client.set_outline(area, radius).map(Some),
            None => {
                return Err(CommandError::nothing(Nothing::NotOutline(given("size"))));
            }
        },
        _ => Ok(None),
    };
    match sent {
        Ok(Some(id)) => Ok(id),
        Ok(None) => Err(CommandError::nothing(match client.layout.message.take() {
            Some(notice) => Nothing::Notice(notice),
            None => Nothing::NotFound(command.id()),
        })),
        Err(error) => Err(CommandError::connection(error)),
    }
}

impl CommandError {
    /// The problem with its names, for people.
    pub fn message(&self) -> String {
        match self.kind() {
            CommandErrorKind::Nothing { reason } => reason.to_string(),
            CommandErrorKind::Connection { source } => source.to_string(),
        }
    }
}

impl<C: Connection> Client<C> {
    /// `let name = Component(value: ..)` in the root component with the imports it needs; `component` is its
    /// qualified path (`std::passive::Resistor`), or a name that is in scope already.
    fn insert(
        &mut self,
        component: &str,
        name: Option<String>,
        value: &str,
    ) -> Result<RequestId, ConnectionError> {
        let name = name.unwrap_or_else(|| self.next_name(&name_prefix(component)));
        let args = match value {
            "" => Vec::new(),
            value => vec![("value".to_owned(), value.to_owned())],
        };
        let mut ops = Vec::new();
        if component.contains("::") {
            ops.extend(self.import_into_root(component));
        }
        // A quantity (`1kΩ`) needs std's units in scope.
        if !args.is_empty() {
            ops.extend(self.import_into_root("std::units::*"));
        }
        ops.push(Operation::AddInstance {
            component: component.rsplit("::").next().unwrap_or(component).to_owned(),
            name,
            args,
            in_component: Some(self.root()),
        });
        self.apply(ops)
    }

    /// Proposes what a file from mechanical design changes ([`Request::Exchange`]).
    pub fn exchange(&mut self, name: &str, data: Option<Vec<u8>>) -> Result<RequestId, ConnectionError> {
        self.send(Request::Exchange(Exchange {
            name: name.to_owned(),
            data: data.map(FileData),
        }))
    }

    fn import_board(&mut self, args: &Args) -> Result<RequestId, CommandError> {
        let path = text(args, "path").map(str::trim);
        let sent = match (path, args.get("data")) {
            (Some(path), None) if !path.is_empty() => self.exchange(path, None),
            (None, Some(data)) => {
                let FileData(data) = serde_json::from_value(data.clone())
                    .map_err(|_| CommandError::nothing(Nothing::NotBase64))?;
                self.exchange(text(args, "name").unwrap_or("board.idx"), Some(data))
            }
            _ => return Err(CommandError::nothing(Nothing::OneFile)),
        };
        sent.map_err(|e| CommandError::connection(e))
    }
    /// `port name: Net`, or `net name: Net`, in the root component.
    fn declare(&mut self, name: &str, net: bool) -> Result<RequestId, ConnectionError> {
        let mut ops: Vec<Operation> = self.import_into_root(crate::edit::NET).into_iter().collect();
        ops.push(Operation::AddPort {
            name: name.to_owned(),
            type_text: "Net".to_owned(),
            net,
            in_component: Some(self.root()),
        });
        self.apply(ops)
    }

    fn import_into_root(&self, path: &str) -> Option<Operation> {
        let root = self.info().map(|i| i.root.as_str());
        let text = root
            .and_then(|file| self.replica().text(file))
            .unwrap_or_default();
        (!crate::edit::imported(text, path)).then(|| Operation::AddImport {
            path: path.to_owned(),
            in_component: None,
        })
    }

    /// The Zap source `text` as `zap fmt` writes it in this project; `None` when it has syntax errors.
    pub fn formatted(&self, text: &str) -> Option<String> {
        let options = FormatOptions {
            spelling: self.spelling(),
        };
        zap_syntax::format::format_with(text, &options)
    }

    /// `[style] spelling` of the manifest.
    fn spelling(&self) -> Spelling {
        let manifest = self.replica().text("zap.toml").unwrap_or_default();
        let style = read(Format::Toml, manifest).ok();
        let stated = style.as_ref().and_then(|m| m.get("style")?.get("spelling"));
        match stated.map(Data::shown).as_deref() {
            Some("ascii") => Spelling::Ascii,
            Some("unicode") => Spelling::Unicode,
            _ => Spelling::Keep,
        }
    }
}

/// Three numbers in millionths: millimeters as nanometers, degrees as microdegrees.
fn millionths(text: &str) -> Option<[i64; 3]> {
    let words = text.split([' ', ',']).filter(|w| !w.is_empty());
    let numbers = words.map(|w| {
        let number = w
            .trim_end_matches("mm")
            .trim_end_matches("deg")
            .parse::<f64>()
            .ok()?;
        number.is_finite().then(|| (number * 1e6).round() as i64)
    });
    numbers.collect::<Option<Vec<i64>>>()?.try_into().ok()
}
/// `40mm 30mm 1mm` as a rectangle with a corner radius, centered on the parts of the board.
fn outline(text: &str, replica: &Replica) -> Option<(Area, i64)> {
    let numbers: Vec<i64> = text
        .split([' ', ','])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let v: f64 = w.trim_end_matches("mm").parse().ok()?;
            Some((v * 1e6).round() as i64)
        })
        .collect::<Option<_>>()?;
    let (width_nm, height_nm, radius) = match numbers.as_slice() {
        [w, h] => (*w, *h, 0),
        [w, h, r] => (*w, *h, *r),
        _ => return None,
    };
    let board = replica.scenes.get(&ViewKey::Board)?;
    let middle = |of: fn(&zap_protocol::scene::PlacedObject) -> i64| {
        let at = || board.objects.iter().map(of);
        let (min, max) = (at().min().unwrap_or(0), at().max().unwrap_or(0));
        (min + (max - min) / 2).div_euclid(100_000) * 100_000
    };
    let area = Area::Rect {
        width_nm,
        height_nm,
        x_nm: middle(|o| o.at.x.0),
        y_nm: middle(|o| o.at.y.0),
    };
    Some((area, radius))
}
