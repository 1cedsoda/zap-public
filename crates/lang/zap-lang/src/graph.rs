//! Circles in small dependency graphs.

/// The strongly connected components with a circle, each sorted, in the order of their first member. `edges[n]` are the
/// successors of `n`.
pub fn cycles(edges: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let mut out = components(edges);
    out.retain(|group| match group.as_slice() {
        [one] => edges[*one].contains(one),
        _ => true,
    });
    out.sort();
    out
}

/// All strongly connected components, each sorted; one comes after those it leads to. Iterative, so a long chain does not
/// overflow the stack.
pub fn components(edges: &[Vec<usize>]) -> Vec<Vec<usize>> {
    const NEW: usize = usize::MAX;
    let n = edges.len();
    let (mut index, mut low) = (vec![NEW; n], vec![0; n]);
    let mut on_stack = vec![false; n];
    let mut stack = Vec::new();
    let mut counter = 0;
    let mut out = Vec::new();
    for start in 0..n {
        if index[start] != NEW {
            continue;
        }
        let mut work = vec![(start, 0)];
        while let Some((node, next)) = work.pop() {
            if next == 0 {
                index[node] = counter;
                low[node] = counter;
                counter += 1;
                stack.push(node);
                on_stack[node] = true;
            }
            if let Some(&to) = edges[node].get(next) {
                work.push((node, next + 1));
                if index[to] == NEW {
                    work.push((to, 0));
                } else if on_stack[to] {
                    low[node] = low[node].min(index[to]);
                }
                continue;
            }
            if let Some(&(parent, _)) = work.last() {
                low[parent] = low[parent].min(low[node]);
            }
            if low[node] == index[node] {
                let mut group = Vec::new();
                while let Some(top) = stack.pop() {
                    on_stack[top] = false;
                    group.push(top);
                    if top == node {
                        break;
                    }
                }
                group.sort_unstable();
                out.push(group);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
