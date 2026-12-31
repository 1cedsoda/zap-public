/// Text for people (spec section 15).

enum Lang { en, zh, de, fr, ja }

/// `args` fill the `{placeholders}` of the text that is shown.
struct Text { key: Option<String> = None, source: String = "", inline: {Lang: String} = {}, args: {String: String} = {} }

/// A key of the translation tables. A named argument that is a language is an inline translation, every other one
/// fills a placeholder.
extern fn tr(key: String, ..args: {String: Any}) -> Text from kernel

/// A text in the project's source language with inline translations.
fn text(source: String, ..inline: {Lang: String}) -> Text { Text { source, inline } }
