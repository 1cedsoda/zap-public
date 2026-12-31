//! The syntax tree of a file as plain data: what the compiler reads.
//!
//! It follows the kernel, not the spelling: parentheses are gone, `x in e` as a statement is a [`Relation`], a port
//! block, a map, a struct value and a net body are one [`Record`], and every use of std (a fact, a purpose, a relation
//! of the layout) is an ordinary call. Every expression has an [`ExprId`], dense per file, under which the type checker
//! records its type and meaning; every declared or used name is an [`Ident`] with its span.
//!
//! Text with syntax errors lowers too: what is missing is [`ExprKind::Error`] or [`TypeKind::Error`], and the
//! statement around it is marked [`Stmt::broken`].

use zap_base::diag::{FileId, Span};

use super::NodePtr;
pub use super::lower::lower;

#[cfg(test)]
mod tests;

/// An expression of a file: its position in lowering order, `0..File::expr_count`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExprId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

/// `a::b::c`, never empty in a statement that is not broken.
pub type Path = Vec<Ident>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub file: FileId,
    pub stmts: Vec<Stmt>,
    /// Expression ids are below this number.
    pub expr_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stmt {
    /// The node in the lossless tree, for tools that write the statement back.
    pub node: NodePtr,
    /// From the first to the last token, without comments above.
    pub span: Span,
    /// A syntax error lies inside; nothing else is reported about this statement.
    pub broken: bool,
    /// The text of the `///` lines above, without the slashes.
    pub doc: Option<String>,
    pub kind: StmtKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StmtKind {
    // Declarations.
    Use(Use),
    Module(Box<Module>),
    Kind(KindDecl),
    Struct(Struct),
    Enum(Enum),
    Alias(Alias),
    Interface(Interface),
    Connection(Connection),
    Meaning(Meaning),
    Exclusive(Vec<MeaningRef>),
    Pairs(Vec<(Ident, Ident)>),
    /// `value` is absent for a base dimension.
    Dim {
        name: Ident,
        value: Option<Expr>,
    },
    Unit(Unit),
    Prefixes {
        name: Ident,
        value: Expr,
    },
    Fn(Fn),

    // Statements of a body.
    Port(Port),
    /// `port ..inner`.
    PortAll(Expr),
    Net(Net),
    Let(Let),
    /// `connect a, b, ..`: one net.
    Connect(Vec<Expr>),
    /// `connect a -> r -> b`: through the parts in the middle.
    Chain(Vec<Expr>),
    Assert(Expr),
    Out(Out),
    When {
        condition: Expr,
        body: Vec<Stmt>,
    },
    With {
        name: Ident,
        value: Expr,
        /// Without a block the binding holds in the enclosing body.
        body: Option<Vec<Stmt>>,
    },
    /// `default M(args) where c`.
    Default {
        call: Expr,
        filter: Option<Expr>,
    },
    Override {
        target: Expr,
        change: Change,
    },
    /// `override disconnect(a, b)`.
    Disconnect(Vec<Arg>),
    Transform {
        target: Expr,
        function: Expr,
    },
    Moved {
        old: Expr,
        new: Expr,
    },
    /// `root: Main()` in a body that is a record.
    Entry {
        name: Ident,
        value: Expr,
    },
    /// `pin.vin = "Input"` in a table.
    Text {
        key: TextKey,
        value: Expr,
    },
    Relation(Relation),
    /// A call that states facts, a `match`, the result of a `fn`.
    Expr(Expr),

    // Code mode.
    Gen(Vec<Stmt>),
    If {
        condition: Expr,
        then: Vec<Stmt>,
        otherwise: Vec<Stmt>,
    },
    For {
        bindings: Vec<ForBinding>,
        body: Vec<Stmt>,
    },

    /// A statement the parser could not read.
    Error,
}

/// What an `override` does with its target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Set(Record),
    Replace(Expr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RelationOp {
    /// `=`: narrows both sides.
    Equal,
    /// `in`: narrows the left side.
    In,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relation {
    pub left: Expr,
    pub op: RelationOp,
    pub right: Expr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForBinding {
    pub pattern: Pattern,
    pub over: Expr,
    pub filter: Option<Expr>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextKey {
    pub text: String,
    pub span: Span,
    /// The key is a source text in quotes.
    pub quoted: bool,
}

// ---- declarations -------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub root: UseRoot,
    /// All segments before the imported names.
    pub path: Path,
    pub names: UseNames,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseRoot {
    /// `std::..`, `project::..` or a dependency.
    Named,
    /// `./` is 0, `../` 1, `../../` 2.
    Relative(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UseNames {
    /// `a::*`, with the span of the star.
    All(Span),
    /// `a::{b, c}` and `a::b`.
    List(Vec<Ident>),
}

/// A module of any kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub external: bool,
    pub kind: Ident,
    pub name: Ident,
    /// `Zh: zh`.
    pub language: Option<Ident>,
    /// Absent without parentheses.
    pub params: Option<Vec<Param>>,
    pub extends: Option<Expr>,
    pub subject: Option<Expr>,
    pub facets: Option<Vec<Ident>>,
    /// `through a -> b`: the port a chain enters by and the one it leaves by.
    pub through: Option<(Ident, Ident)>,
    pub title: Option<Expr>,
    pub is: Vec<MeaningRef>,
    pub from: Option<Expr>,
    pub body: ModuleBody,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModuleBody {
    None,
    Block(Vec<Stmt>),
    /// The body of a module with a language: text entries.
    Table(Vec<Stmt>),
    /// `= M with { .. }`.
    Derived(Expr),
}

impl ModuleBody {
    pub fn stmts(&self) -> &[Stmt] {
        match self {
            ModuleBody::Block(stmts) | ModuleBody::Table(stmts) => stmts,
            ModuleBody::None | ModuleBody::Derived(_) => &[],
        }
    }
}

/// A parameter of a module, function, interface, meaning or variant; also a field of a struct.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    /// Absent for the positional data of a variant.
    pub name: Option<Ident>,
    pub ty: TypeExpr,
    pub default: Option<Expr>,
    pub ambient: bool,
    pub resolved: bool,
    pub key: bool,
    pub rest: bool,
    pub span: Span,
    pub doc: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindDecl {
    pub name: Ident,
    pub properties: Vec<(Ident, Expr)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Struct {
    /// `fact(layout)`.
    pub fact: Option<Ident>,
    pub name: Ident,
    pub generics: Vec<Ident>,
    pub fields: Vec<Param>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enum {
    pub name: Ident,
    pub generics: Vec<Ident>,
    pub variants: Vec<Variant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    pub name: Ident,
    pub data: VariantData,
    pub doc: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VariantData {
    None,
    /// `Bench(Voltage)`, `pack(cells: Int)`.
    Call(Vec<Param>),
    /// `Mains { v: Voltage }`.
    Record(Vec<Param>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alias {
    pub name: Ident,
    pub generics: Vec<Ident>,
    pub ty: TypeExpr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub name: Ident,
    pub params: Vec<Param>,
    /// `Net`, `Relation` and [`InterfaceMember`]s.
    pub nets: Vec<Net>,
    pub members: Vec<InterfaceMember>,
    pub relations: Vec<Relation>,
}

/// `field speed: Frequency = ..` or `d: DiffPair is ..`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterfaceMember {
    pub is_field: bool,
    pub name: Ident,
    pub ty: TypeExpr,
    pub attach: Attach,
    pub default: Option<Expr>,
    pub doc: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub name: Ident,
    pub medium: Option<Ident>,
    pub fields: Vec<ConnectionField>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FieldRole {
    Across,
    Through,
    Field,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionField {
    pub role: FieldRole,
    pub name: Ident,
    pub ty: TypeExpr,
    pub title: Option<Expr>,
    pub default: Option<Expr>,
    pub doc: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meaning {
    pub name: Ident,
    pub params: Vec<Param>,
    /// The meanings it implies.
    pub parents: Vec<MeaningRef>,
    pub title: Option<Expr>,
    /// `= nets where ..`.
    pub derived: Option<Expr>,
    pub members: Vec<MeaningMember>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeaningMember {
    pub name: Ident,
    pub parents: Vec<MeaningRef>,
    pub members: Vec<MeaningMember>,
    pub body: Vec<Stmt>,
}

/// `I2C(1).sda`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeaningRef {
    pub path: Path,
    pub args: Option<Vec<Arg>>,
    pub members: Vec<Ident>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// A name or `%`.
    pub name: Ident,
    pub ty: Option<TypeExpr>,
    pub value: Expr,
    pub offset: Option<Expr>,
    pub prefixes: Vec<Ident>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fn {
    pub name: Ident,
    pub generics: Vec<Ident>,
    pub params: Vec<Param>,
    pub result: Option<TypeExpr>,
    pub body: Option<Vec<Stmt>>,
    /// `extern fn .. from e`.
    pub from: Option<Expr>,
    pub external: bool,
}

// ---- body statements ----------------------------------------------------------------------------------------------

/// `is ..`, `can [..]` and `title ..`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attach {
    pub is: Vec<MeaningRef>,
    pub can: Option<Vec<MeaningRef>>,
    pub title: Option<Expr>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub name: Ident,
    pub ty: TypeExpr,
    pub attach: Attach,
    /// `= nc`.
    pub unused: bool,
    pub record: Option<Record>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Net {
    pub name: Ident,
    pub ty: Option<TypeExpr>,
    pub attach: Attach,
    pub record: Option<Record>,
    pub doc: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Let {
    pub sealed: bool,
    pub pattern: Pattern,
    pub ty: Option<TypeExpr>,
    pub value: Expr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Out {
    pub name: Ident,
    pub ty: TypeExpr,
    pub title: Option<Expr>,
    pub value: Option<Expr>,
}

// ---- types --------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeExpr {
    pub span: Span,
    pub kind: TypeKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeKind {
    /// `Voltage`, `Option<T>`, `SPI(n_cs: 2)`.
    Path {
        path: Path,
        types: Vec<TypeExpr>,
        args: Option<Vec<Arg>>,
    },
    List {
        element: Box<TypeExpr>,
        len: Option<Box<Expr>>,
    },
    Map {
        key: Box<MapKey>,
        value: Box<TypeExpr>,
    },
    Tuple(Vec<TypeExpr>),
    Fn {
        params: Vec<TypeExpr>,
        result: Box<TypeExpr>,
    },
    /// `module(ports: [a: Net], kind: symbol)`.
    Module(Vec<SignaturePart>),
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapKey {
    /// `{K: T}`.
    Type(TypeExpr),
    /// `{["a", "b"]: T}`, `{keys(p): T}`.
    Keys(Expr),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignaturePart {
    pub name: Ident,
    pub value: SignatureValue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignatureValue {
    Kind(Ident),
    Items(Vec<(Ident, Option<TypeExpr>)>),
}

// ---- expressions --------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expr {
    pub id: ExprId,
    pub span: Span,
    pub kind: ExprKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExprKind {
    /// The digits as written, with `_`, fraction and exponent.
    Number(String),
    /// `10kΩ`: the number and the suffix as written.
    Quantity {
        number: String,
        suffix: Ident,
    },
    Date(String),
    Bool(bool),
    Nc,
    /// A string: the value of its text pieces and the expressions between them.
    String(Vec<StringPart>),
    Name(Path),
    Tuple(Vec<Expr>),
    List(Vec<Expr>),
    Record(Record),
    /// `S { .. }`, `M(..) { .. }`: `base` is a name or a call.
    With {
        base: Box<Expr>,
        record: Record,
        /// Written with `with`: a copy with other fields.
        update: bool,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Arg>,
    },
    Index {
        base: Box<Expr>,
        keys: Vec<Expr>,
    },
    Member {
        base: Box<Expr>,
        member: Ident,
    },
    Fact(Box<FactRef>),
    /// `pins of x`.
    Of {
        query: Box<Expr>,
        of: Box<Expr>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        op_span: Span,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    /// `x +5% -10%`.
    Tolerance {
        nominal: Box<Expr>,
        plus: Box<Expr>,
        minus: Box<Expr>,
    },
    Prefer {
        value: Box<Expr>,
        wish: Box<Expr>,
    },
    Because {
        value: Box<Expr>,
        reason: Box<Expr>,
    },
    Where {
        query: Box<Expr>,
        condition: Box<Expr>,
    },
    /// `x is M + N`; without a left side it tests the element of the query.
    Is {
        value: Option<Box<Expr>>,
        meanings: Vec<MeaningRef>,
    },
    If {
        condition: Box<Expr>,
        then: Box<Expr>,
        otherwise: Box<Expr>,
    },
    Match {
        value: Box<Expr>,
        arms: Vec<Arm>,
    },
    Lambda {
        params: Vec<(Ident, Option<TypeExpr>)>,
        body: Box<Body>,
    },
    Sketch(Vec<Stmt>),
    /// `*` in an index or argument list.
    All,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StringPart {
    /// Escapes and doubled braces are resolved.
    Text(String),
    Expr(Expr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UnaryOp {
    Neg,
    Not,
    /// `>= x`.
    AtLeast,
    /// `<= x`.
    AtMost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BinaryOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    /// `a | b`.
    Union,
    /// `a .. b`.
    Range,
    /// `a ± b`.
    PlusMinus,
    Add,
    Sub,
    Mul,
    Div,
    /// `a & b`.
    Intersect,
    Pow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arg {
    pub name: Option<Ident>,
    pub value: Expr,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub span: Span,
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub span: Span,
    pub kind: EntryKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// `..e`.
    Spread(Expr),
    /// `_: nc`.
    Rest,
    /// `a: x`.
    Named { name: Ident, value: Expr },
    /// `io[0]: y`, `"axis": x`, `pwr.vcc: 1`.
    Keyed { key: Expr, value: Expr },
    /// `r.led = Diode()` in a derived module.
    Replace { target: Expr, value: Expr },
    /// `led.cathode`, or the shorthand `at`; a keyword is a name here too.
    Value(Expr),
}

/// `c#layout::place@t(b: u)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FactRef {
    pub instance: Option<Expr>,
    pub facet: Option<Ident>,
    pub name: Ident,
    pub site: Option<Site>,
    /// Key arguments.
    pub keys: Vec<Arg>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Site {
    Path(Expr),
    List(Vec<Expr>),
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arm {
    pub pattern: Pattern,
    pub body: Body,
    pub span: Span,
}

/// What stands behind `=>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    Expr(Expr),
    Block(Vec<Stmt>),
}

// ---- patterns -----------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub span: Span,
    pub kind: PatternKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatternKind {
    Wildcard,
    /// `..`.
    Rest,
    Literal(Expr),
    Tuple(Vec<Pattern>),
    /// A binding, or a variant without data; which one, the type decides.
    Name(Path),
    /// `led[a, b]`: a binding with keys, only in a `let` of code mode.
    Indexed {
        name: Ident,
        keys: Vec<Expr>,
    },
    Call {
        path: Path,
        fields: Vec<PatternField>,
    },
    Record {
        path: Path,
        fields: Vec<PatternField>,
        /// `..` stands for the fields left out.
        rest: bool,
    },
    Or(Vec<Pattern>),
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternField {
    pub name: Option<Ident>,
    /// `{ v }` binds `v`.
    pub pattern: Pattern,
}

impl Expr {
    /// The name of an expression that is one plain name.
    pub fn as_name(&self) -> Option<&Ident> {
        match &self.kind {
            ExprKind::Name(path) => match path.as_slice() {
                [one] => Some(one),
                _ => None,
            },
            _ => None,
        }
    }

    /// Calls `f` for every direct part that is an expression (not those of statements in a block).
    pub fn for_each_child<'a>(&'a self, f: &mut dyn FnMut(&'a Expr)) {
        fn args<'a>(args: &'a [Arg], f: &mut dyn FnMut(&'a Expr)) {
            args.iter().for_each(|a| f(&a.value));
        }
        fn record<'a>(record: &'a Record, f: &mut dyn FnMut(&'a Expr)) {
            for entry in &record.entries {
                match &entry.kind {
                    EntryKind::Rest => {}
                    EntryKind::Spread(e) | EntryKind::Value(e) | EntryKind::Named { value: e, .. } => f(e),
                    EntryKind::Keyed { key: a, value: b } | EntryKind::Replace { target: a, value: b } => {
                        f(a);
                        f(b);
                    }
                }
            }
        }
        match &self.kind {
            ExprKind::Number(_)
            | ExprKind::Quantity { .. }
            | ExprKind::Date(_)
            | ExprKind::Bool(_)
            | ExprKind::Nc
            | ExprKind::Name(_)
            | ExprKind::Sketch(_)
            | ExprKind::All
            | ExprKind::Error => {}
            ExprKind::String(parts) => {
                for part in parts {
                    if let StringPart::Expr(e) = part {
                        f(e);
                    }
                }
            }
            ExprKind::Tuple(items) | ExprKind::List(items) => items.iter().for_each(f),
            ExprKind::Record(r) => record(r, f),
            ExprKind::With { base, record: r, .. } => {
                f(base);
                record(r, f);
            }
            ExprKind::Call { callee, args: a } => {
                f(callee);
                args(a, f);
            }
            ExprKind::Index { base, keys } => {
                f(base);
                keys.iter().for_each(f);
            }
            ExprKind::Member { base, .. } => f(base),
            ExprKind::Fact(fact) => {
                fact.instance.iter().for_each(&mut *f);
                match &fact.site {
                    Some(Site::Path(e)) => f(e),
                    Some(Site::List(items)) => items.iter().for_each(&mut *f),
                    Some(Site::Text(_)) | None => {}
                }
                args(&fact.keys, f);
            }
            ExprKind::Of { query: a, of: b }
            | ExprKind::Binary {
                left: a, right: b, ..
            }
            | ExprKind::Prefer { value: a, wish: b }
            | ExprKind::Because { value: a, reason: b }
            | ExprKind::Where {
                query: a,
                condition: b,
            } => {
                f(a);
                f(b);
            }
            ExprKind::Unary { operand, .. } => f(operand),
            ExprKind::Tolerance {
                nominal: a,
                plus: b,
                minus: c,
            }
            | ExprKind::If {
                condition: a,
                then: b,
                otherwise: c,
            } => {
                f(a);
                f(b);
                f(c);
            }
            ExprKind::Is { value, meanings } => {
                value.iter().for_each(|v| f(v));
                for meaning in meanings {
                    meaning.args.iter().for_each(|a| args(a, f));
                }
            }
            ExprKind::Match { value, arms } => {
                f(value);
                for arm in arms {
                    if let Body::Expr(e) = &arm.body {
                        f(e);
                    }
                }
            }
            ExprKind::Lambda { body, .. } => {
                if let Body::Expr(e) = &**body {
                    f(e);
                }
            }
        }
    }
}
