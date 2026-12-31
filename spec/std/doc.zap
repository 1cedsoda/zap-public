/// Drawings and text for documents. Implied in `x.doc.zap`.

use std::units::*
use std::geometry::*
use std::i18n::Text

fact(doc) struct Drawing { name: String, content: Sketch }
fact(doc) struct Section { heading: Text, body: Text }

fn drawing(name: String, content: Sketch) -> Drawing { Drawing { name, content } }
fn section(heading: Text, body: Text) -> Section { Section { heading, body } }
