//! Elements and attributes, one element on a line.

/// A document, or a part of one.
#[derive(Debug)]
pub(super) struct Xml {
    out: String,
    depth: usize,
}

type Attrs<'a> = [(&'a str, &'a str)];

impl Xml {
    /// Elements that stand in `depth` others.
    pub(super) fn new(depth: usize) -> Xml {
        Xml {
            out: String::new(),
            depth,
        }
    }

    pub(super) fn open(&mut self, element: &str, attrs: &Attrs<'_>) {
        self.start(element, attrs);
        self.out.push_str(">\n");
        self.depth += 1;
    }

    pub(super) fn close(&mut self, element: &str) {
        self.depth = self.depth.saturating_sub(1);
        self.indent();
        self.out.push_str("</");
        self.out.push_str(element);
        self.out.push_str(">\n");
    }

    /// An element without others in it.
    pub(super) fn leaf(&mut self, element: &str, attrs: &Attrs<'_>) {
        self.start(element, attrs);
        self.out.push_str("/>\n");
    }

    pub(super) fn append(&mut self, part: Xml) {
        self.out.push_str(&part.out);
    }

    /// The whole document.
    pub(super) fn finish(self) -> String {
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}", self.out)
    }

    fn indent(&mut self) {
        self.out.extend(std::iter::repeat_n(' ', self.depth));
    }

    fn start(&mut self, element: &str, attrs: &Attrs<'_>) {
        self.indent();
        self.out.push('<');
        self.out.push_str(element);
        for (name, value) in attrs {
            self.out.push(' ');
            self.out.push_str(name);
            self.out.push_str("=\"");
            for c in value.chars() {
                match c {
                    '&' => self.out.push_str("&amp;"),
                    '<' => self.out.push_str("&lt;"),
                    '>' => self.out.push_str("&gt;"),
                    '"' => self.out.push_str("&quot;"),
                    // XML 1.0 has no way to write the others.
                    c if c.is_control() => self.out.push(' '),
                    c => self.out.push(c),
                }
            }
            self.out.push('"');
        }
    }
}
