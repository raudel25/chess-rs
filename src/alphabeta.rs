//! MiniMax con poda alfa-beta (negamax).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rand::Rng;
use shakmaty::{Chess, Move, Position, Role};

use crate::engine::{Engine, GameContext, MAX_LEVEL, Score, SearchInfo, hash};
use crate::eval::{INF, MATE_SCORE, MATE_THRESHOLD, evaluate_static, piece_value};

const MAX_PLY: usize = 128;
const MAX_QUIESCENCE_DEPTH: u32 = 16;
const DELTA_MARGIN: i32 = 200;
const TT_MAX_ENTRIES: usize = 4_000_000;
/// Cada cuantos nodos se comprueba el reloj.
const TIME_CHECK_INTERVAL: u64 = 2048;
/// No se empieza un nivel si el tiempo restante no llega a esta fraccion de su costo estimado:
/// no alcanzaria ni para terminar de analizar la mejor jugada anterior, asi que no aportaria nada.
const MIN_USEFUL_FRACTION: f64 = 0.4;
/// Limites del factor de crecimiento estimado entre un nivel y el siguiente. Medido en varias
/// posiciones: mediana ~2.4, pero con saltos aislados de hasta ~9 (efecto par/impar, tabla de transposicion).
const MIN_GROWTH: f64 = 1.5;
const MAX_GROWTH: f64 = 5.0;
/// Crecimientos recientes que se promedian para la estimacion.
const GROWTH_WINDOW: usize = 3;
/// Por debajo de esta duracion el tiempo de un nivel es demasiado ruidoso para estimar.
const MIN_MEASURABLE: Duration = Duration::from_millis(2);

/// Resultado de una iteracion en la raiz.
enum Iteration {
    /// Se analizaron todas las jugadas.
    Complete(i32, Move),
    /// Se acabo el tiempo, pero una jugada ya analizada supera a la mejor de la iteracion anterior.
    Partial(i32, Move),
    /// Se acabo el tiempo sin informacion util.
    Aborted,
}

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

/// Crecimiento esperado del costo del siguiente nivel a partir de los tiempos de los anteriores.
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

/// Funcion de evaluacion estatica: centipeones desde la perspectiva del jugador que mueve.
pub type EvalFn = fn(&Chess) -> i32;

pub struct AlphaBeta {
    evaluate: EvalFn,
    tt: HashMap<u64, TtEntry>,
    killers: [[Option<Move>; 2]; MAX_PLY],
    nodes: u64,
    deadline: Option<Instant>,
    stopped: bool,
    /// Hashes de la partida + del camino actual de la busqueda.
    path: Vec<u64>,
    /// Nodos maximos por busqueda (niveles de juego).
    max_nodes: u64,
    /// Ultima profundidad completada en la busqueda actual.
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
            tt: HashMap::new(),
            killers: [[None; 2]; MAX_PLY],
            nodes: 0,
            deadline: None,
            stopped: false,
            path: Vec::new(),
            max_nodes: u64::MAX,
            completed_depth: 0,
        }
    }

    /// Cambia la funcion de evaluacion (para comparar evaluaciones entre si).
    pub fn with_eval(mut self, evaluate: EvalFn) -> AlphaBeta {
        self.evaluate = evaluate;
        self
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

        let mut iteration_times: Vec<Duration> = Vec::new();
        self.completed_depth = 0;
        for depth in 1..MAX_PLY as i32 {
            let iteration_start = Instant::now();
            let (score, mv, complete) = match self.root(pos, depth, best, stop) {
                Iteration::Complete(score, mv) => (score, mv, true),
                Iteration::Partial(score, mv) => (score, mv, false),
                Iteration::Aborted => break,
            };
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
            // un mate encontrado no mejora con mas profundidad
            if !complete || score.abs() >= MATE_THRESHOLD {
                break;
            }

            // cada nivel cuesta varias veces mas que el anterior: se estima el siguiente con la
            // media geometrica de los crecimientos recientes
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

    /// Una iteracion en la raiz. La mejor jugada de la iteracion anterior se analiza primero.
    fn root(&mut self, pos: &Chess, depth: i32, first: Move, stop: &AtomicBool) -> Iteration {
        let mut moves = self.ordered_moves(pos, Some(first), 0);
        // la mejor jugada de la iteracion anterior va siempre primero
        if let Some(i) = moves.iter().position(|m| *m == first) {
            moves[..=i].rotate_right(1);
        }

        let h = hash(pos);
        let (mut alpha, beta) = (-INF, INF);
        let mut best = first;
        for (i, m) in moves.into_iter().enumerate() {
            let mut child = pos.clone();
            child.play_unchecked(m);
            self.path.push(h);
            let score = -self.negamax(&child, depth - 1, -beta, -alpha, 1, stop);
            self.path.pop();
            if self.stopped {
                // las jugadas ya terminadas tienen valores exactos a esta profundidad: si alguna
                // supera a la primera (la mejor de la iteracion anterior), es mejor que ella
                return if i > 0 && best != first { Iteration::Partial(alpha, best) } else { Iteration::Aborted };
            }
            if score > alpha {
                alpha = score;
                best = m;
            }
        }
        Iteration::Complete(alpha, best)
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

    /// Valor exacto de cada jugada legal a la profundidad dada (los niveles bajos eligen entre ellas).
    /// Devuelve `None` si se agotan los nodos o el tiempo antes de puntuarlas todas: una lista
    /// parcial podria no incluir la mejor jugada.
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

/// Nodos maximos por jugada y margen de error (centipeones) de cada nivel, del 1 al 9.
/// Limitar nodos en lugar de profundidad hace que la fuerza crezca de forma gradual: una jugada
/// mas de profundidad es un salto demasiado grande entre niveles. En el 10 no hay limites.
const LEVELS: [(u64, i32); 9] = [
    (400, 250),
    (700, 200),
    (1_200, 160),
    (2_000, 125),
    (3_500, 95),
    (6_000, 70),
    (10_000, 50),
    (17_000, 30),
    (30_000, 15),
];

/// Profundidad maxima a la que se puntuan todas las jugadas en los niveles bajos. Sin tope, la tabla
/// de transposicion permite completar profundidades cada vez mayores con pocos nodos y el coste de
/// puntuar cada jugada a esa profundidad puede crecer sin control.
const MAX_SCORES_DEPTH: i32 = 6;
/// Nodos para puntuar las jugadas, en multiplos del presupuesto del nivel (con un minimo).
const SCORES_NODES_FACTOR: u64 = 20;
const MIN_SCORES_NODES: u64 = 20_000;

/// Elige al azar entre las jugadas que no son peores que la mejor en mas de `margin`
/// centipeones, con mas probabilidad cuanto mejores son: imita los errores de un humano.
/// Nunca elige una jugada que pierda por mate si hay alternativa.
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

/// Jugador MiniMax.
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
        // la busqueda anterior deja la tabla de transposicion llena: puntuar cada jugada a la
        // profundidad alcanzada suele ser barato, pero se limita por si acaso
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
