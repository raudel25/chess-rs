//! MiniMax con poda alfa-beta (negamax).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use shakmaty::{Chess, Move, Position, Role};

use crate::engine::{Engine, GameContext, Score, SearchInfo, hash};
use crate::eval::{INF, MATE_SCORE, MATE_THRESHOLD, evaluate_static, piece_value};

const MAX_PLY: usize = 128;
const MAX_QUIESCENCE_DEPTH: u32 = 16;
const DELTA_MARGIN: i32 = 200;
const TT_MAX_ENTRIES: usize = 4_000_000;
/// Cada cuantos nodos se comprueba el reloj.
const TIME_CHECK_INTERVAL: u64 = 2048;

#[derive(Clone, Copy, PartialEq)]
enum Bound {
    Exact,
    Lower,
    Upper,
}

#[derive(Clone, Copy)]
struct TtEntry {
    depth: i32,
    score: i32,
    bound: Bound,
    best: Option<Move>,
}

/// Valor de ordenacion MVV-LVA (victima mas valiosa, atacante menos valioso).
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

// Las puntuaciones de mate dependen de la distancia a la raiz: en la tabla se guardan relativas al nodo.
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

pub struct AlphaBeta {
    tt: HashMap<u64, TtEntry>,
    killers: [[Option<Move>; 2]; MAX_PLY],
    nodes: u64,
    deadline: Option<Instant>,
    stopped: bool,
    /// Hashes de la partida + del camino actual de la busqueda.
    path: Vec<u64>,
}

impl Default for AlphaBeta {
    fn default() -> Self {
        Self::new()
    }
}

impl AlphaBeta {
    pub fn new() -> AlphaBeta {
        AlphaBeta {
            tt: HashMap::new(),
            killers: [[None; 2]; MAX_PLY],
            nodes: 0,
            deadline: None,
            stopped: false,
            path: Vec::new(),
        }
    }

    /// Busqueda con iterative deepening hasta agotar el tiempo.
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
        self.path = history.to_vec();
        if self.tt.len() > TT_MAX_ENTRIES {
            self.tt.clear();
        }

        for depth in 1..MAX_PLY as i32 {
            let Some((score, mv)) = self.root(pos, depth, best, stop) else {
                break;
            };
            best = mv;
            report(SearchInfo {
                depth: Some(depth as u32),
                iterations: None,
                nodes: self.nodes,
                score: Some(Score::from_internal(score)),
                best: Some(best),
                elapsed: start.elapsed(),
            });
            // un mate encontrado no mejora con mas profundidad; y la siguiente
            // iteracion tarda varias veces mas, asi que probablemente no terminaria
            if score.abs() >= MATE_THRESHOLD || start.elapsed() > limit.mul_f32(0.55) {
                break;
            }
        }
        Some(best)
    }

    /// Una iteracion en la raiz. Devuelve `None` si se agoto el tiempo.
    fn root(&mut self, pos: &Chess, depth: i32, first: Move, stop: &AtomicBool) -> Option<(i32, Move)> {
        let mut moves = self.ordered_moves(pos, Some(first), 0);
        // la mejor jugada de la iteracion anterior va siempre primero
        if let Some(i) = moves.iter().position(|m| *m == first) {
            moves[..=i].rotate_right(1);
        }

        let h = hash(pos);
        let (mut alpha, beta) = (-INF, INF);
        let mut best = first;
        for m in moves {
            let mut child = pos.clone();
            child.play_unchecked(m);
            self.path.push(h);
            let score = -self.negamax(&child, depth - 1, -beta, -alpha, 1, stop);
            self.path.pop();
            if self.stopped {
                return None;
            }
            if score > alpha {
                alpha = score;
                best = m;
            }
        }
        Some((alpha, best))
    }

    fn check_time(&mut self, stop: &AtomicBool) {
        if self.nodes % TIME_CHECK_INTERVAL == 0
            && (stop.load(Ordering::Relaxed) || self.deadline.is_some_and(|d| Instant::now() >= d))
        {
            self.stopped = true;
        }
    }

    fn is_repetition(&self, pos: &Chess, h: u64) -> bool {
        // solo pueden repetirse posiciones desde la ultima jugada irreversible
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

        let mut tt_move = None;
        if let Some(entry) = self.tt.get(&h) {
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

        // null move: si pasando el turno seguimos por encima de beta, la posicion es tan buena que se poda
        if !in_check && depth >= 3 && beta < MATE_THRESHOLD && self.has_pieces(pos) {
            if let Ok(null) = pos.clone().swap_turn() {
                self.path.push(h);
                let score = -self.negamax(&null, depth - 3, -beta, -beta + 1, ply + 1, stop);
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
        for m in moves {
            let mut child = pos.clone();
            child.play_unchecked(m);
            self.path.push(h);
            let score = -self.negamax(&child, depth - 1, -beta, -alpha, ply + 1, stop);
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
                break;
            }
        }

        let bound = if best_score <= alpha_orig {
            Bound::Upper
        } else if best_score >= beta {
            Bound::Lower
        } else {
            Bound::Exact
        };
        self.tt.insert(h, TtEntry { depth, score: to_tt(best_score, ply), bound, best: best_move });
        best_score
    }

    /// Hay piezas aparte de peones y rey (sin ellas el null move falla por zugzwang).
    fn has_pieces(&self, pos: &Chess) -> bool {
        let board = pos.board();
        let ours = board.by_color(pos.turn());
        (ours & !board.pawns() & !board.kings()).any()
    }

    /// Busqueda de capturas para evitar el efecto horizonte.
    fn quiescence(&mut self, pos: &Chess, mut alpha: i32, beta: i32, ply: usize, qdepth: u32, stop: &AtomicBool) -> i32 {
        self.nodes += 1;
        self.check_time(stop);
        if self.stopped {
            return 0;
        }

        if pos.is_check() {
            // en jaque no se puede "plantar": se buscan todas las respuestas
            let moves = pos.legal_moves();
            if moves.is_empty() {
                return -MATE_SCORE + ply as i32;
            }
            if qdepth >= MAX_QUIESCENCE_DEPTH {
                return evaluate_static(pos);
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

        let stand_pat = evaluate_static(pos);
        if stand_pat >= beta || qdepth >= MAX_QUIESCENCE_DEPTH {
            return stand_pat;
        }
        alpha = alpha.max(stand_pat);

        let mut captures = pos.capture_moves();
        captures.sort_unstable_by_key(|m| -mvv_lva(m));
        for m in captures {
            // delta pruning: ni ganando la pieza capturada se alcanza alpha
            let victim = m.capture().map_or(0, piece_value);
            if m.promotion().is_none() && stand_pat + victim + DELTA_MARGIN < alpha {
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

    /// Evaluacion con quiescence search, sin limite de tiempo (la usa MCTS).
    /// Devuelve centipeones desde la perspectiva del jugador que mueve.
    pub fn quiescence_eval(&mut self, pos: &Chess) -> i32 {
        self.deadline = None;
        self.stopped = false;
        let never = AtomicBool::new(false);
        self.quiescence(pos, -INF, INF, 0, 0, &never)
    }

    pub fn nodes(&self) -> u64 {
        self.nodes
    }

    fn ordered_moves(&self, pos: &Chess, tt_move: Option<Move>, ply: usize) -> shakmaty::MoveList {
        let killers = self.killers.get(ply).copied().unwrap_or([None; 2]);
        let mut moves = pos.legal_moves();
        moves.sort_by_cached_key(|m| {
            let score = if Some(*m) == tt_move {
                100_000
            } else if m.is_capture() {
                10_000 + mvv_lva(m)
            } else if m.is_promotion() {
                9_000
            } else if killers.contains(&Some(*m)) {
                8_000
            } else {
                0
            };
            -score
        });
        moves
    }
}

/// Jugador MiniMax.
pub struct MiniMaxEngine {
    search: AlphaBeta,
}

impl MiniMaxEngine {
    pub fn new() -> MiniMaxEngine {
        MiniMaxEngine { search: AlphaBeta::new() }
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
        self.search.search(ctx.pos, ctx.history, limit, stop, report)
    }

    fn reset(&mut self) {
        self.search = AlphaBeta::new();
    }
}
