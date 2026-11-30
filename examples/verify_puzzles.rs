//! Checks the bundled puzzles against Stockfish, an engine independent of ours.
//! cargo run --release --example verify_puzzles
//!
//! Mates must be confirmed with the same length; material puzzles must have Stockfish's best move
//! as their solution (otherwise another move wins too and the puzzle is ambiguous).
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use chess_rs::{Engine, Score, game::Game, puzzle::{parse_collection, BUNDLED, Theme}, stockfish::StockfishEngine};

fn main() {
    let puzzles = parse_collection(BUNDLED).unwrap();
    let mut sf = StockfishEngine::new(10).expect("stockfish");
    let stop = AtomicBool::new(false);
    let mut bad = 0;
    for (i, p) in puzzles.iter().enumerate() {
        let game = Game::new(p.start.clone());
        let mut score = None;
        let best = sf.choose(&game.context(), Duration::from_millis(800), &stop, &mut |info| score = info.score).unwrap();
        let ok = match p.theme {
            Theme::Mate(n) => score == Some(Score::Mate(n as i32)),
            Theme::Material => best == p.solution[0] && matches!(score, Some(Score::Cp(c)) if c >= 150) || matches!(score, Some(Score::Mate(m)) if m > 0),
        };
        if !ok {
            bad += 1;
            println!("#{} {:?}: stockfish {} {:?} vs {}", i + 1, p.theme, best, score, p.to_line());
        }
    }
    println!("{} of {} puzzles confirmed by Stockfish", puzzles.len() - bad, puzzles.len());
}
