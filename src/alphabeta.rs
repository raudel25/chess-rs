//! MiniMax with alpha-beta pruning (negamax).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rand::Rng;
use shakmaty::{Chess, Move, Position, Role};

use crate::engine::{Engine, GameContext, MAX_LEVEL, Score, SearchInfo, hash};
use crate::eval::{INF, MATE_SCORE, MATE_THRESHOLD, evaluate_static, piece_value};
use crate::tt::{Bound, TranspositionTable, TtEntry, decode_move, encode_move};

const MAX_PLY: usize = 128;
const MAX_QUIESCENCE_DEPTH: u32 = 16;
const DELTA_MARGIN: i32 = 200;
/// How often (in nodes) the clock is checked.
const TIME_CHECK_INTERVAL: u64 = 2048;
/// A new depth is not started if the remaining time is below this fraction of its estimated cost:
/// there would not even be time to finish the previous best move, so it would add nothing.
const MIN_USEFUL_FRACTION: f64 = 0.4;
/// Bounds of the estimated growth factor from one depth to the next. Measured over several
/// positions: median ~2.4, with isolated jumps up to ~9 (odd/even effect, transposition table).
const MIN_GROWTH: f64 = 1.5;
const MAX_GROWTH: f64 = 5.0;
/// Recent growth factors averaged for the estimate.
const GROWTH_WINDOW: usize = 3;
/// Below this duration the time of a depth is too noisy to estimate from.
const MIN_MEASURABLE: Duration = Duration::from_millis(2);

/// Result of one iteration at the root.
enum Iteration {
    /// Every move was searched.
    Complete(i32, Move),
    /// Time ran out, but an already searched move beats the best move of the previous iteration.
    Partial(i32, Move),
    /// Time ran out with no useful information.
    Aborted,
}

/// Expected cost growth of the next depth, from the times of the previous ones.
fn estimate_growth(times: &[Duration]) -> f64 {
    let ratios: Vec<f64> = times
        .windows(2)
        .filter(|w| w[0] >= MIN_MEASURABLE)
        .map(|w| (w[1].as_secs_f64() / w[0].as_secs_f64()).clamp(MIN_GROWTH, MAX_GROWTH))
        .collect();
    let recent = &ratios[ratios.len().saturating_sub(GROWTH_WINDOW)..];
    if recent.is_empty() {
        return MAX_GROWTH;
    }
    let log_mean = recent.iter().map(|r| r.ln()).sum::<f64>() / recent.len() as f64;
    log_mean.exp()
}

/// MVV-LVA ordering value (most valuable victim, least valuable attacker).
#[inline]
pub fn mvv_lva(m: &Move) -> i32 {
    let small = |role: Role| match role {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 10,
    };
    m.capture().map_or(0, |victim| 10 * small(victim) - small(m.role()))
}

/// Static exchange evaluation: material won (or lost, if negative) by the side to move with the
/// sequence of captures on the target square of `m`, when each side always recaptures with its
/// least valuable piece and may stop when continuing would lose material.
pub fn see(pos: &Chess, m: &Move) -> i32 {
    let (from, to) = match *m {
        Move::Normal { from, to, .. } => (from, to),
        // en passant wins a pawn and the capturing pawn is rarely lost for more
        Move::EnPassant { .. } => return piece_value(Role::Pawn),
        _ => return 0,
    };
    let board = pos.board();
    let mut occupied = board.occupied().without(from);
    // gain[d]: material balance for the side that captures at step d, if the sequence stops there
    let mut gain = [0i32; 32];
    gain[0] = m.capture().map_or(0, piece_value);
    let mut on_square = m.promotion().unwrap_or(m.role());
    let mut side = !pos.turn();
    let mut d = 0;
    while d + 1 < gain.len() {
        let attackers = board.attacks_to(to, side, occupied) & occupied;
        let Some((role, sq)) = Role::ALL.iter().find_map(|&r| (attackers & board.by_role(r)).first().map(|sq| (r, sq))) else {
            break;
        };
        d += 1;
        gain[d] = piece_value(on_square) - gain[d - 1];
        // neither side can do better by continuing
        if (-gain[d - 1]).max(gain[d]) < 0 {
            break;
        }
        occupied.discard(sq);
        on_square = role;
        side = !side;
    }
    // each side chooses between stopping and continuing the exchange
    while d > 0 {
        gain[d - 1] = -(-gain[d - 1]).max(gain[d]);
        d -= 1;
    }
    gain[0]
}

// Mate scores depend on the distance to the root: the table stores them relative to the node.
fn to_tt(score: i32, ply: usize) -> i32 {
    if score >= MATE_THRESHOLD {
        score + ply as i32
    } else if score <= -MATE_THRESHOLD {
        score - ply as i32
    } else {
        score
    }
}

fn from_tt(score: i32, ply: usize) -> i32 {
    if score >= MATE_THRESHOLD {
        score - ply as i32
    } else if score <= -MATE_THRESHOLD {
        score + ply as i32
    } else {
        score
    }
}

/// Late move reductions only apply from this depth on…
const LMR_MIN_DEPTH: i32 = 3;
/// …and to moves after this many (0-based index in the move ordering).
const LMR_FIRST_MOVE: usize = 3;
/// History values stay within ±this: each update moves them a fraction of the way to the limit
/// ("gravity"), so recent results weigh more and they never overflow.
const HISTORY_MAX: i32 = 16_384;

/// History bonus (or penalty) for a cutoff at this depth.
fn history_bonus(depth: i32) -> i32 {
    (100 * depth).min(1_600)
}

/// Moves a history value towards `±HISTORY_MAX` by `bonus` (negative for a penalty).
fn apply_gravity(entry: &mut i32, bonus: i32) {
    *entry += bonus - *entry * bonus.abs() / HISTORY_MAX;
}

/// A move as "piece and destination" (0..768), the index of the countermove and continuation
/// history tables.
fn piece_to(color: shakmaty::Color, m: &Move) -> usize {
    (color as usize * 6 + (m.role() as usize - 1)) * 64 + m.to() as usize
}
const PIECE_TO: usize = 768;

// Ordering scores, from best to worst. Quiet moves go between the countermove and the losing
// captures, by their history (at most three tables of ±HISTORY_MAX).
const ORDER_TT: i32 = 1_000_000;
const ORDER_GOOD_CAPTURE: i32 = 600_000;
const ORDER_PROMOTION: i32 = 550_000;
const ORDER_KILLER: i32 = 500_000;
const ORDER_COUNTER: i32 = 480_000;
const ORDER_BAD_CAPTURE: i32 = -600_000;

/// Plies a late quiet move is reduced by: grows with the depth and the move's position in the
/// ordering (logarithmic formula used by many engines).
fn lmr_reduction(depth: i32, move_index: usize) -> i32 {
    let r = 0.75 + (depth as f32).ln() * ((move_index + 1) as f32).ln() / 2.25;
    (r as i32).clamp(0, depth - 2)
}

/// Half-width of the first aspiration window, in centipawns; it doubles after each failure.
const ASPIRATION_WINDOW: i32 = 30;
/// Shallower iterations are cheap and their scores jump around: they use the full window.
const ASPIRATION_MIN_DEPTH: i32 = 5;

/// Reverse futility pruning: up to this depth, with this margin per ply.
const RFP_MAX_DEPTH: i32 = 6;
const RFP_MARGIN: i32 = 80;
/// Futility pruning: up to this depth, with this margin per ply.
const FUTILITY_MAX_DEPTH: i32 = 3;
const FUTILITY_MARGIN: i32 = 120;
/// Late move pruning up to this depth.
const LMP_MAX_DEPTH: i32 = 4;

/// Quiet moves searched at a shallow node before the rest are pruned (half as many when the
/// position is not improving).
fn lmp_threshold(depth: i32, improving: bool) -> usize {
    let base = 3 + depth * depth;
    (if improving { base } else { base / 2 }) as usize
}

/// Maximum length of a principal variation rebuilt from the transposition table.
const MAX_PV_LENGTH: usize = 12;

/// One analysed line: the moves (principal variation) and its score for the side to move.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub moves: Vec<Move>,
    pub score: Score,
}

/// Result of a multi-line analysis at a completed depth.
#[derive(Clone, Debug, PartialEq)]
pub struct Analysis {
    pub depth: u32,
    /// Best line first.
    pub lines: Vec<Line>,
    pub nodes: u64,
}

/// Static evaluation function: centipawns from the side to move's point of view.
pub type EvalFn = fn(&Chess) -> i32;

pub struct AlphaBeta {
    evaluate: EvalFn,
    tt: TranspositionTable,
    killers: [[Option<Move>; 2]; MAX_PLY],
    /// History heuristic: how often each quiet move caused a cutoff, by [color][from][to].
    history: Box<[[[i32; 64]; 64]; 2]>,
    /// Quiet move that refuted each move last time, by the refuted move's [`piece_to`].
    counter_moves: Box<[Option<Move>; PIECE_TO]>,
    /// History of quiet moves after a given earlier move: [earlier piece_to][piece_to]. It is
    /// read with the previous move (the opponent's) and the one before (ours).
    continuation: Box<[[i32; PIECE_TO]; PIECE_TO]>,
    /// Move made at each ply of the current path as [`piece_to`] (`None` for a null move).
    stack: [Option<usize>; MAX_PLY],
    /// Static evaluation at each ply of the current path (`-INF` when in check).
    evals: [i32; MAX_PLY],
    nodes: u64,
    deadline: Option<Instant>,
    stopped: bool,
    /// Hashes of the game plus the current search path.
    path: Vec<u64>,
    /// Maximum nodes per search (playing levels).
    max_nodes: u64,
    /// Last depth completed in the current search.
    completed_depth: i32,
}

impl Default for AlphaBeta {
    fn default() -> Self {
        Self::new()
    }
}

impl AlphaBeta {
    pub fn new() -> AlphaBeta {
        AlphaBeta {
            evaluate: evaluate_static,
            tt: TranspositionTable::new(),
            killers: [[None; 2]; MAX_PLY],
            history: Box::new([[[0; 64]; 64]; 2]),
            counter_moves: Box::new([None; PIECE_TO]),
            continuation: vec![[0; PIECE_TO]; PIECE_TO].into_boxed_slice().try_into().expect("PIECE_TO rows"),
            stack: [None; MAX_PLY],
            evals: [0; MAX_PLY],
            nodes: 0,
            deadline: None,
            stopped: false,
            path: Vec::new(),
            max_nodes: u64::MAX,
            completed_depth: 0,
        }
    }

    /// Replaces the evaluation function (to compare evaluations against each other).
    pub fn with_eval(mut self, evaluate: EvalFn) -> AlphaBeta {
        self.evaluate = evaluate;
        self
    }

    /// Iterative deepening search until time runs out.
    pub fn search(
        &mut self,
        pos: &Chess,
        history: &[u64],
        limit: Duration,
        stop: &AtomicBool,
        report: &mut dyn FnMut(SearchInfo),
    ) -> Option<Move> {
        let start = Instant::now();
        let moves = pos.legal_moves();
        let mut best = *moves.first()?;

        self.deadline = Some(start + limit);
        self.stopped = false;
        self.nodes = 0;
        self.killers = [[None; 2]; MAX_PLY];
        self.age_history();
        self.path = history.to_vec();
        self.tt.new_search();

        let mut iteration_times: Vec<Duration> = Vec::new();
        self.completed_depth = 0;
        let mut previous_score: i32 = 0;
        for depth in 1..MAX_PLY as i32 {
            let iteration_start = Instant::now();
            // aspiration window: search a narrow window around the previous score and widen it
            // on the side that fails (most iterations land inside, and narrow windows prune more)
            let mut delta = ASPIRATION_WINDOW;
            let (mut alpha, mut beta) = if depth >= ASPIRATION_MIN_DEPTH && previous_score.abs() < MATE_THRESHOLD {
                (previous_score - delta, previous_score + delta)
            } else {
                (-INF, INF)
            };
            let iteration = loop {
                match self.root(pos, depth, best, alpha, beta, stop) {
                    Iteration::Complete(score, _) if score <= alpha && alpha > -INF => alpha = (alpha - delta).max(-INF),
                    Iteration::Complete(score, mv) if score >= beta && beta < INF => {
                        best = mv;
                        beta = (beta + delta).min(INF);
                    }
                    other => break other,
                }
                delta *= 2;
            };
            let (score, mv, complete) = match iteration {
                Iteration::Complete(score, mv) => (score, mv, true),
                Iteration::Partial(score, mv) => (score, mv, false),
                Iteration::Aborted => break,
            };
            previous_score = score;
            best = mv;
            report(SearchInfo {
                depth: Some(if complete { depth } else { depth - 1 } as u32),
                iterations: None,
                nodes: self.nodes,
                score: Some(Score::from_internal(score)),
                best: Some(best),
                elapsed: start.elapsed(),
            });
            if complete {
                self.completed_depth = depth;
            }
            // a mate that was found does not improve with more depth
            if !complete || score.abs() >= MATE_THRESHOLD {
                break;
            }

            // each depth costs several times the previous one: estimate the next one with the
            // geometric mean of the recent growth factors
            let this_iteration = iteration_start.elapsed();
            iteration_times.push(this_iteration);
            let estimate = this_iteration.mul_f64(estimate_growth(&iteration_times));
            let remaining = limit.saturating_sub(start.elapsed());
            if remaining < estimate.mul_f64(MIN_USEFUL_FRACTION) {
                break;
            }
        }
        Some(best)
    }

    /// One iteration at the root with the window (`alpha`, `beta`). The best move of the
    /// previous iteration is searched first. A complete iteration returns a score `<= alpha` if
    /// every move failed low and `>= beta` if a move failed high.
    fn root(&mut self, pos: &Chess, depth: i32, first: Move, mut alpha: i32, beta: i32, stop: &AtomicBool) -> Iteration {
        let mut moves = self.ordered_moves(pos, encode_move(&first), 0);
        // the best move of the previous iteration always goes first
        if let Some(i) = moves.iter().position(|m| *m == first) {
            moves[..=i].rotate_right(1);
        }

        let h = hash(pos);
        self.evals[0] = if pos.is_check() { -INF } else { (self.evaluate)(pos) };
        let mut best = first;
        let mut best_score = -INF;
        for (i, m) in moves.into_iter().enumerate() {
            let mut child = pos.clone();
            child.play_unchecked(m);
            self.stack[0] = Some(piece_to(pos.turn(), &m));
            self.path.push(h);
            let score = if i == 0 {
                -self.negamax(&child, depth - 1, -beta, -alpha, 1, stop)
            } else {
                // principal variation search, as in the inner nodes
                let s = -self.negamax(&child, depth - 1, -alpha - 1, -alpha, 1, stop);
                if s > alpha && s < beta { -self.negamax(&child, depth - 1, -beta, -alpha, 1, stop) } else { s }
            };
            self.path.pop();
            if self.stopped {
                // finished moves have exact values at this depth: if one beats the first one
                // (the best of the previous iteration), it is better than it
                return if i > 0 && best != first { Iteration::Partial(alpha, best) } else { Iteration::Aborted };
            }
            best_score = best_score.max(score);
            if score > alpha {
                alpha = score;
                best = m;
                if alpha >= beta {
                    break;
                }
            }
        }
        Iteration::Complete(best_score, best)
    }

    fn check_time(&mut self, stop: &AtomicBool) {
        if self.nodes >= self.max_nodes {
            self.stopped = true;
        } else if self.nodes % TIME_CHECK_INTERVAL == 0
            && (stop.load(Ordering::Relaxed) || self.deadline.is_some_and(|d| Instant::now() >= d))
        {
            self.stopped = true;
        }
    }

    fn is_repetition(&self, pos: &Chess, h: u64) -> bool {
        // positions can only repeat since the last irreversible move
        self.path.iter().rev().take(pos.halfmoves() as usize).any(|&p| p == h)
    }

    fn negamax(&mut self, pos: &Chess, mut depth: i32, mut alpha: i32, beta: i32, ply: usize, stop: &AtomicBool) -> i32 {
        self.nodes += 1;
        self.check_time(stop);
        if self.stopped {
            return 0;
        }

        let h = hash(pos);
        if pos.halfmoves() >= 100 || pos.is_insufficient_material() || self.is_repetition(pos, h) {
            return 0;
        }

        let in_check = pos.is_check();
        if in_check && ply < MAX_PLY / 2 {
            depth += 1;
        }
        if depth <= 0 || ply >= MAX_PLY - 1 {
            return self.quiescence(pos, alpha, beta, ply, 0, stop);
        }

        let mut tt_move = 0;
        if let Some(entry) = self.tt.probe(h) {
            tt_move = entry.best;
            if entry.depth >= depth {
                let score = from_tt(entry.score, ply);
                match entry.bound {
                    Bound::Exact => return score,
                    Bound::Lower if score >= beta => return score,
                    Bound::Upper if score <= alpha => return score,
                    _ => {}
                }
            }
        }

        // the window is wider than null only in principal variation nodes: they are never pruned
        let pv = beta - alpha > 1;
        let static_eval = if in_check { -INF } else { (self.evaluate)(pos) };
        self.evals[ply] = static_eval;
        // better than two plies ago (our previous move): cutoffs are more likely, prune more
        let improving = !in_check && ply >= 2 && static_eval > self.evals[ply - 2];

        // reverse futility pruning: so far above beta that a shallow search will not come back down
        if !pv
            && !in_check
            && depth <= RFP_MAX_DEPTH
            && beta.abs() < MATE_THRESHOLD
            && static_eval - RFP_MARGIN * (depth - improving as i32) >= beta
        {
            return static_eval;
        }

        // null move: if we stay above beta even after passing, the position is good enough to prune.
        // The further above beta, the more it is reduced.
        if !pv && !in_check && depth >= 3 && static_eval >= beta && beta < MATE_THRESHOLD && self.has_pieces(pos) {
            if let Ok(null) = pos.clone().swap_turn() {
                let r = 3 + depth / 4 + ((static_eval - beta) / 200).min(3);
                self.stack[ply] = None;
                self.path.push(h);
                let score = -self.negamax(&null, depth - r, -beta, -beta + 1, ply + 1, stop);
                self.path.pop();
                if self.stopped {
                    return 0;
                }
                if score >= beta {
                    return beta;
                }
            }
        }

        let moves = self.ordered_moves(pos, tt_move, ply);
        if moves.is_empty() {
            return if in_check { -MATE_SCORE + ply as i32 } else { 0 };
        }

        let alpha_orig = alpha;
        let mut best_score = -INF;
        let mut best_move = None;
        let killers = self.killers[ply];
        // quiet moves searched before a cutoff: their history is lowered
        let mut quiets_tried = shakmaty::MoveList::new();
        for (i, m) in moves.into_iter().enumerate() {
            let mut child = pos.clone();
            child.play_unchecked(m);
            let quiet = !m.is_capture() && m.promotion().is_none();
            let gives_check = child.is_check();
            // quiet moves near the leaves that cannot change the result: skipped. The first move
            // is always searched and we must not be getting mated, so pruning never hides a mate.
            if i > 0 && !pv && quiet && !in_check && !gives_check && best_score > -MATE_THRESHOLD {
                // late move pruning: with a good ordering, the last quiet moves almost never cut
                if depth <= LMP_MAX_DEPTH && i >= lmp_threshold(depth, improving) {
                    continue;
                }
                // futility pruning: not even a positional gain would raise the score to alpha
                if depth <= FUTILITY_MAX_DEPTH && static_eval + FUTILITY_MARGIN * depth <= alpha {
                    continue;
                }
            }
            self.stack[ply] = Some(piece_to(pos.turn(), &m));
            self.path.push(h);
            let score = if i == 0 {
                -self.negamax(&child, depth - 1, -beta, -alpha, ply + 1, stop)
            } else {
                // late quiet moves are searched less deeply: with a good ordering they are rarely
                // best. Less in principal variation nodes, more when the position is not improving.
                let reduce = depth >= LMR_MIN_DEPTH
                    && i >= LMR_FIRST_MOVE
                    && quiet
                    && !in_check
                    && !gives_check
                    && !killers.contains(&Some(m));
                let r = if reduce { (lmr_reduction(depth, i) - pv as i32 + !improving as i32).clamp(0, depth - 2) } else { 0 };
                // principal variation search: a null window only checks the move is not better
                let mut s = -self.negamax(&child, depth - 1 - r, -alpha - 1, -alpha, ply + 1, stop);
                if s > alpha && r > 0 {
                    s = -self.negamax(&child, depth - 1, -alpha - 1, -alpha, ply + 1, stop);
                }
                if s > alpha && s < beta {
                    s = -self.negamax(&child, depth - 1, -beta, -alpha, ply + 1, stop);
                }
                s
            };
            self.path.pop();
            if self.stopped {
                return 0;
            }
            if score > best_score {
                best_score = score;
                best_move = Some(m);
            }
            alpha = alpha.max(score);
            if alpha >= beta {
                if !m.is_capture() {
                    let killers = &mut self.killers[ply];
                    if killers[0] != Some(m) {
                        killers[1] = killers[0];
                        killers[0] = Some(m);
                    }
                }
                if quiet {
                    self.update_quiet_histories(pos.turn(), ply, m, &quiets_tried, depth);
                }
                break;
            }
            if quiet {
                quiets_tried.push(m);
            }
        }

        let bound = if best_score <= alpha_orig {
            Bound::Upper
        } else if best_score >= beta {
            Bound::Lower
        } else {
            Bound::Exact
        };
        self.tt.store(h, TtEntry { depth, score: to_tt(best_score, ply), bound, best: best_move.as_ref().map_or(0, encode_move) });
        best_score
    }

    /// There are pieces besides pawns and king (without them null move fails because of zugzwang).
    fn has_pieces(&self, pos: &Chess) -> bool {
        let board = pos.board();
        let ours = board.by_color(pos.turn());
        (ours & !board.pawns() & !board.kings()).any()
    }

    /// Capture search to avoid the horizon effect.
    fn quiescence(&mut self, pos: &Chess, mut alpha: i32, beta: i32, ply: usize, qdepth: u32, stop: &AtomicBool) -> i32 {
        self.nodes += 1;
        self.check_time(stop);
        if self.stopped {
            return 0;
        }

        if pos.is_check() {
            // no stand-pat while in check: search every reply
            let moves = pos.legal_moves();
            if moves.is_empty() {
                return -MATE_SCORE + ply as i32;
            }
            if qdepth >= MAX_QUIESCENCE_DEPTH {
                return (self.evaluate)(pos);
            }
            let mut best = -INF;
            for m in moves {
                let mut child = pos.clone();
                child.play_unchecked(m);
                let score = -self.quiescence(&child, -beta, -alpha, ply + 1, qdepth + 1, stop);
                best = best.max(score);
                alpha = alpha.max(score);
                if alpha >= beta {
                    break;
                }
            }
            return best;
        }

        let stand_pat = (self.evaluate)(pos);
        if stand_pat >= beta || qdepth >= MAX_QUIESCENCE_DEPTH {
            return stand_pat;
        }
        alpha = alpha.max(stand_pat);

        let mut captures = pos.capture_moves();
        captures.sort_unstable_by_key(|m| -mvv_lva(m));
        for m in captures {
            // delta pruning: even winning the captured piece would not reach alpha
            let victim = m.capture().map_or(0, piece_value);
            if m.promotion().is_none() && stand_pat + victim + DELTA_MARGIN < alpha {
                continue;
            }
            // captures that lose material in the exchange are not worth searching here
            if m.promotion().is_none() && see(pos, &m) < 0 {
                continue;
            }
            let mut child = pos.clone();
            child.play_unchecked(m);
            let score = -self.quiescence(&child, -beta, -alpha, ply + 1, qdepth + 1, stop);
            if score >= beta {
                return score;
            }
            alpha = alpha.max(score);
        }
        alpha
    }

    /// Exact value of every legal move at the given depth (the low levels choose among them).
    /// Returns `None` if nodes or time run out before scoring them all: a partial list might
    /// not include the best move.
    pub fn root_scores(
        &mut self,
        pos: &Chess,
        history: &[u64],
        depth: i32,
        max_nodes: u64,
        deadline: Instant,
        stop: &AtomicBool,
    ) -> Option<Vec<(Move, i32)>> {
        self.deadline = Some(deadline);
        self.stopped = false;
        self.nodes = 0;
        self.max_nodes = max_nodes;
        self.path = history.to_vec();
        let h = hash(pos);
        let mut scores = Vec::new();
        for m in pos.legal_moves() {
            let mut child = pos.clone();
            child.play_unchecked(m);
            self.stack[0] = Some(piece_to(pos.turn(), &m));
            self.path.push(h);
            let score = -self.negamax(&child, depth - 1, -INF, INF, 1, stop);
            self.path.pop();
            if self.stopped {
                return None;
            }
            scores.push((m, score));
        }
        Some(scores)
    }

    /// Multi-line analysis (multi-PV) with iterative deepening: at each depth it finds the best
    /// move, then the best one excluding it, and so on up to `lines`. `report` is called after
    /// every completed depth; the last complete analysis is returned.
    pub fn analyze(
        &mut self,
        pos: &Chess,
        history: &[u64],
        lines: usize,
        limit: Duration,
        stop: &AtomicBool,
        report: &mut dyn FnMut(&Analysis),
    ) -> Option<Analysis> {
        let legal = pos.legal_moves();
        if legal.is_empty() || lines == 0 {
            return None;
        }
        let lines = lines.min(legal.len());
        self.deadline = Some(Instant::now() + limit);
        self.stopped = false;
        self.nodes = 0;
        self.max_nodes = u64::MAX;
        self.killers = [[None; 2]; MAX_PLY];
        self.age_history();
        self.path = history.to_vec();
        self.tt.new_search();

        let mut last = None;
        // best moves of the previous depth, tried first at the next one
        let mut previous: Vec<Move> = Vec::new();
        for depth in 1..MAX_PLY as i32 {
            let mut found: Vec<(Move, i32)> = Vec::new();
            for k in 0..lines {
                let excluded: Vec<Move> = found.iter().map(|&(m, _)| m).collect();
                let Some(result) = self.root_excluding(pos, depth, &excluded, previous.get(k).copied(), stop) else {
                    return last;
                };
                found.push(result);
            }
            // each line is searched separately, and with reductions a later line can come out
            // slightly better than an earlier one: show them best first
            found.sort_by_key(|&(_, score)| std::cmp::Reverse(score));
            previous = found.iter().map(|&(m, _)| m).collect();
            let analysis = Analysis {
                depth: depth as u32,
                lines: found
                    .iter()
                    .map(|&(m, score)| {
                        let mut child = pos.clone();
                        child.play_unchecked(m);
                        let mut moves = vec![m];
                        moves.extend(self.pv_from_tt(&child, MAX_PV_LENGTH - 1));
                        Line { moves, score: Score::from_internal(score) }
                    })
                    .collect(),
                nodes: self.nodes,
            };
            report(&analysis);
            let mate_found = found.first().is_some_and(|&(_, s)| s.abs() >= MATE_THRESHOLD);
            last = Some(analysis);
            if mate_found && lines == 1 {
                break;
            }
        }
        last
    }

    /// Best move at the root ignoring `excluded`, with a full window. `None` if time ran out.
    fn root_excluding(&mut self, pos: &Chess, depth: i32, excluded: &[Move], first: Option<Move>, stop: &AtomicBool) -> Option<(Move, i32)> {
        let mut moves: Vec<Move> = self.ordered_moves(pos, first.as_ref().map_or(0, encode_move), 0).into_iter().filter(|m| !excluded.contains(m)).collect();
        if let Some(i) = first.and_then(|f| moves.iter().position(|m| *m == f)) {
            moves[..=i].rotate_right(1);
        }
        let h = hash(pos);
        let mut best: Option<(Move, i32)> = None;
        for m in moves {
            let alpha = best.map_or(-INF, |(_, s)| s);
            let mut child = pos.clone();
            child.play_unchecked(m);
            self.stack[0] = Some(piece_to(pos.turn(), &m));
            self.path.push(h);
            let score = -self.negamax(&child, depth - 1, -INF, -alpha, 1, stop);
            self.path.pop();
            if self.stopped {
                return None;
            }
            if best.is_none_or(|(_, s)| score > s) {
                best = Some((m, score));
            }
        }
        best
    }

    /// Principal variation from `pos`, following the best moves stored in the transposition table.
    pub fn pv_from_tt(&self, pos: &Chess, max_len: usize) -> Vec<Move> {
        let mut pv = Vec::new();
        let mut pos = pos.clone();
        let mut seen = vec![hash(&pos)];
        while pv.len() < max_len {
            let Some(m) = self.tt.probe(hash(&pos)).and_then(|e| decode_move(&pos, e.best)) else { break };
            pos.play_unchecked(m);
            let h = hash(&pos);
            // a repetition would loop forever
            if seen.contains(&h) {
                break;
            }
            seen.push(h);
            pv.push(m);
        }
        pv
    }

    /// Quiescence search evaluation with no time limit (used by MCTS).
    /// Returns centipawns from the side to move's point of view.
    pub fn quiescence_eval(&mut self, pos: &Chess) -> i32 {
        self.deadline = None;
        self.stopped = false;
        let never = AtomicBool::new(false);
        self.quiescence(pos, -INF, INF, 0, 0, &never)
    }

    pub fn nodes(&self) -> u64 {
        self.nodes
    }

    /// The earlier moves the continuation history is read with: the previous one (the
    /// opponent's) and the one before (ours).
    fn previous_moves(&self, ply: usize) -> [Option<usize>; 2] {
        let at = |back: usize| ply.checked_sub(back).and_then(|p| self.stack[p]);
        [at(1), at(2)]
    }

    /// The quiet move `best` caused a cutoff: it will be tried earlier in similar positions, and
    /// the quiet moves searched before it, later. Its refutation of the previous move is kept.
    fn update_quiet_histories(&mut self, color: shakmaty::Color, ply: usize, best: Move, tried: &[Move], depth: i32) {
        let bonus = history_bonus(depth);
        let previous = self.previous_moves(ply);
        for (m, bonus) in std::iter::once((&best, bonus)).chain(tried.iter().map(|m| (m, -bonus))) {
            if let Some(from) = m.from() {
                apply_gravity(&mut self.history[color as usize][from.to_usize()][m.to().to_usize()], bonus);
            }
            let index = piece_to(color, m);
            for earlier in previous.into_iter().flatten() {
                apply_gravity(&mut self.continuation[earlier][index], bonus);
            }
        }
        if let Some(previous) = previous[0] {
            self.counter_moves[previous] = Some(best);
        }
    }

    /// Halves the history between searches so recent cutoffs weigh more than old ones.
    fn age_history(&mut self) {
        for value in self.history.iter_mut().flatten().flatten() {
            *value /= 2;
        }
    }

    /// Ordering value of a quiet move: its history plus its continuation histories.
    fn quiet_score(&self, color: shakmaty::Color, m: &Move, previous: [Option<usize>; 2]) -> i32 {
        let index = piece_to(color, m);
        let history = m.from().map_or(0, |from| self.history[color as usize][from.to_usize()][m.to().to_usize()]);
        history + previous.into_iter().flatten().map(|earlier| self.continuation[earlier][index]).sum::<i32>()
    }

    /// Legal moves, most promising first. `tt_move` is the encoded move of the transposition table
    /// (or of the previous iteration), 0 if there is none.
    fn ordered_moves(&self, pos: &Chess, tt_move: u16, ply: usize) -> shakmaty::MoveList {
        let killers = self.killers.get(ply).copied().unwrap_or([None; 2]);
        let color = pos.turn();
        let previous = self.previous_moves(ply);
        let counter = previous[0].and_then(|p| self.counter_moves[p]);
        let mut moves = pos.legal_moves();
        moves.sort_by_cached_key(|m| {
            let score = if tt_move != 0 && encode_move(m) == tt_move {
                ORDER_TT
            } else if m.is_capture() {
                // captures that lose material go after every quiet move
                if see(pos, m) >= 0 { ORDER_GOOD_CAPTURE + mvv_lva(m) } else { ORDER_BAD_CAPTURE + mvv_lva(m) }
            } else if m.is_promotion() {
                ORDER_PROMOTION
            } else if killers[0] == Some(*m) {
                ORDER_KILLER
            } else if killers[1] == Some(*m) {
                ORDER_KILLER - 1
            } else if counter == Some(*m) {
                ORDER_COUNTER
            } else {
                // the rest of the quiet moves, by how often they caused cutoffs
                self.quiet_score(color, m, previous)
            };
            -score
        });
        moves
    }
}

/// Maximum nodes per move and error margin (centipawns) of each level, from 1 to 9.
/// Limiting nodes instead of depth makes strength grow gradually: one more ply of depth is too
/// big a jump between levels. Level 10 has no limits.
const LEVELS: [(u64, i32); 9] = [
    (260, 250),
    (380, 200),
    (600, 160),
    (850, 125),
    (1_300, 95),
    (1_800, 70),
    (3_000, 50),
    (4_000, 30),
    (8_000, 15),
];

/// Maximum depth at which every move is scored on the low levels. Without a cap, the transposition
/// table lets the search complete ever greater depths with few nodes, and scoring every move at that
/// depth can blow up.
const MAX_SCORES_DEPTH: i32 = 6;
/// Nodes for scoring the moves, as a multiple of the level's budget (with a minimum).
const SCORES_NODES_FACTOR: u64 = 20;
const MIN_SCORES_NODES: u64 = 20_000;

/// Picks at random among the moves no worse than the best by more than `margin` centipawns,
/// favouring the better ones: it mimics human mistakes.
/// Never picks a move that gets mated if there is an alternative.
fn pick_with_margin(scores: &[(Move, i32)], margin: i32, rng: &mut impl Rng) -> Option<Move> {
    let best = scores.iter().map(|&(_, s)| s).max()?;
    let candidates: Vec<(Move, f64)> = scores
        .iter()
        .filter(|&&(_, s)| s >= best - margin && (s > -MATE_THRESHOLD || s == best))
        .map(|&(m, s)| (m, (-(best - s) as f64 / (margin as f64 / 3.0).max(1.0)).exp()))
        .collect();
    let total: f64 = candidates.iter().map(|(_, w)| w).sum();
    let mut target = rng.random_range(0.0..total);
    for &(m, w) in &candidates {
        if target < w {
            return Some(m);
        }
        target -= w;
    }
    candidates.last().map(|&(m, _)| m)
}

/// MiniMax player.
pub struct MiniMaxEngine {
    search: AlphaBeta,
    level: u8,
}

impl MiniMaxEngine {
    pub fn new() -> MiniMaxEngine {
        MiniMaxEngine { search: AlphaBeta::new(), level: MAX_LEVEL }
    }

    pub fn with_eval(evaluate: EvalFn) -> MiniMaxEngine {
        MiniMaxEngine { search: AlphaBeta::new().with_eval(evaluate), level: MAX_LEVEL }
    }
}

impl Default for MiniMaxEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine for MiniMaxEngine {
    fn name(&self) -> &'static str {
        "MiniMax"
    }

    fn choose(
        &mut self,
        ctx: &GameContext,
        limit: Duration,
        stop: &AtomicBool,
        report: &mut dyn FnMut(SearchInfo),
    ) -> Option<Move> {
        if self.level >= MAX_LEVEL {
            self.search.max_nodes = u64::MAX;
            return self.search.search(ctx.pos, ctx.history, limit, stop, report);
        }
        let start = Instant::now();
        let (nodes, margin) = LEVELS[self.level.max(1) as usize - 1];
        self.search.max_nodes = nodes;
        let best = self.search.search(ctx.pos, ctx.history, limit, stop, report)?;
        // the previous search leaves the transposition table full: scoring every move at the
        // reached depth is usually cheap, but it is bounded just in case
        let depth = self.search.completed_depth.clamp(1, MAX_SCORES_DEPTH);
        let budget = (nodes * SCORES_NODES_FACTOR).max(MIN_SCORES_NODES);
        let scores = self.search.root_scores(ctx.pos, ctx.history, depth, budget, start + limit, stop);
        Some(scores.and_then(|s| pick_with_margin(&s, margin, &mut rand::rng())).unwrap_or(best))
    }

    fn reset(&mut self) {
        self.search = AlphaBeta::new().with_eval(self.search.evaluate);
    }

    fn set_level(&mut self, level: u8) {
        self.level = level.clamp(1, MAX_LEVEL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;
    use shakmaty::Square;

    fn mv(to: Square) -> Move {
        Move::Normal { role: Role::Knight, from: Square::B1, capture: None, to, promotion: None }
    }

    fn see_of(fen: &str, uci: &str) -> i32 {
        use shakmaty::{CastlingMode, fen::Fen, uci::UciMove};
        let pos: Chess = Fen::from_ascii(fen.as_bytes()).unwrap().into_position(CastlingMode::Standard).unwrap();
        let m = UciMove::from_ascii(uci.as_bytes()).unwrap().to_move(&pos).unwrap();
        see(&pos, &m)
    }

    #[test]
    fn static_exchange_evaluation() {
        // an undefended pawn is won
        assert_eq!(see_of("4k3/8/8/4p3/8/5N2/8/4K3 w - - 0 1", "f3e5"), 100);
        // a pawn defended by a pawn costs the knight
        assert_eq!(see_of("4k3/8/3p4/4p3/8/5N2/8/4K3 w - - 0 1", "f3e5"), -220);
        // doubled rooks: the rook behind (x-ray) recaptures, so the pawn is won
        assert_eq!(see_of("4k3/4r3/8/4p3/8/8/4R3/4R1K1 w - - 0 1", "e2e5"), 100);
        // with a single rook the exchange loses the exchange for a pawn
        assert_eq!(see_of("4k3/4r3/8/4p3/8/8/4R3/6K1 w - - 0 1", "e2e5"), -400);
        // a quiet move to an attacked square loses the piece
        assert_eq!(see_of("4k3/8/3p4/8/8/5N2/8/4K3 w - - 0 1", "f3e5"), -320);
    }

    #[test]
    fn margin_never_picks_moves_far_from_the_best() {
        let scores = [(mv(Square::A3), 50), (mv(Square::C3), 20), (mv(Square::D2), -300), (mv(Square::A3), -MATE_SCORE + 3)];
        let mut rng = StdRng::seed_from_u64(1);
        for _ in 0..200 {
            let m = pick_with_margin(&scores, 40, &mut rng).unwrap();
            assert!(m.to() == Square::A3 || m.to() == Square::C3);
        }
    }

    #[test]
    fn margin_avoids_getting_mated() {
        let scores = [(mv(Square::A3), 10), (mv(Square::C3), -MATE_SCORE + 2)];
        let mut rng = StdRng::seed_from_u64(2);
        for _ in 0..100 {
            assert_eq!(pick_with_margin(&scores, 1_000_000, &mut rng).unwrap().to(), Square::A3);
        }
    }
}
