// The part of the lexis of Zap 0.4 that needs more than one token of context (spec/spec.md, section 2):
//
// - A line end ends a statement or an entry. The grammar takes `_newline` only where one may end, so line ends in
//   brackets and after operators mean nothing. A line that starts with `.member`, `then` or `else` goes on.
// - `{` after a condition or a header opens the body; elsewhere after a name or call it opens a record.
// - `10 kΩ` is one token, `10 of` is not.
// - Contextual words are keywords only in front of what follows them in a statement, and any word directly
//   before `:` is a label. These are the lookaheads of `zap_syntax::parser::grammar`.
//
// The scanner keeps no state.

#include "tree_sitter/parser.h"

#include <string.h>

// The order is that of `externals` in grammar.js.
enum TokenType {
    NEWLINE,
    BLOCK_OPEN,
    BRACE_OPEN,
    RECORD_OPEN,
    NUMBER,
    QUANTITY,
    DATE,
    TOLERANCE_SIGN,
    LABEL,
    SHORTHAND,
    OUT,
    KIND,
    EXTERN,
    DIM,
    UNIT,
    PREFIXES,
    SKETCH,
    TITLE,
    SEALED,
    AMBIENT,
    RESOLVED,
    KEY,
    EXCLUSIVE,
    PAIRS,
    FACT,
    OF,
    FROM,
    EXTENDS,
    FIELD,
    ACROSS,
    THROUGH,
    OFFSET,
    DISCONNECT,
    MODULE,
    TEXT_KEY,
    ERROR_SENTINEL,
};

static const char *const KEYWORDS[] = {
    "use",     "let",      "port",      "net",   "connect", "assert", "when",      "match",      "with",    "default",
    "override", "transform", "moved",   "gen",   "if",      "then",   "else",      "for",        "in",      "where",
    "and",     "or",       "not",       "true",  "false",   "nc",     "because",   "prefer",     "is",      "can",
    "fn",      "struct",   "enum",      "interface", "connection", "meaning", "type",
};

// In the order of `enum TokenType`, from `OUT` on.
static const char *const CONTEXTUAL[] = {
    "out",       "kind",  "extern", "dim", "unit", "prefixes", "sketch", "title",  "sealed",  "ambient", "resolved",   "key",
    "exclusive", "pairs", "fact",   "of",  "from", "extends",  "field",  "across", "through", "offset",  "disconnect",
};

#define COUNT(list) (sizeof(list) / sizeof((list)[0]))
// Longer than every keyword and contextual word.
#define WORD_SIZE 16

typedef struct {
    char text[WORD_SIZE];
} Word;

static bool is_space(int32_t c) {
    return (c >= 0x09 && c <= 0x0D) || c == ' ' || c == 0x85 || c == 0xA0 || c == 0x1680 ||
           (c >= 0x2000 && c <= 0x200A) || c == 0x2028 || c == 0x2029 || c == 0x202F || c == 0x205F || c == 0x3000;
}

static bool is_digit(int32_t c) { return c >= '0' && c <= '9'; }

// Beyond ASCII every character but white space and `±` counts as a letter: the C library's classification depends on
// the locale, and the grammar's own token for names is exact.
static bool is_name_start(int32_t c) {
    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_' || (c > 0x7F && c != 0xB1 && !is_space(c));
}

static bool is_name_continue(int32_t c) { return is_name_start(c) || is_digit(c); }

static void advance(TSLexer *lexer) { lexer->advance(lexer, false); }

// Reads a word; one that is too long or not ASCII is left empty, since it equals no keyword.
static Word read_word(TSLexer *lexer) {
    Word word = {{0}};
    size_t length = 0;
    bool plain = true;
    while (is_name_continue(lexer->lookahead)) {
        if (length + 1 < WORD_SIZE && lexer->lookahead < 0x80) {
            word.text[length++] = (char)lexer->lookahead;
        } else {
            plain = false;
        }
        advance(lexer);
    }
    if (!plain) memset(word.text, 0, WORD_SIZE);
    return word;
}

static bool equals(const Word *word, const char *text) { return strcmp(word->text, text) == 0; }

static bool is_keyword(const Word *word) {
    for (size_t i = 0; i < COUNT(KEYWORDS); i++) {
        if (equals(word, KEYWORDS[i])) return true;
    }
    return false;
}

static bool is_contextual(const Word *word) {
    for (size_t i = 0; i < COUNT(CONTEXTUAL); i++) {
        if (equals(word, CONTEXTUAL[i])) return true;
    }
    return false;
}

// Moves behind white space and comments and returns the character there. A `/` that starts no comment is consumed.
static int32_t peek(TSLexer *lexer, bool *new_line) {
    for (;;) {
        int32_t c = lexer->lookahead;
        if (lexer->eof(lexer)) return 0;
        if (is_space(c)) {
            if (c == '\n') *new_line = true;
            advance(lexer);
        } else if (c == '/') {
            advance(lexer);
            if (lexer->lookahead != '/') return '/';
            while (!lexer->eof(lexer) && lexer->lookahead != '\n') advance(lexer);
        } else {
            return c;
        }
    }
}

// At `:` that is no `::`.
static bool at_colon(TSLexer *lexer) {
    if (lexer->lookahead != ':') return false;
    advance(lexer);
    return lexer->lookahead != ':';
}

// Whether the line that starts here goes on with the statement before it, or with the separator behind that.
static bool continues(TSLexer *lexer) {
    bool new_line = false;
    int32_t c = peek(lexer, &new_line);
    if (c == 0 || c == '}' || c == ',' || c == ';') return true;
    if (c == '.') {
        advance(lexer);
        return lexer->lookahead != '.';
    }
    if (c != 't' && c != 'e') return false;
    Word word = read_word(lexer);
    if (!equals(&word, "then") && !equals(&word, "else")) return false;
    peek(lexer, &new_line);
    return !at_colon(lexer);
}

static bool found(TSLexer *lexer, enum TokenType type) {
    lexer->result_symbol = (TSSymbol)type;
    return true;
}

static void digits(TSLexer *lexer) {
    while (is_digit(lexer->lookahead) || lexer->lookahead == '_') advance(lexer);
}

// `-MM-DD` behind four digits, not followed by a name character or `.`.
static bool rest_of_date(TSLexer *lexer) {
    for (int i = 0; i < 6; i++) {
        bool fits = i % 3 == 0 ? lexer->lookahead == '-' : is_digit(lexer->lookahead);
        if (!fits) return false;
        advance(lexer);
    }
    return !is_name_continue(lexer->lookahead) && lexer->lookahead != '.';
}

static void mark(TSLexer *lexer, bool take) {
    if (take) lexer->mark_end(lexer);
}

// A number, a quantity or a date; the lexer stands at its first digit. Without `take` the end of the token
// stays where it is.
static enum TokenType number(TSLexer *lexer, bool take) {
    int length = 0;
    while (is_digit(lexer->lookahead)) {
        length++;
        advance(lexer);
    }
    mark(lexer, take);
    if (length == 4 && lexer->lookahead == '-') {
        if (!rest_of_date(lexer)) return NUMBER;
        mark(lexer, take);
        return DATE;
    }
    digits(lexer);
    mark(lexer, take);
    if (lexer->lookahead == '.') {
        advance(lexer);
        if (!is_digit(lexer->lookahead)) return NUMBER;
        digits(lexer);
        mark(lexer, take);
    }
    if (lexer->lookahead == 'e' || lexer->lookahead == 'E') {
        advance(lexer);
        // Without digits behind it the `e` starts a suffix.
        mark(lexer, take);
        if (lexer->lookahead == '+' || lexer->lookahead == '-') {
            advance(lexer);
            if (!is_digit(lexer->lookahead)) return QUANTITY;
        }
        if (!is_digit(lexer->lookahead)) {
            read_word(lexer);
            mark(lexer, take);
            return QUANTITY;
        }
        digits(lexer);
        mark(lexer, take);
    }
    if (lexer->lookahead == '%') {
        advance(lexer);
        mark(lexer, take);
        return QUANTITY;
    }
    if (is_name_start(lexer->lookahead)) {
        read_word(lexer);
        mark(lexer, take);
        return QUANTITY;
    }
    if (lexer->lookahead != ' ' && lexer->lookahead != '\t') return NUMBER;
    while (lexer->lookahead == ' ' || lexer->lookahead == '\t') advance(lexer);
    if (lexer->lookahead == '%') {
        advance(lexer);
        mark(lexer, take);
        return QUANTITY;
    }
    if (!is_name_start(lexer->lookahead)) return NUMBER;
    Word word = read_word(lexer);
    if (is_keyword(&word) || is_contextual(&word) || lexer->lookahead == '(' || lexer->lookahead == ':') return NUMBER;
    mark(lexer, take);
    return QUANTITY;
}

// Whether the contextual word `type` is a keyword in front of what follows; the lexer stands directly behind it.
static bool introduces(TSLexer *lexer, enum TokenType type) {
    bool new_line = false;
    int32_t c = peek(lexer, &new_line);
    switch (type) {
        case TITLE:
        case FROM:
        case EXTENDS:
        case OFFSET:
            return true;
        case SKETCH:
            return c == '{';
        case DISCONNECT:
            return c == '(';
        case EXCLUSIVE:
            return c == '[' && !new_line;
        case UNIT:
            if (c == '%') return !new_line;
            break;
        case AMBIENT:
        case RESOLVED:
        case KEY:
            if (c != '.') return is_name_start(c);
            advance(lexer);
            return lexer->lookahead == '.';
        case FACT: {
            if (c != '(') return false;
            advance(lexer);
            if (!is_name_start(peek(lexer, &new_line))) return false;
            read_word(lexer);
            if (peek(lexer, &new_line) != ')') return false;
            advance(lexer);
            peek(lexer, &new_line);
            Word word = read_word(lexer);
            return equals(&word, "struct");
        }
        default:
            break;
    }
    // The others stand in front of a name.
    if (!is_name_start(c)) return false;
    Word next = read_word(lexer);
    switch (type) {
        case OF:
        case FIELD:
        case ACROSS:
        case THROUGH:
            return !is_keyword(&next);
        case SEALED:
            return !new_line && equals(&next, "let");
        case EXTERN:
            return !new_line && (equals(&next, "fn") || !is_keyword(&next));
        case OUT:
            if (new_line || is_keyword(&next)) return false;
            peek(lexer, &new_line);
            return at_colon(lexer);
        default:
            return !new_line && !is_keyword(&next);
    }
}

// Whether `.word`s and a `=` follow, as behind the first word of the key of a text.
static bool in_text_key(TSLexer *lexer) {
    bool new_line = false;
    for (;;) {
        int32_t c = peek(lexer, &new_line);
        if (c != '.' && c != '=') return false;
        advance(lexer);
        if (c == '=') return lexer->lookahead != '=' && lexer->lookahead != '>';
        if (!is_name_start(peek(lexer, &new_line))) return false;
        read_word(lexer);
    }
}

static bool word(TSLexer *lexer, const bool *valid) {
    Word word = read_word(lexer);
    lexer->mark_end(lexer);
    if (valid[MODULE] && equals(&word, "module") && lexer->lookahead == '(') return found(lexer, MODULE);
    if (valid[TEXT_KEY]) return in_text_key(lexer) && found(lexer, TEXT_KEY);
    if (valid[LABEL] || valid[SHORTHAND]) {
        // One of these is valid at the start of an entry, a field, a parameter or an argument. Looking ahead cannot be
        // taken back, so the only contextual words there are tested along the way.
        enum TokenType type = ERROR_SENTINEL;
        for (int t = AMBIENT; t <= KEY; t++) {
            if (valid[t] && equals(&word, CONTEXTUAL[t - OUT])) type = (enum TokenType)t;
        }
        if (valid[SKETCH] && equals(&word, "sketch")) type = SKETCH;
        bool new_line = false;
        int32_t c = peek(lexer, &new_line);
        if (c == ':') {
            advance(lexer);
            return valid[LABEL] && lexer->lookahead != ':' && found(lexer, LABEL);
        }
        if (type == SKETCH) return c == '{' && found(lexer, SKETCH);
        if (type != ERROR_SENTINEL) {
            if (c == '.') {
                advance(lexer);
                return lexer->lookahead == '.' && found(lexer, type);
            }
            return is_name_start(c) && found(lexer, type);
        }
        bool value = equals(&word, "true") || equals(&word, "false") || equals(&word, "nc");
        return valid[SHORTHAND] && (c == ',' || c == ';' || c == '}') && is_keyword(&word) && !value &&
               found(lexer, SHORTHAND);
    }
    for (size_t i = 0; i < COUNT(CONTEXTUAL); i++) {
        enum TokenType type = (enum TokenType)(OUT + i);
        if (valid[type] && equals(&word, CONTEXTUAL[i])) return introduces(lexer, type) && found(lexer, type);
    }
    return false;
}

void *tree_sitter_zap_external_scanner_create(void) { return NULL; }

void tree_sitter_zap_external_scanner_destroy(void *payload) { (void)payload; }

unsigned tree_sitter_zap_external_scanner_serialize(void *payload, char *buffer) {
    (void)payload;
    (void)buffer;
    return 0;
}

void tree_sitter_zap_external_scanner_deserialize(void *payload, const char *buffer, unsigned length) {
    (void)payload;
    (void)buffer;
    (void)length;
}

bool tree_sitter_zap_external_scanner_scan(void *payload, TSLexer *lexer, const bool *valid) {
    (void)payload;
    // In error recovery every token is valid.
    bool recovering = valid[ERROR_SENTINEL];
    bool spaced = false;
    bool new_line = false;
    while (is_space(lexer->lookahead)) {
        if (lexer->lookahead == '\n') new_line = true;
        spaced = true;
        lexer->advance(lexer, true);
    }
    if (new_line && valid[NEWLINE]) {
        lexer->mark_end(lexer);
        return !continues(lexer) && found(lexer, NEWLINE);
    }
    int32_t c = lexer->lookahead;
    if (c == '{') {
        enum TokenType type = valid[BLOCK_OPEN]    ? BLOCK_OPEN
                              : valid[BRACE_OPEN]  ? BRACE_OPEN
                              : valid[RECORD_OPEN] ? RECORD_OPEN
                                                   : ERROR_SENTINEL;
        if (type == ERROR_SENTINEL) return false;
        advance(lexer);
        lexer->mark_end(lexer);
        return found(lexer, type);
    }
    if (is_digit(c)) {
        return (valid[NUMBER] || valid[QUANTITY] || valid[DATE]) && found(lexer, number(lexer, true));
    }
    if (recovering) return false;
    if ((c == '+' || c == '-') && valid[TOLERANCE_SIGN] && spaced) {
        advance(lexer);
        lexer->mark_end(lexer);
        return is_digit(lexer->lookahead) && number(lexer, false) == QUANTITY && found(lexer, TOLERANCE_SIGN);
    }
    return is_name_start(c) && word(lexer, valid);
}
