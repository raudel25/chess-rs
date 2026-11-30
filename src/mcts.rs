//! Monte Carlo Tree Search with quiescence search evaluation, PUCT priors,
//! a mate solver and implicit minimax backups.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rand::Rng;
use shakmaty::{Chess, Move, Position};

use crate::alphabeta::AlphaBeta;
use crate::engine::{Engine, GameContext, MAX_LEVEL, Score, SearchInfo, hash};

const NONE: u32 = u32::MAX;
const WIN: i8 = 1;
const LOSS: i8 = -1;
/// A reused tree larger than this is discarded.
const MAX_NODES: usize = 4_000_000;
const REPORT_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug)]
pub struct MctsParams {
    /// Exploration weight in PUCT.
    pub c_puct: f32,
    /// Weight of the minimax value against the average of the simulations.
    pub minimax_weight: f32,
    /// Scale from centipawns to [-1, 1].
    pub value_scale: f32,
    /// Softmax temperature of the priors.
    pub prior_temperature: f32,
}

impl Default for MctsParams {
    fn default() -> Self {
        MctsParams { c_puct: 1.0, minimax_weight: 0.25, value_scale: 400.0, prior_temperature: 0.2 }
    }
}

/// Tree node. Values are from the point of view of the player who moved into the node.
#[derive(Clone, Debug)]
struct Node {
    parent: u32,
    mv: Option<Move>,
    /// Children are created together and take contiguous slots in the arena.
    first_child: u32,
    num_children: u32,
    prior: f32,
    visits: u32,
    value_sum: f32,
    /// Minimax value of the subtree.
    minimax: f32,
    expanded: bool,
    /// Exact value if the game ends at this node.
    terminal: Option<f32>,
    /// WIN / LOSS if the result is proven (mate).
    proven: i8,
}

impl Node {
    fn new(parent: u32, mv: Option<Move>) -> Node {
        Node {
            parent,
            mv,
            first_child: NONE,
            num_children: 0,
            prior: 1.0,
            visits: 0,
            value_sum: 0.0,
            minimax: 0.0,
            expanded: false,
            terminal: None,
            proven: 0,
        }
    }

    /// Mix of the simulations' average and the minimax value.
    fn q(&self, minimax_weight: f32) -> f32 {
        if self.proven != 0 {
            return self.proven as f32;
        }
        if self.visits == 0 {
            return self.minimax;
        }
        (1.0 - minimax_weight) * self.value_sum / self.visits as f32 + minimax_weight * self.minimax
    }

    fn children(&self) -> std::ops::Range<usize> {
        if self.first_child == NONE {
            0..0
        } else {
            self.first_child as usize..(self.first_child + self.num_children) as usize
        }
    }
}

pub struct Mcts {
    pub params: MctsParams,
    nodes: Vec<Node>,
    root: u32,
    /// Game moves leading to the current root (to reuse the tree).
    root_moves: Vec<Move>,
    evaluator: AlphaBeta,
    /// Hashes of the game plus the current iteration's path.
    path: Vec<u64>,
    /// Maximum iterations per move (playing levels).
    max_iterations: u64,
    /// Temperature of the final choice: 0 plays the most visited move; higher is more random.
    temperature: f32,
}

/// Maximum iterations and temperature of each level, from 1 to 9. Level 10 has no limit and no randomness.
const LEVELS: [(u64, f32); 9] =
    [(30, 1.5), (60, 1.2), (120, 1.0), (250, 0.8), (500, 0.6), (1_000, 0.45), (2_000, 0.3), (4_000, 0.2), (8_000, 0.1)];

impl Default for Mcts {
    fn default() -> Self {
        Self::new(MctsParams::default())
    }
}

impl Mcts {
    pub fn new(params: MctsParams) -> Mcts {
        Mcts {
            params,
            nodes: Vec::new(),
            root: NONE,
            root_moves: Vec::new(),
            evaluator: AlphaBeta::new(),
            path: Vec::new(),
            max_iterations: u64::MAX,
            temperature: 0.0,
        }
    }

    pub fn set_level(&mut self, level: u8) {
        (self.max_iterations, self.temperature) = match level.clamp(1, MAX_LEVEL) {
            MAX_LEVEL => (u64::MAX, 0.0),
            l => LEVELS[l as usize - 1],
        };
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
        self.root = NONE;
        self.root_moves.clear();
    }

    /// Reuses the subtree matching the moves played since the last search.
    fn reuse_root(&mut self, moves: &[Move]) -> bool {
        if self.root == NONE || self.nodes.len() > MAX_NODES || !moves.starts_with(&self.root_moves) {
            return false;
        }
        let mut node = self.root;
        for m in &moves[self.root_moves.len()..] {
            let found = self.nodes[node as usize]
                .children()
                .find(|&c| self.nodes[c].mv == Some(*m));
            match found {
                Some(c) if self.nodes[c].expanded => node = c as u32,
                _ => return false,
            }
        }
        self.root = node;
        true
    }

    pub fn search(
        &mut self,
        ctx: &GameContext,
        limit: Duration,
        stop: &AtomicBool,
        report: &mut dyn FnMut(SearchInfo),
    ) -> Option<Move> {
        let start = Instant::now();
        let pos = ctx.pos;
        if pos.legal_moves().is_empty() {
            return None;
        }

        if !self.reuse_root(ctx.moves) {
            self.nodes.clear();
            self.nodes.push(Node::new(NONE, None));
            self.root = 0;
        }
        self.path.clear();
        self.path.extend_from_slice(ctx.history);
        if !self.nodes[self.root as usize].expanded {
            self.expand(self.root, pos);
        }

        let mut iterations = 0u64;
        let mut last_report = start;
        while start.elapsed() < limit
            && iterations < self.max_iterations
            && !stop.load(Ordering::Relaxed)
            && self.nodes[self.root as usize].proven == 0
        {
            self.iteration(pos, ctx.history.len());
            iterations += 1;
            if last_report.elapsed() >= REPORT_INTERVAL {
                last_report = Instant::now();
                report(self.info(iterations, start));
            }
        }

        let best = if self.temperature > 0.0 { self.sample_child(self.root) } else { self.best_child(self.root) };
        report(self.info(iterations, start));
        let mv = self.nodes[best].mv;
        self.root = best as u32;
        self.root_moves = ctx.moves.to_vec();
        self.root_moves.extend(mv);
        mv
    }

    fn info(&self, iterations: u64, start: Instant) -> SearchInfo {
        let best = &self.nodes[self.best_child(self.root)];
        let score = match best.proven {
            WIN => Score::Mate(1),
            LOSS => Score::Mate(-1),
            _ => {
                let v = best.q(self.params.minimax_weight).clamp(-0.999, 0.999);
                Score::Cp((v.atanh() * self.params.value_scale) as i32)
            }
        };
        SearchInfo {
            depth: None,
            iterations: Some(iterations),
            nodes: self.nodes.len() as u64,
            score: Some(score),
            best: best.mv,
            elapsed: start.elapsed(),
        }
    }

    /// Final move: a proven mate, or the most visited child that does not lose.
    fn best_child(&self, node: u32) -> usize {
        let children = self.nodes[node as usize].children();
        if let Some(c) = children.clone().find(|&c| self.nodes[c].proven == WIN) {
            return c;
        }
        let w = self.params.minimax_weight;
        let key = |&c: &usize| (self.nodes[c].visits, self.nodes[c].q(w));
        children
            .clone()
            .filter(|&c| self.nodes[c].proven != LOSS)
            .max_by(|a, b| key(a).partial_cmp(&key(b)).unwrap())
            .or_else(|| children.max_by(|a, b| key(a).partial_cmp(&key(b)).unwrap()))
            .expect("the root has children")
    }

    /// Random choice with probability proportional to visits^(1/temperature), for the low levels.
    /// A proven mate is always played, and a move that gets mated never is if there is another.
    fn sample_child(&self, node: u32) -> usize {
        let children = self.nodes[node as usize].children();
        if let Some(c) = children.clone().find(|&c| self.nodes[c].proven == WIN) {
            return c;
        }
        let weights: Vec<(usize, f64)> = children
            .filter(|&c| self.nodes[c].proven != LOSS)
            .map(|c| (c, (self.nodes[c].visits as f64).powf(1.0 / self.temperature as f64)))
            .filter(|&(_, w)| w > 0.0)
            .collect();
        let total: f64 = weights.iter().map(|(_, w)| w).sum();
        if total <= 0.0 {
            return self.best_child(node);
        }
        let mut target = rand::rng().random_range(0.0..total);
        for &(c, w) in &weights {
            if target < w {
                return c;
            }
            target -= w;
        }
        weights.last().map_or_else(|| self.best_child(node), |&(c, _)| c)
    }

    fn select_child(&self, node: usize) -> usize {
        let parent = &self.nodes[node];
        let sqrt_n = ((parent.visits + 1) as f32).sqrt();
        let mut best = parent.first_child as usize;
        let mut best_score = f32::NEG_INFINITY;
        for c in parent.children() {
            let child = &self.nodes[c];
            if child.proven == LOSS {
                continue;
            }
            let score = child.q(self.params.minimax_weight)
                + self.params.c_puct * child.prior * sqrt_n / (1 + child.visits) as f32;
            if score > best_score {
                best = c;
                best_score = score;
            }
        }
        best
    }

    fn iteration(&mut self, root_pos: &Chess, history_len: usize) {
        self.path.truncate(history_len);
        let mut node = self.root as usize;
        let mut pos = root_pos.clone();

        // selection
        loop {
            let n = &self.nodes[node];
            if !n.expanded || n.num_children == 0 || n.proven != 0 {
                break;
            }
            self.path.push(hash(&pos));
            node = self.select_child(node);
            pos.play_unchecked(self.nodes[node].mv.expect("children have a move"));
        }

        // expansion and evaluation
        let n = &self.nodes[node];
        let value = if n.proven != 0 {
            n.proven as f32
        } else if let Some(t) = n.terminal {
            t
        } else {
            self.expand(node as u32, &pos)
        };

        self.backpropagation(node, value);
    }

    /// Creates every child, evaluating them with quiescence search.
    /// Returns the node's value for the player who moved into it.
    fn expand(&mut self, node: u32, pos: &Chess) -> f32 {
        let h = hash(pos);
        let first = self.nodes.len() as u32;
        let mut top = f32::NEG_INFINITY;
        let mut any_mate = false;

        for m in pos.legal_moves() {
            let mut child_pos = pos.clone();
            child_pos.play_unchecked(m);
            let mut child = Node::new(node, Some(m));

            if child_pos.legal_moves().is_empty() {
                if child_pos.is_check() {
                    child.proven = WIN;
                    child.terminal = Some(1.0);
                    any_mate = true;
                } else {
                    child.terminal = Some(0.0);
                }
            } else if child_pos.is_insufficient_material()
                || child_pos.halfmoves() >= 100
                || self.is_repetition(&child_pos, h)
            {
                child.terminal = Some(0.0);
            }

            child.minimax = match child.terminal {
                Some(t) => t,
                None => {
                    let score = -self.evaluator.quiescence_eval(&child_pos);
                    (score as f32 / self.params.value_scale).tanh()
                }
            };
            top = top.max(child.minimax);
            self.nodes.push(child);
        }

        let count = self.nodes.len() as u32 - first;
        let n = &mut self.nodes[node as usize];
        n.expanded = true;
        if count == 0 {
            return 0.0;
        }
        n.first_child = first;
        n.num_children = count;

        // priors: softmax of the evaluations
        let temperature = self.params.prior_temperature;
        let children = &mut self.nodes[first as usize..];
        let mut total = 0.0;
        for c in children.iter_mut() {
            c.prior = ((c.minimax - top) / temperature).exp();
            total += c.prior;
        }
        for c in children.iter_mut() {
            c.prior /= total;
        }

        let n = &mut self.nodes[node as usize];
        if any_mate {
            n.proven = LOSS;
        }
        n.minimax = -top;
        -top
    }

    /// `parent_hash` is the hash of the position before `pos`, which is not in `path` yet.
    fn is_repetition(&self, pos: &Chess, parent_hash: u64) -> bool {
        let h = hash(pos);
        let window = pos.halfmoves() as usize;
        window > 0
            && (parent_hash == h || self.path.iter().rev().take(window - 1).any(|&p| p == h))
    }

    fn backpropagation(&mut self, mut node: usize, mut value: f32) {
        let root = self.root as usize;
        loop {
            let n = &mut self.nodes[node];
            n.visits += 1;
            n.value_sum += value;
            value = -value;
            if node == root {
                break;
            }

            let parent = n.parent as usize;
            let proven = n.proven;
            let children = self.nodes[parent].children();
            let best = children
                .clone()
                .map(|c| self.nodes[c].q(1.0))
                .fold(f32::NEG_INFINITY, f32::max);
            let all_lost = proven == LOSS && children.clone().all(|c| self.nodes[c].proven == LOSS);

            let p = &mut self.nodes[parent];
            p.minimax = -best;
            // propagate proven results
            if p.proven == 0 {
                if proven == WIN {
                    p.proven = LOSS;
                } else if all_lost {
                    p.proven = WIN;
                }
            }
            node = parent;
        }
    }
}

/// MCTS player.
pub struct MctsEngine {
    mcts: Mcts,
}

impl MctsEngine {
    pub fn new() -> MctsEngine {
        MctsEngine { mcts: Mcts::default() }
    }

    pub fn with_params(params: MctsParams) -> MctsEngine {
        MctsEngine { mcts: Mcts::new(params) }
    }
}

impl Default for MctsEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine for MctsEngine {
    fn name(&self) -> &'static str {
        "MCTS"
    }

    fn choose(
        &mut self,
        ctx: &GameContext,
        limit: Duration,
        stop: &AtomicBool,
        report: &mut dyn FnMut(SearchInfo),
    ) -> Option<Move> {
        self.mcts.search(ctx, limit, stop, report)
    }

    fn reset(&mut self) {
        self.mcts.clear();
    }

    fn set_level(&mut self, level: u8) {
        self.mcts.set_level(level);
    }
}
