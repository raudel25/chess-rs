//! Tactical puzzles: a position, the solution and its theme.
//!
//! The embedded collection (`assets/puzzles.txt`) is generated with our own engine by
//! `examples/make_puzzles.rs`. Each line is `FEN;solution moves in UCI;theme`, where the
//! solution alternates the solver's moves and the opponent's replies and ends with a solver move.

use shakmaty::uci::UciMove;
use shakmaty::{Chess, Move, Position};

use crate::pgn::parse_fen;

/// Puzzles bundled with the application.
pub const BUNDLED: &str = include_str!("../assets/puzzles.txt");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    /// Mate in N moves.
    Mate(u8),
    /// Wins material.
    Material,
}

impl Theme {
    fn parse(text: &str) -> Option<Theme> {
        match text {
            "material" => Some(Theme::Material),
            _ => text.strip_prefix("mate").and_then(|n| n.parse().ok()).filter(|&n| (1..=5).contains(&n)).map(Theme::Mate),
        }
    }

    pub fn code(self) -> String {
        match self {
            Theme::Mate(n) => format!("mate{n}"),
            Theme::Material => "material".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Puzzle {
    pub start: Chess,
    pub solution: Vec<Move>,
    pub theme: Theme,
}

impl Puzzle {
    /// Parses one `FEN;moves;theme` line, checking that the solution is legal.
    pub fn parse(line: &str) -> Result<Puzzle, String> {
        let mut parts = line.split(';');
        let (Some(fen), Some(moves), Some(theme), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
            return Err(format!("expected 'FEN;moves;theme': {line}"));
        };
        let start = parse_fen(fen).map_err(|e| e.to_string())?;
        let theme = Theme::parse(theme.trim()).ok_or_else(|| format!("unknown theme: {theme}"))?;
        let mut pos = start.clone();
        let mut solution = Vec::new();
        for uci in moves.split_whitespace() {
            let m = UciMove::from_ascii(uci.as_bytes())
                .ok()
                .and_then(|u| u.to_move(&pos).ok())
                .ok_or_else(|| format!("illegal solution move {uci} in {fen}"))?;
            pos.play_unchecked(m);
            solution.push(m);
        }
        if solution.len() % 2 == 0 {
            return Err(format!("the solution must end with a solver move: {line}"));
        }
        Ok(Puzzle { start, solution, theme })
    }

    /// Serialises the puzzle in the same format `parse` reads.
    pub fn to_line(&self) -> String {
        let moves: Vec<String> = self.solution.iter().map(|m| m.to_uci(shakmaty::CastlingMode::Standard).to_string()).collect();
        format!("{};{};{}", crate::pgn::to_fen(&self.start), moves.join(" "), self.theme.code())
    }

    /// Number of moves the solver has to find.
    pub fn solver_moves(&self) -> usize {
        self.solution.len().div_ceil(2)
    }

    /// Whether `m`, played in `pos` at step `step` of the solution, is correct. Any mate is also
    /// accepted as the last move.
    pub fn is_correct(&self, pos: &Chess, step: usize, m: Move) -> bool {
        if self.solution.get(step) == Some(&m) {
            return true;
        }
        if step + 1 == self.solution.len() {
            let mut after = pos.clone();
            after.play_unchecked(m);
            return after.is_checkmate();
        }
        false
    }
}

/// Parses a collection, one puzzle per line (empty lines and `#` comments are skipped).
pub fn parse_collection(text: &str) -> Result<Vec<Puzzle>, String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(Puzzle::parse).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_checks_a_puzzle() {
        // queen sacrifice: 1. Qe8+ Rxe8 2. Rxe8#
        let puzzle = Puzzle::parse("r5k1/5ppp/8/8/8/8/4QPPP/4R1K1 w - - 0 1;e2e8 a8e8 e1e8;mate2").unwrap();
        assert_eq!(puzzle.theme, Theme::Mate(2));
        assert_eq!(puzzle.solver_moves(), 2);
        let first = puzzle.solution[0];
        assert!(puzzle.is_correct(&puzzle.start, 0, first));
        let wrong = UciMove::from_ascii(b"h2h3").unwrap().to_move(&puzzle.start).unwrap();
        assert!(!puzzle.is_correct(&puzzle.start, 0, wrong));
        assert_eq!(Puzzle::parse(&puzzle.to_line()).unwrap(), puzzle);
    }

    #[test]
    fn rejects_bad_lines() {
        assert!(Puzzle::parse("8/8/8/8/8/8/8/8 w - - 0 1;e2e4;mate1").is_err());
        assert!(Puzzle::parse("r5k1/5ppp/8/8/8/8/4QPPP/4R1K1 w - - 0 1;e2e8 a8e8;mate2").is_err());
        assert!(Puzzle::parse("r5k1/5ppp/8/8/8/8/4QPPP/4R1K1 w - - 0 1;e2e8 a8e8 e1e8;fork").is_err());
    }

    #[test]
    fn bundled_collection_is_valid() {
        let puzzles = parse_collection(BUNDLED).expect("the bundled puzzles parse");
        assert!(!puzzles.is_empty());
        for puzzle in &puzzles {
            let mut pos = puzzle.start.clone();
            for &m in &puzzle.solution {
                pos.play_unchecked(m);
            }
            if let Theme::Mate(n) = puzzle.theme {
                assert!(pos.is_checkmate(), "{} does not end in mate", puzzle.to_line());
                assert_eq!(puzzle.solver_moves(), n as usize);
            }
        }
        let mut fens: Vec<String> = puzzles.iter().map(|p| crate::pgn::to_fen(&p.start)).collect();
        fens.sort();
        fens.dedup();
        assert_eq!(fens.len(), puzzles.len(), "repeated puzzles");
    }
}
