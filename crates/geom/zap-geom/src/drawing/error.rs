use zap_base::num::Point2;

use crate::value::GeomError;

/// Why a file gives no shape. [`DrawingError::message`] is what a user reads.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum DrawingError {
    #[code("drawing.unreadable")]
    #[description("the file is no drawing that can be read")]
    Unreadable { what: String },
    #[code("drawing.too_large")]
    #[description("the drawing is too large")]
    TooLarge { what: String },
    /// How a picture is to be traced makes no sense.
    #[code("drawing.settings")]
    #[description("a picture cannot be traced like this")]
    Settings { what: String },
    #[code("drawing.no_layer")]
    #[description("the drawing has no such layer")]
    /// `known` lists the first few there are.
    NoLayer { name: String, known: String },
    #[code("drawing.no_block")]
    #[description("the drawing has no such block")]
    NoBlock { name: String, known: String },
    /// With what was left out of the file.
    #[code("drawing.empty")]
    #[description("nothing is drawn there")]
    Empty { notes: String },
    /// The two ends that are nearest to each other, as text in millimetres, and how many outlines are open.
    #[code("drawing.open")]
    #[description("an outline is not closed")]
    Open { from: String, to: String, count: usize },
    #[code("drawing.several")]
    #[description("this needs one curve, the drawing has several")]
    Several { count: usize },
    #[code("drawing.unpainted")]
    #[description("the drawing has lines only, nothing in it is filled or has a width")]
    Unpainted,
    #[code("drawing.geometry")]
    #[description("the drawing gives no such geometry")]
    Geometry {
        #[caused_by(inception)]
        #[from]
        source: GeomError,
    },
}

impl DrawingError {
    /// `count` outlines are open, with the smallest gap between two points.
    pub(crate) fn gap(from: Point2, to: Point2, count: usize) -> DrawingError {
        let mm = |p: Point2| format!("({}, {})", millimetres(p.x.0), millimetres(p.y.0));
        DrawingError::open(mm(from), mm(to), count)
    }
    /// Whether the name of a layer or a block is at fault, not the drawing.
    pub fn is_missing(&self) -> bool {
        matches!(
            self.kind(),
            DrawingErrorKind::NoLayer { .. } | DrawingErrorKind::NoBlock { .. }
        )
    }

    pub fn message(&self) -> String {
        let among = |known: &str| match known {
            "" => "it has none".to_owned(),
            known => format!("it has {known}"),
        };
        match self.kind() {
            DrawingErrorKind::Unreadable { what }
            | DrawingErrorKind::TooLarge { what }
            | DrawingErrorKind::Settings { what } => what.clone(),
            DrawingErrorKind::NoLayer { name, known } => {
                format!("the drawing has no layer `{name}`; {}", among(known))
            }
            DrawingErrorKind::NoBlock { name, known } => {
                format!("the drawing has no block `{name}`; {}", among(known))
            }
            DrawingErrorKind::Empty { notes } if !notes.is_empty() => {
                format!("nothing is drawn there ({notes})")
            }
            DrawingErrorKind::Open { from, to, count } => {
                let others = match count {
                    1 => String::new(),
                    n => format!("; {n} outlines are open"),
                };
                format!("an outline has a gap between {from} and {to} mm{others}")
            }
            DrawingErrorKind::Several { count } => {
                format!("this needs one curve, the drawing has {count}; choose a layer with one")
            }
            DrawingErrorKind::Geometry { source } => source.description().to_owned(),
            _ => self.description().to_owned(),
        }
    }
}

/// All digits of a length in millimetres, without zeros at the end.
fn millimetres(nm: i64) -> String {
    let sign = if nm < 0 { "-" } else { "" };
    let nm = nm.unsigned_abs();
    let text = format!("{sign}{}.{:06}", nm / 1_000_000, nm % 1_000_000);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}
