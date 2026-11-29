//! Tipos comunes a todos los motores.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use shakmaty::zobrist::{Zobrist64, ZobristHash};
use shakmaty::{Chess, EnPassantMode, Move};

use crate::eval::{MATE_SCORE, MATE_THRESHOLD};

/// Hash Zobrist de una posicion.
#[inline]
pub fn hash(pos: &Chess) -> u64 {
    pos.zobrist_hash::<Zobrist64>(EnPassantMode::Legal).0
}

/// Estado de la partida que recibe un motor.
pub struct GameContext<'a> {
    /// Posicion inicial de la partida.
    pub start: &'a Chess,
    /// Jugadas hechas desde la posicion inicial.
    pub moves: &'a [Move],
    /// Posicion actual.
    pub pos: &'a Chess,
    /// Hashes de todas las posiciones anteriores a la actual (para detectar repeticiones).
    pub history: &'a [u64],
}

/// Puntuacion desde la perspectiva del jugador que mueve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Score {
    /// Centipeones.
    Cp(i32),
    /// Mate en N jugadas (negativo si nos dan mate).
    Mate(i32),
}

impl Score {
    /// Convierte una puntuacion interna de busqueda.
    pub fn from_internal(score: i32) -> Score {
        if score >= MATE_THRESHOLD {
            Score::Mate((MATE_SCORE - score + 1) / 2)
        } else if score <= -MATE_THRESHOLD {
            Score::Mate(-(MATE_SCORE + score + 1) / 2)
        } else {
            Score::Cp(score)
        }
    }

    pub fn negate(self) -> Score {
        match self {
            Score::Cp(cp) => Score::Cp(-cp),
            Score::Mate(n) => Score::Mate(-n),
        }
    }
}

/// Informacion de progreso que un motor reporta mientras piensa.
#[derive(Clone, Debug, Default)]
pub struct SearchInfo {
    /// Profundidad completada (alfa-beta / Stockfish).
    pub depth: Option<u32>,
    /// Iteraciones del arbol (MCTS).
    pub iterations: Option<u64>,
    pub nodes: u64,
    pub score: Option<Score>,
    pub best: Option<Move>,
    pub elapsed: Duration,
}

pub trait Engine: Send {
    fn name(&self) -> &'static str;

    /// Elige una jugada. Debe terminar antes de `limit` o en cuanto `stop` se active.
    fn choose(
        &mut self,
        ctx: &GameContext,
        limit: Duration,
        stop: &AtomicBool,
        report: &mut dyn FnMut(SearchInfo),
    ) -> Option<Move>;

    /// Se llama al empezar una partida nueva o al deshacer jugadas.
    fn reset(&mut self) {}
}
