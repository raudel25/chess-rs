//! Chess engines: MiniMax (alpha-beta), Monte Carlo Tree Search, greedy, random and Stockfish.

pub mod alphabeta;
pub mod engine;
pub mod eval;
mod eval_params;
pub mod game;
pub mod mcts;
pub mod pgn;
pub mod players;
pub mod puzzle;
pub mod review;
pub mod stockfish;
pub mod tt;

pub use engine::{Engine, GameContext, MAX_LEVEL, Score, SearchInfo};

use std::fmt;

/// Available player types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PlayerKind {
    Human,
    Random,
    Greedy,
    MiniMax,
    Mcts,
    Stockfish,
}

impl PlayerKind {
    pub const ALL: [PlayerKind; 6] = [
        PlayerKind::Human,
        PlayerKind::Random,
        PlayerKind::Greedy,
        PlayerKind::MiniMax,
        PlayerKind::Mcts,
        PlayerKind::Stockfish,
    ];

    pub fn from_name(name: &str) -> Option<PlayerKind> {
        match name.to_ascii_lowercase().as_str() {
            "human" | "humano" => Some(PlayerKind::Human),
            "random" | "aleatorio" => Some(PlayerKind::Random),
            "greedy" | "voraz" => Some(PlayerKind::Greedy),
            "minimax" => Some(PlayerKind::MiniMax),
            "mcts" => Some(PlayerKind::Mcts),
            "stockfish" => Some(PlayerKind::Stockfish),
            _ => None,
        }
    }

    /// Creates the matching engine with a level between 1 and `MAX_LEVEL` (`None` for the human).
    pub fn create_engine(self, level: u8) -> Result<Option<Box<dyn Engine>>, stockfish::StockfishError> {
        let mut engine: Box<dyn Engine> = match self {
            PlayerKind::Human => return Ok(None),
            PlayerKind::Random => Box::new(players::RandomEngine),
            PlayerKind::Greedy => Box::new(players::GreedyEngine),
            PlayerKind::MiniMax => Box::new(alphabeta::MiniMaxEngine::new()),
            PlayerKind::Mcts => Box::new(mcts::MctsEngine::new()),
            PlayerKind::Stockfish => Box::new(stockfish::StockfishEngine::new(level)?),
        };
        engine.set_level(level);
        Ok(Some(engine))
    }

    /// Whether the engine has playing levels.
    pub fn has_levels(self) -> bool {
        matches!(self, PlayerKind::MiniMax | PlayerKind::Mcts | PlayerKind::Stockfish)
    }

    /// Whether the engine uses the time per move (the simple ones answer instantly).
    pub fn uses_time(self) -> bool {
        matches!(self, PlayerKind::MiniMax | PlayerKind::Mcts | PlayerKind::Stockfish)
    }
}

/// English name, for logs and the command line. The interface translates the names itself.
impl fmt::Display for PlayerKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PlayerKind::Human => "Human",
            PlayerKind::Random => "Random",
            PlayerKind::Greedy => "Greedy",
            PlayerKind::MiniMax => "MiniMax",
            PlayerKind::Mcts => "MCTS",
            PlayerKind::Stockfish => "Stockfish",
        })
    }
}
