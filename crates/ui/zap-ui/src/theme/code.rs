use crate::theme::{Appearance, Rgba};

/// The colours of source text by token class (`zap_syntax::highlight::Class`). They meet WCAG
/// AA (4.5:1) on `surface`, where the code view draws (checked by the tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeColors {
    pub keyword: Rgba,
    pub comment: Rgba,
    pub string: Rgba,
    /// Numbers, quantities, units and constants.
    pub number: Rgba,
    /// Types, interfaces and variants.
    pub ty: Rgba,
    pub module: Rgba,
    pub component: Rgba,
    pub port: Rgba,
    pub net: Rgba,
    pub meaning: Rgba,
    pub fact: Rgba,
    pub function: Rgba,
    pub parameter: Rgba,
    pub member: Rgba,
}

impl CodeColors {
    pub fn of(appearance: Appearance) -> CodeColors {
        match appearance {
            Appearance::Light => CodeColors {
                keyword: Rgba::hex(0x1d55c4),
                comment: Rgba::hex(0x5a6170),
                string: Rgba::hex(0x17713a),
                number: Rgba::hex(0x8a5300),
                ty: Rgba::hex(0x0d6b75),
                module: Rgba::hex(0x7a36b8),
                component: Rgba::hex(0x5a45c8),
                port: Rgba::hex(0x86307f),
                net: Rgba::hex(0xb0246a),
                meaning: Rgba::hex(0xa04410),
                fact: Rgba::hex(0xb42318),
                function: Rgba::hex(0x1f6391),
                parameter: Rgba::hex(0x5f5a00),
                member: Rgba::hex(0x3f4a5e),
            },
            Appearance::Dark => CodeColors {
                keyword: Rgba::hex(0x7ea6f2),
                comment: Rgba::hex(0x9aa1ad),
                string: Rgba::hex(0x63c98a),
                number: Rgba::hex(0xe8b155),
                ty: Rgba::hex(0x4fd1c5),
                module: Rgba::hex(0xcfa0f5),
                component: Rgba::hex(0xaaa0ff),
                port: Rgba::hex(0xe0a3dc),
                net: Rgba::hex(0xf07fb8),
                meaning: Rgba::hex(0xe8925e),
                fact: Rgba::hex(0xf2766b),
                function: Rgba::hex(0x7cc4ee),
                parameter: Rgba::hex(0xcbc76a),
                member: Rgba::hex(0xc2cad8),
            },
        }
    }

    /// The colour of a class by its name; `None` for what is drawn as plain text.
    pub fn class(&self, name: &str) -> Option<Rgba> {
        Some(match name {
            "keyword" | "kind" => self.keyword,
            "comment" | "doc_comment" | "namespace" => self.comment,
            "string" | "date" => self.string,
            "number" | "quantity" | "unit" | "constant" => self.number,
            "type" | "interface" | "variant" => self.ty,
            "module" => self.module,
            "component" => self.component,
            "port" => self.port,
            "net" => self.net,
            "meaning" => self.meaning,
            "fact" => self.fact,
            "function" => self.function,
            "parameter" => self.parameter,
            "member" => self.member,
            _ => return None,
        })
    }
}
