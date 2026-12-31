/// The module kinds of std (spec section 6.2). Kinds have a namespace of their own and this file is the one
/// implied `use` of every file. `module`, `component` and `context` are kernel kinds.

use std::electrical::Net
use std::production::{QuoteRules, QuoteRequest}

kind module: net: Net
kind component: net: Net
kind package: facets: [layout, body], children: none, body: design
kind symbol: facets: [schematic], children: none, body: design
kind board: facets: [circuit, schematic, layout, body, doc], net: Net, designator_scope: print
kind panel: facets: [circuit, layout, body, doc], net: Net, designator_scope: assembly
kind device: facets: [circuit, schematic, layout, body, doc], net: Net, designator_scope: assembly
kind cabinet: facets: [circuit, schematic, layout, body, doc], net: Net, designator_scope: assembly
kind check: facets: [], children: none, body: code, subject: [medium, facet]
kind test: facets: [], body: code, subject: [module]
kind quote: facets: [], children: none, body: record(QuoteRules, QuoteRequest), subject: [stage]
kind translations: facets: [], children: none, body: table, subject: [package]
