use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::*;

#[test]
fn routes_around_a_block_with_few_turns() {
    let g = 10;
    let mut maze = Maze::new(g, (0, 0), (100, 100));
    maze.block((30, -10), (60, 70));
    let targets = BTreeMap::from([((90, 10), Some((1, 0)))]);
    let path = maze.route(0, (10, 10), (0, 1), &targets).expect("a path");
    assert_eq!(path.first(), Some(&(10, 10)));
    assert_eq!(path.last(), Some(&(90, 10)));
    // Up over the block, across, down, and into the target from the left.
    assert!(path.iter().any(|p| p.1 >= 70));
    assert!(path.len() <= 6, "{path:?}");
}

#[test]
fn never_runs_along_another_net() {
    let g = 10;
    let mut maze = Maze::new(g, (0, 0), (60, 60));
    maze.occupy(1, (0, 30), (60, 30));
    let targets = BTreeMap::from([((50, 30), Some((1, 0)))]);
    // The target lies on the other net's wire: it can only be reached by a crossing path, and the
    // arrival is along that wire, so there is none.
    assert_eq!(maze.route(0, (10, 30), (1, 0), &targets), None);
}

#[test]
fn splits_at_tees() {
    let segments = [((0, 0), (20, 0)), ((10, 0), (10, 10))];
    let out = normalize(&segments);
    assert_eq!(
        out,
        vec![((0, 0), (10, 0)), ((10, 0), (10, 10)), ((10, 0), (20, 0))]
    );
}

/// SplitMix64: equal seeds give equal mazes on every platform.
struct Random(u64);

impl Random {
    fn below(&mut self, n: i64) -> i64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        i64::try_from((z ^ (z >> 31)) >> 2).unwrap_or(0) % n.max(1)
    }

    fn point(&mut self, (nx, ny): Xy) -> Xy {
        (self.below(nx), self.below(ny))
    }
}

/// A maze of one step a point with symbols, wires, pins and closed points, as a sheet has them.
fn sheet(random: &mut Random, size: Xy) -> Maze {
    let mut maze = Maze::new(1, (0, 0), (size.0 - 1, size.1 - 1)).stepping(1 + random.below(2));
    for k in 0..random.below(9) {
        let (a, w, h) = (random.point(size), 2 + random.below(8), 2 + random.below(8));
        match k % 3 {
            0 => maze.mind(a, (a.0 + w, a.1 + h)),
            _ => maze.block(a, (a.0 + w, a.1 + h)),
        }
    }
    for _ in 0..random.below(9) {
        let (net, a, b) = (
            usize::try_from(random.below(4)).unwrap(),
            random.point(size),
            random.point(size),
        );
        maze.occupy(net, a, (b.0, a.1));
        maze.occupy(net, (b.0, a.1), b);
    }
    for _ in 0..random.below(5) {
        let net = usize::try_from(random.below(4)).unwrap();
        let (at, out) = (
            random.point(size),
            STEPS[usize::try_from(random.below(4)).unwrap()],
        );
        maze.pin(net, at, out);
        maze.close(random.point(size));
    }
    maze
}

/// The search in order of cost, cell and direction, whose path [`Maze::route`] has to give.
fn by_cost(
    maze: &Maze,
    net: usize,
    from: Xy,
    out: Xy,
    targets: &BTreeMap<Xy, Option<Xy>>,
) -> Option<Vec<Xy>> {
    let start = maze.index(from)?;
    let first = step_of(out);
    let goal: BTreeMap<usize, Option<usize>> = targets
        .iter()
        .filter_map(|(p, d)| maze.index(*p).map(|i| (i, d.map(step_of))))
        .collect();
    let states = maze.uses.len() * 4;
    let mut best = vec![i64::MAX; states];
    let mut back = vec![usize::MAX; states];
    let mut heap = BinaryHeap::new();
    best[start * 4 + first] = 0;
    heap.push(Reverse((0i64, start * 4 + first)));
    let mut found = None;
    while let Some(Reverse((cost, state))) = heap.pop() {
        if cost > best[state] {
            continue;
        }
        let (cell, dir) = (state / 4, state % 4);
        if cell != start
            && let Some(need) = goal.get(&cell)
            && need.is_none_or(|d| d == dir)
            && (need.is_some() || maze.clean(cell, net))
        {
            found = Some(state);
            break;
        }
        for (next_dir, s) in STEPS.iter().enumerate() {
            let turn = next_dir != dir;
            if next_dir == (dir + 2) % 4
                || (cell == start && next_dir != first)
                || (turn && !maze.clean(cell, net))
            {
                continue;
            }
            let p = maze.at(cell);
            let Some(next) = maze.index((p.0 + s.0 * maze.g, p.1 + s.1 * maze.g)) else {
                continue;
            };
            let is_goal = goal.contains_key(&next);
            if (!is_goal && !maze.passable(next, net, next_dir))
                || (maze.blocked[next] && goal.get(&next).is_some_and(Option::is_none))
            {
                continue;
            }
            let crossed =
                maze.uses[next].horizontal.is_foreign(net) || maze.uses[next].vertical.is_foreign(net);
            let c = cost
                + 1
                + if maze.minded[next] { MINDED } else { 0 }
                + if turn { TURN * maze.per_square } else { 0 }
                + if crossed { CROSSING * maze.per_square } else { 0 }
                + match maze.front[next] {
                    Some(f) if f.net != net && f.first => FRONT * maze.per_square,
                    Some(f) if f.net != net && f.horizontal == next_dir.is_multiple_of(2) => ALONG,
                    _ => 0,
                };
            let n = next * 4 + next_dir;
            if c < best[n] {
                best[n] = c;
                back[n] = state;
                heap.push(Reverse((c, n)));
            }
        }
    }
    let mut state = found?;
    let mut cells = vec![(state / 4, state % 4)];
    while back[state] != usize::MAX {
        state = back[state];
        cells.push((state / 4, state % 4));
    }
    cells.reverse();
    let mut points = vec![maze.at(cells[0].0)];
    let turns = cells.windows(2).filter(|w| w[1].1 != w[0].1);
    points.extend(turns.map(|w| maze.at(w[0].0)));
    points.push(maze.at(cells[cells.len() - 1].0));
    points.dedup();
    Some(points)
}

/// Of several cheapest paths the drawing shows one, and a faster search may not show another.
#[test]
fn the_path_is_the_one_of_a_search_by_cost() {
    let mut random = Random(62);
    let mut found = 0;
    for n in 0..4000 {
        let size = (4 + random.below(28), 4 + random.below(28));
        let maze = sheet(&mut random, size);
        let targets: BTreeMap<Xy, Option<Xy>> = (0..1 + random.below(14))
            .map(|_| {
                let arrive = STEPS.get(usize::try_from(random.below(8)).unwrap());
                (random.point(size), arrive.copied())
            })
            .collect();
        let net = usize::try_from(random.below(4)).unwrap();
        let from = random.point(size);
        let out = STEPS[usize::try_from(random.below(4)).unwrap()];
        let path = maze.route(net, from, out, &targets);
        found += usize::from(path.is_some());
        assert_eq!(path, by_cost(&maze, net, from, out, &targets), "maze {n}");
    }
    assert!(found > 1000, "only {found} mazes have a path");
}

/// What is left to go stays a true guide while wires fill the maze and goals are used up.
#[test]
fn searches_led_by_one_look_ahead_find_the_same_paths() {
    let mut random = Random(90);
    let mut found = 0;
    for n in 0..400 {
        let size = (6 + random.below(26), 6 + random.below(26));
        let mut maze = sheet(&mut random, size);
        let mut targets: BTreeMap<Xy, Option<Xy>> = (0..1 + random.below(30))
            .map(|_| {
                let arrive = STEPS.get(usize::try_from(random.below(8)).unwrap());
                (random.point(size), arrive.copied())
            })
            .filter(|(at, _)| maze.free(*at))
            .collect();
        let net = usize::try_from(random.below(4)).unwrap();
        let ahead = Rc::new(maze.ahead(net, targets.iter().map(|(p, d)| (*p, *d))));
        for k in 0..8 {
            let from = random.point(size);
            let out = STEPS[usize::try_from(random.below(4)).unwrap()];
            let mut goals = maze.goals(&targets);
            goals.lead(&ahead);
            let path = maze.route_to(net, from, out, &goals);
            assert_eq!(
                path,
                by_cost(&maze, net, from, out, &targets),
                "maze {n}, path {k}"
            );
            // The pin a wire starts at is one of its own net.
            let own = maze.index(from).is_some_and(|i| maze.clean(i, net));
            let Some(path) = path.filter(|_| own) else {
                continue;
            };
            found += 1;
            for w in path.windows(2) {
                maze.occupy(net, w[0], w[1]);
            }
            maze.close(random.point(size));
            targets.retain(|at, _| maze.free(*at));
        }
    }
    assert!(found > 400, "only {found} paths");
}
