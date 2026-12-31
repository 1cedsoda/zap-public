//! Classes of numbers that are one: nets out of points, fields out of cells.

#[derive(Clone, Debug, Default)]
pub struct Classes {
    parent: Vec<usize>,
}

impl Classes {
    pub fn new(len: usize) -> Classes {
        Classes {
            parent: (0..len).collect(),
        }
    }

    /// The least member of the class.
    pub fn find(&mut self, i: usize) -> usize {
        let mut root = i;
        while self.parent[root] != root {
            root = self.parent[root];
        }
        let mut at = i;
        while self.parent[at] != root {
            at = std::mem::replace(&mut self.parent[at], root);
        }
        root
    }

    pub fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        self.parent[a.max(b)] = a.min(b);
    }
}
