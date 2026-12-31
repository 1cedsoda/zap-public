//! Token and node kinds of the syntax tree, its keywords, and the rowan language binding.

macro_rules! kinds {
    ($($(#[$meta:meta])* $kind:ident),* $(,)?) => {
        /// Kind of a token or node. Tokens and nodes share one enum, as rowan requires.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr(u16)]
        #[allow(non_camel_case_types)]
        pub enum SyntaxKind {
            $($(#[$meta])* $kind),*
        }

        impl SyntaxKind {
            /// Every kind, in declaration order; the position is the raw value.
            pub const ALL: &'static [SyntaxKind] = &[$(SyntaxKind::$kind),*];
        }
    };
}

macro_rules! keywords {
    ($($word:literal $kind:ident),* $(,)?) => {
        impl SyntaxKind {
            /// The hard keywords (spec section 2.2) with their kinds.
            pub const KEYWORDS: &'static [(&'static str, SyntaxKind)] = &[$(($word, SyntaxKind::$kind)),*];

            /// The hard keyword spelled `text`.
            pub fn keyword(text: &str) -> Option<SyntaxKind> {
                match text {
                    $($word => Some(SyntaxKind::$kind),)*
                    _ => None,
                }
            }

            pub fn is_keyword(self) -> bool {
                matches!(self, $(SyntaxKind::$kind)|*)
            }
        }
    };
}

kinds! {
    // Trivia and special tokens.
    WHITESPACE,
    COMMENT,
    DOC_COMMENT,
    /// A character that starts no token; always reported by the lexer.
    UNKNOWN,
    EOF,

    // Literals and names.
    /// A name or a contextual word.
    IDENT,
    NUMBER,
    /// A number and a unit suffix, glued or spaced: `10kΩ`, `4.7 uF`, `25%`.
    QUANTITY,
    DATE,
    /// A string without interpolation, or one that is not closed.
    STRING,
    /// `"text {`: the start of a string with interpolation.
    STRING_START,
    /// `} text {` between two interpolated expressions.
    STRING_MIDDLE,
    /// `} text"`.
    STRING_END,

    // Punctuation.
    L_PAREN,
    R_PAREN,
    L_BRACK,
    R_BRACK,
    L_BRACE,
    R_BRACE,
    COMMA,
    SEMI,
    COLON,
    COLON2,
    DOT,
    DOT2,
    EQ,
    EQ2,
    NEQ,
    LT,
    LTE,
    GT,
    GTE,
    PLUS,
    MINUS,
    STAR,
    SLASH,
    CARET,
    AMP,
    PIPE,
    /// `±` or `+-`.
    PLUS_MINUS,
    PERCENT,
    FAT_ARROW,
    THIN_ARROW,
    BI_ARROW,
    HASH,
    AT,

    // Hard keywords.
    USE_KW,
    LET_KW,
    PORT_KW,
    NET_KW,
    CONNECT_KW,
    ASSERT_KW,
    WHEN_KW,
    MATCH_KW,
    WITH_KW,
    DEFAULT_KW,
    OVERRIDE_KW,
    TRANSFORM_KW,
    MOVED_KW,
    GEN_KW,
    IF_KW,
    THEN_KW,
    ELSE_KW,
    FOR_KW,
    IN_KW,
    WHERE_KW,
    AND_KW,
    OR_KW,
    NOT_KW,
    TRUE_KW,
    FALSE_KW,
    NC_KW,
    BECAUSE_KW,
    PREFER_KW,
    IS_KW,
    CAN_KW,
    FN_KW,
    STRUCT_KW,
    ENUM_KW,
    INTERFACE_KW,
    CONNECTION_KW,
    MEANING_KW,
    TYPE_KW,

    // Nodes: the file and recovery.
    SOURCE_FILE,
    /// Text the parser could not place; a diagnostic points at it.
    ERROR,

    // Nodes: declarations.
    USE,
    USE_LIST,
    /// Any module of any kind: `module A(..) { .. }`, `component B = A with { .. }`.
    MODULE,
    /// `extern` before a `MODULE` or an `FN`.
    EXTERN,
    KIND_DECL,
    /// `facets: [..]` in a `KIND_DECL`.
    KIND_PROPERTY,
    STRUCT,
    /// `fact(layout)` before `struct`.
    FACT_MARKER,
    FIELD_LIST,
    FIELD_DEF,
    ENUM,
    VARIANT_LIST,
    VARIANT,
    TYPE_ALIAS,
    INTERFACE,
    CONNECTION,
    MEMBER_LIST,
    /// `field speed: Frequency = ..`, `across voltage: Voltage`, or `d: DiffPair` in an interface.
    MEMBER_DEF,
    MEANING,
    MEANING_BODY,
    /// `sda: OpenDrain { .. }` in the body of a meaning.
    MEANING_MEMBER,
    EXCLUSIVE,
    PAIRS,
    PAIR,
    DIM,
    UNIT,
    /// `offset 273.15` or `prefixes Si` of a `UNIT`.
    UNIT_CLAUSE,
    PREFIXES,
    FN,

    // Nodes: statements.
    PORT,
    /// `port ..inner`.
    PORT_ALL,
    NET,
    LET,
    CONNECT,
    ASSERT,
    OUT,
    WHEN,
    WITH,
    DEFAULT,
    OVERRIDE,
    /// `override disconnect(a, b)`.
    DISCONNECT,
    TRANSFORM,
    MOVED,
    GEN,
    IF,
    FOR,
    BINDING,
    /// `root: Main()` in the body of a kind whose body is a record.
    ENTRY,
    /// `pin.vin = "Input"` in a table.
    TEXT_ENTRY,
    TEXT_KEY,
    /// `a = b`.
    RELATION,
    EXPR_STMT,

    // Nodes: parts of declarations.
    BLOCK,
    TABLE,
    PARAM_LIST,
    PARAM,
    GENERICS,
    RET_TYPE,
    EXTENDS_CLAUSE,
    FOR_CLAUSE,
    FACETS_CLAUSE,
    /// `through anode -> cathode`: the way a chain goes through the module.
    THROUGH_CLAUSE,
    TITLE_CLAUSE,
    IS_CLAUSE,
    CAN_CLAUSE,
    FROM_CLAUSE,
    /// `Clock + OpenDrain`.
    MEANINGS,
    /// `I2C(1).sda`.
    MEANING_REF,

    // Nodes: types.
    PATH_TYPE,
    TYPE_ARGS,
    LIST_TYPE,
    MAP_TYPE,
    TUPLE_TYPE,
    FN_TYPE,
    MODULE_TYPE,
    /// `ports: [a: Net]` or `kind: symbol` in a `MODULE_TYPE`.
    SIGNATURE_PART,
    SIGNATURE_ITEM,

    // Nodes: expressions.
    LITERAL,
    /// A string with interpolation: string pieces and expressions in turn.
    STRING_EXPR,
    NAME_EXPR,
    PAREN_EXPR,
    TUPLE_EXPR,
    LIST_EXPR,
    /// `{ .. }`: a value of its own, a port block, a map.
    RECORD,
    RECORD_ENTRY,
    /// `Name { .. }` and `M(..) { .. }`.
    RECORD_EXPR,
    CALL_EXPR,
    ARG_LIST,
    ARG,
    INDEX_EXPR,
    INDEX_LIST,
    MEMBER_EXPR,
    WITH_EXPR,
    /// `c#place@t`.
    FACT_EXPR,
    OF_EXPR,
    /// `-x`, `not x`, `>= x`, `<= x`.
    PREFIX_EXPR,
    BINARY_EXPR,
    /// `x +5% -10%`.
    TOLERANCE_EXPR,
    PREFER_EXPR,
    BECAUSE_EXPR,
    WHERE_EXPR,
    IS_EXPR,
    IF_EXPR,
    MATCH_EXPR,
    ARM_LIST,
    ARM,
    LAMBDA,
    LAMBDA_PARAMS,
    LAMBDA_PARAM,
    SKETCH_EXPR,
    /// `*` in an index or argument list.
    WILDCARD_EXPR,

    // Nodes: patterns.
    WILDCARD_PAT,
    REST_PAT,
    LITERAL_PAT,
    TUPLE_PAT,
    /// `x`, `A::B`, `led[a, b]`.
    NAME_PAT,
    /// `Bench(v)`.
    CALL_PAT,
    /// `Mains { v, .. }`.
    RECORD_PAT,
    PAT_FIELD,
    OR_PAT,
}

keywords! {
    "use" USE_KW, "let" LET_KW, "port" PORT_KW, "net" NET_KW, "connect" CONNECT_KW, "assert" ASSERT_KW,
    "when" WHEN_KW, "match" MATCH_KW, "with" WITH_KW, "default" DEFAULT_KW, "override" OVERRIDE_KW,
    "transform" TRANSFORM_KW, "moved" MOVED_KW, "gen" GEN_KW, "if" IF_KW, "then" THEN_KW, "else" ELSE_KW,
    "for" FOR_KW, "in" IN_KW, "where" WHERE_KW, "and" AND_KW, "or" OR_KW, "not" NOT_KW, "true" TRUE_KW,
    "false" FALSE_KW, "nc" NC_KW, "because" BECAUSE_KW, "prefer" PREFER_KW, "is" IS_KW, "can" CAN_KW,
    "fn" FN_KW, "struct" STRUCT_KW, "enum" ENUM_KW, "interface" INTERFACE_KW, "connection" CONNECTION_KW,
    "meaning" MEANING_KW, "type" TYPE_KW,
}

/// Words that are keywords only where the grammar expects them (spec section 2.2). They stay `IDENT` tokens and
/// never become a unit suffix that is separated from its number by a space.
pub const CONTEXTUAL: &[&str] = &[
    "out",
    "kind",
    "extern",
    "dim",
    "unit",
    "prefixes",
    "sketch",
    "title",
    "sealed",
    "ambient",
    "resolved",
    "key",
    "exclusive",
    "pairs",
    "fact",
    "of",
    "from",
    "extends",
    "field",
    "across",
    "through",
    "offset",
    "disconnect",
];

impl SyntaxKind {
    /// The kind with raw value `raw`; unknown values map to `ERROR`.
    pub fn from_raw(raw: u16) -> SyntaxKind {
        SyntaxKind::ALL
            .get(usize::from(raw))
            .copied()
            .unwrap_or(SyntaxKind::ERROR)
    }

    pub fn is_trivia(self) -> bool {
        matches!(
            self,
            SyntaxKind::WHITESPACE | SyntaxKind::COMMENT | SyntaxKind::DOC_COMMENT
        )
    }

    pub fn is_comment(self) -> bool {
        matches!(self, SyntaxKind::COMMENT | SyntaxKind::DOC_COMMENT)
    }

    /// A word: a name, a contextual word or a hard keyword.
    pub fn is_word(self) -> bool {
        self == SyntaxKind::IDENT || self.is_keyword()
    }
}

/// The rowan language tag of Zap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Zap {}

impl rowan::Language for Zap {
    type Kind = SyntaxKind;

    fn kind_from_raw(raw: rowan::SyntaxKind) -> SyntaxKind {
        SyntaxKind::from_raw(raw.0)
    }

    fn kind_to_raw(kind: SyntaxKind) -> rowan::SyntaxKind {
        rowan::SyntaxKind(kind as u16)
    }
}

pub type SyntaxNode = rowan::SyntaxNode<Zap>;
pub type SyntaxToken = rowan::SyntaxToken<Zap>;
pub type SyntaxElement = rowan::SyntaxElement<Zap>;
