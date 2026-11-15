//! Room detection from closed cycles of walls (decision D13).
//!
//! Method: build a planar graph of the wall centre lines (end points closer than 1 cm are the
//! same node; crossings and T-junctions become nodes and split the walls), prune dangling
//! branches (a free end cannot bound a room), then walk the faces with the usual half-edge
//! rule (at each node turn to the next neighbour clockwise, which keeps the face on the left).
//! Faces with positive signed area are rooms; the unbounded face has negative area and is
//! dropped.
//!
//! Known limitation: a wall cluster completely inside a room (an "island") is not subtracted
//! from the surrounding room, so the area of that room is slightly overestimated.

use std::collections::{BTreeSet, HashMap};

use glam::DVec2;

use crate::geometry::{
    SegmentIntersection, TOL_M, point_in_polygon, point_line_distance, point_segment_distance,
    polygon_signed_area, project_param, segment_intersection,
};
use crate::model::Wall;

/// Planar graph of split wall segments.
#[derive(Debug, Clone, Default)]
pub struct WallGraph {
    /// Node positions (metres).
    pub nodes: Vec<DVec2>,
    /// Undirected edges as `(lo, hi)` node indices, deduplicated.
    pub edges: Vec<(usize, usize)>,
}

impl WallGraph {
    /// Number of edges at each node.
    pub fn degrees(&self) -> Vec<usize> {
        let mut deg = vec![0; self.nodes.len()];
        for &(a, b) in &self.edges {
            deg[a] += 1;
            deg[b] += 1;
        }
        deg
    }

    /// Positions of nodes with exactly one edge: free wall ends.
    pub fn free_ends(&self) -> Vec<DVec2> {
        self.degrees()
            .iter()
            .enumerate()
            .filter(|&(_, &d)| d == 1)
            .map(|(i, _)| self.nodes[i])
            .collect()
    }
}

/// A detected room: a closed face of the wall graph.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedRoom {
    /// Boundary, counter-clockwise.
    pub polygon: Vec<DVec2>,
    /// Area in square metres.
    pub area_m2: f64,
}

fn intern(nodes: &mut Vec<DVec2>, p: DVec2) -> usize {
    if let Some(i) = nodes.iter().position(|n| n.distance(p) <= TOL_M) {
        return i;
    }
    nodes.push(p);
    nodes.len() - 1
}

/// Builds the planar graph of `walls`. Walls shorter than 1 cm are ignored.
pub fn build_wall_graph(walls: &[Wall]) -> WallGraph {
    let walls: Vec<&Wall> = walls.iter().filter(|w| w.length_m() > TOL_M).collect();
    let mut nodes = Vec::new();
    for w in &walls {
        intern(&mut nodes, w.a);
        intern(&mut nodes, w.b);
    }
    for (i, w1) in walls.iter().enumerate() {
        for w2 in &walls[i + 1..] {
            match segment_intersection(w1.a, w1.b, w2.a, w2.b) {
                SegmentIntersection::Point(p) => {
                    intern(&mut nodes, p);
                }
                SegmentIntersection::Overlap(p, q) => {
                    intern(&mut nodes, p);
                    intern(&mut nodes, q);
                }
                SegmentIntersection::None => {}
            }
        }
    }
    let mut edges = BTreeSet::new();
    for w in &walls {
        let mut on_wall: Vec<(f64, usize)> = nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| point_segment_distance(**n, w.a, w.b) <= TOL_M)
            .map(|(i, n)| (project_param(*n, w.a, w.b), i))
            .collect();
        on_wall.sort_by(|x, y| x.0.total_cmp(&y.0));
        for pair in on_wall.windows(2) {
            let (i, j) = (pair[0].1, pair[1].1);
            if i != j {
                edges.insert((i.min(j), i.max(j)));
            }
        }
    }
    WallGraph {
        nodes,
        edges: edges.into_iter().collect(),
    }
}

/// Detects the rooms enclosed by `walls`.
pub fn detect_rooms(walls: &[Wall]) -> Vec<DetectedRoom> {
    let graph = build_wall_graph(walls);
    let mut edges: BTreeSet<(usize, usize)> = graph.edges.iter().copied().collect();
    // Prune dangling branches until only cycles and bridges between cycles remain.
    loop {
        let mut deg = vec![0usize; graph.nodes.len()];
        for &(a, b) in &edges {
            deg[a] += 1;
            deg[b] += 1;
        }
        let before = edges.len();
        edges.retain(|&(a, b)| deg[a] > 1 && deg[b] > 1);
        if edges.len() == before {
            break;
        }
    }
    // Neighbours of each node sorted by angle (counter-clockwise).
    let mut adj: HashMap<usize, Vec<usize>> = HashMap::new();
    for &(a, b) in &edges {
        adj.entry(a).or_default().push(b);
        adj.entry(b).or_default().push(a);
    }
    for (&n, list) in adj.iter_mut() {
        let origin = graph.nodes[n];
        list.sort_by(|&x, &y| {
            let ax = (graph.nodes[x] - origin).to_angle();
            let ay = (graph.nodes[y] - origin).to_angle();
            ax.total_cmp(&ay)
        });
    }
    let mut visited: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut rooms = Vec::new();
    for &(a, b) in &edges {
        for start in [(a, b), (b, a)] {
            if visited.contains(&start) {
                continue;
            }
            let mut poly = Vec::new();
            let mut cur = start;
            while visited.insert(cur) {
                poly.push(graph.nodes[cur.0]);
                let nbrs = &adj[&cur.1];
                let Some(i) = nbrs.iter().position(|&n| n == cur.0) else {
                    break; // unreachable for a consistent graph; stop rather than loop
                };
                cur = (cur.1, nbrs[(i + nbrs.len() - 1) % nbrs.len()]);
            }
            let area = polygon_signed_area(&poly);
            if area > 1.0e-9 {
                rooms.push(DetectedRoom {
                    polygon: poly,
                    area_m2: area,
                });
            }
        }
    }
    rooms
}

/// Index of the smallest detected room containing `p`, if any.
pub fn room_at(rooms: &[DetectedRoom], p: DVec2) -> Option<usize> {
    rooms
        .iter()
        .enumerate()
        .filter(|(_, r)| point_in_polygon(p, &r.polygon))
        .min_by(|(_, a), (_, b)| a.area_m2.total_cmp(&b.area_m2))
        .map(|(i, _)| i)
}

/// Finds closed loops of walls whose corners are all collinear (a cycle enclosing zero area).
/// Returns the centroid of each such loop. Walls shorter than 1 cm are ignored.
pub fn degenerate_cycles(walls: &[Wall]) -> Vec<DVec2> {
    let walls: Vec<&Wall> = walls.iter().filter(|w| w.length_m() > TOL_M).collect();
    let mut nodes = Vec::new();
    let ends: Vec<(usize, usize)> = walls
        .iter()
        .map(|w| (intern(&mut nodes, w.a), intern(&mut nodes, w.b)))
        .collect();
    // Union-find over the raw wall end points.
    let mut parent: Vec<usize> = (0..nodes.len()).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for &(a, b) in &ends {
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        parent[ra] = rb;
    }
    let mut comps: HashMap<usize, (Vec<usize>, usize)> = HashMap::new();
    for n in 0..nodes.len() {
        let r = find(&mut parent, n);
        comps.entry(r).or_default().0.push(n);
    }
    for &(a, _) in &ends {
        let r = find(&mut parent, a);
        if let Some(c) = comps.get_mut(&r) {
            c.1 += 1;
        }
    }
    let mut out: Vec<(usize, DVec2)> = comps
        .into_iter()
        .filter(|(_, (ns, edge_count))| ns.len() >= 3 && *edge_count >= ns.len())
        .filter_map(|(root, (ns, _))| {
            let a = nodes[ns[0]];
            let far = ns
                .iter()
                .map(|&i| nodes[i])
                .max_by(|x, y| x.distance(a).total_cmp(&y.distance(a)))?;
            let collinear = ns
                .iter()
                .all(|&i| point_line_distance(nodes[i], a, far) <= TOL_M);
            collinear.then(|| {
                let sum: DVec2 = ns.iter().map(|&i| nodes[i]).sum();
                (root, sum / ns.len() as f64)
            })
        })
        .collect();
    out.sort_by_key(|(root, _)| *root); // deterministic order
    out.into_iter().map(|(_, c)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::materials::Material;
    use crate::model::WallId;

    fn wall(id: u64, a: (f64, f64), b: (f64, f64)) -> Wall {
        Wall {
            id: WallId(id),
            a: DVec2::new(a.0, a.1),
            b: DVec2::new(b.0, b.1),
            material: Material::Brick,
            thickness_cm: 12.0,
        }
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64, id0: u64) -> Vec<Wall> {
        vec![
            wall(id0, (x0, y0), (x1, y0)),
            wall(id0 + 1, (x1, y0), (x1, y1)),
            wall(id0 + 2, (x1, y1), (x0, y1)),
            wall(id0 + 3, (x0, y1), (x0, y0)),
        ]
    }

    #[test]
    fn single_rectangle_is_one_room() {
        let rooms = detect_rooms(&rect(0.0, 0.0, 4.0, 3.0, 1));
        assert_eq!(rooms.len(), 1);
        assert!((rooms[0].area_m2 - 12.0).abs() < 1e-9);
    }

    #[test]
    fn open_rectangle_has_no_room_and_two_free_ends() {
        let mut walls = rect(0.0, 0.0, 4.0, 3.0, 1);
        walls.pop(); // remove the left wall: the 4th side is missing
        assert!(detect_rooms(&walls).is_empty());
        assert_eq!(build_wall_graph(&walls).free_ends().len(), 2);
    }

    #[test]
    fn t_junction_splits_a_rectangle_into_two_rooms() {
        let mut walls = rect(0.0, 0.0, 6.0, 4.0, 1);
        walls.push(wall(9, (3.0, 0.0), (3.0, 4.0))); // ends touch the middle of both long walls
        let mut areas: Vec<f64> = detect_rooms(&walls).iter().map(|r| r.area_m2).collect();
        areas.sort_by(f64::total_cmp);
        assert_eq!(areas.len(), 2);
        assert!(areas.iter().all(|a| (a - 12.0).abs() < 1e-9));
    }

    #[test]
    fn crossing_walls_make_four_rooms() {
        let mut walls = rect(0.0, 0.0, 4.0, 4.0, 1);
        walls.push(wall(9, (2.0, 0.0), (2.0, 4.0)));
        walls.push(wall(10, (0.0, 2.0), (4.0, 2.0)));
        assert_eq!(detect_rooms(&walls).len(), 4);
    }

    #[test]
    fn corner_gap_below_one_cm_is_closed() {
        let mut walls = rect(0.0, 0.0, 4.0, 3.0, 1);
        walls[1].a = DVec2::new(4.004, 0.003); // 5 mm off the corner
        assert_eq!(detect_rooms(&walls).len(), 1);
    }

    #[test]
    fn dangling_wall_inside_a_room_does_not_split_it() {
        let mut walls = rect(0.0, 0.0, 4.0, 4.0, 1);
        walls.push(wall(9, (2.0, 0.0), (2.0, 2.0))); // half partition, free end at (2,2)
        let rooms = detect_rooms(&walls);
        assert_eq!(rooms.len(), 1);
        assert!((rooms[0].area_m2 - 16.0).abs() < 1e-9);
    }

    #[test]
    fn room_at_finds_the_containing_room() {
        let mut walls = rect(0.0, 0.0, 6.0, 4.0, 1);
        walls.push(wall(9, (3.0, 0.0), (3.0, 4.0)));
        let rooms = detect_rooms(&walls);
        assert!(room_at(&rooms, DVec2::new(1.0, 1.0)).is_some());
        assert_ne!(
            room_at(&rooms, DVec2::new(1.0, 1.0)),
            room_at(&rooms, DVec2::new(5.0, 1.0))
        );
        assert!(room_at(&rooms, DVec2::new(10.0, 1.0)).is_none());
    }

    #[test]
    fn collinear_loop_is_degenerate_and_not_a_room() {
        let walls = vec![
            wall(1, (0.0, 0.0), (4.0, 0.0)),
            wall(2, (4.0, 0.0), (2.0, 0.0)),
            wall(3, (2.0, 0.0), (0.0, 0.0)),
        ];
        assert!(detect_rooms(&walls).is_empty());
        assert_eq!(degenerate_cycles(&walls).len(), 1);
    }

    #[test]
    fn regular_rectangle_is_not_degenerate() {
        assert!(degenerate_cycles(&rect(0.0, 0.0, 4.0, 3.0, 1)).is_empty());
    }
}
