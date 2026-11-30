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

    /// Nivel de juego entre 1 y `MAX_LEVEL` (fuerza completa). Los motores sin niveles lo ignoran.
    fn set_level(&mut self, _level: u8) {}
}

/// Nivel de fuerza completa.
pub const MAX_LEVEL: u8 = 10;

/// Maximo por defecto que piensa un motor por jugada con reloj: mas tiempo apenas lo hace mas fuerte
/// contra una persona y la partida se vuelve lenta (con 60 minutos llegaba a ~2 minutos por jugada).
pub const DEFAULT_MAX_MOVE_TIME: Duration = Duration::from_secs(5);

/// Tiempo para una jugada cuando se juega con reloj: se reparte como si quedaran ~40 jugadas, se
/// aprovecha la mitad del incremento y nunca se pasa de `max` ni de la mitad de lo que queda.
pub fn allocate_time(remaining: Duration, increment: Duration, max: Duration) -> Duration {
    let planned = (remaining / 40 + increment / 2).min(max);
    let cap = (remaining / 2).saturating_sub(Duration::from_millis(30));
    planned.min(cap).max(Duration::from_millis(20))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocate_time_spreads_the_clock() {
        let max = DEFAULT_MAX_MOVE_TIME;
        // 3 minutos sin incremento: 4,5 s
        assert_eq!(allocate_time(Duration::from_secs(180), Duration::ZERO, max), Duration::from_millis(4_500));
        // 1+2: 1,5 s + la mitad del incremento
        assert_eq!(allocate_time(Duration::from_secs(60), Duration::from_secs(2), max), Duration::from_millis(2_500));
        // con mucho tiempo, nunca mas del maximo
        assert_eq!(allocate_time(Duration::from_secs(3600), Duration::from_secs(10), max), max);
        assert_eq!(allocate_time(Duration::from_secs(3600), Duration::ZERO, Duration::from_secs(30)), Duration::from_secs(30));
        // con poco tiempo no se gasta mas de la mitad
        assert!(allocate_time(Duration::from_secs(1), Duration::from_secs(5), max) <= Duration::from_millis(470));
    }
}
