//! Generates the bundled puzzle collection (assets/puzzles.txt) with our own engine.
//! cargo run --release --example make_puzzles -- [count]
//!
//! MiniMax plays itself at medium levels (which make realistic tactical mistakes). In every
//! position a two-line analysis looks for a mate in 1-3 with a single mating move, or a material
//! win of 2.5+ pawns where the second best move wins nothing. Candidates are verified with a
//! longer analysis before being kept.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use chess_rs::alphabeta::{AlphaBeta, Analysis, MiniMaxEngine};
use chess_rs::eval::evaluate_static;
use chess_rs::game::Game;
use chess_rs::puzzle::{Puzzle, Theme};
use chess_rs::{Engine, Score};
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use rand::{Rng, SeedableRng};
use shakmaty::{Chess, Move, Position};

const SCAN_TIME: Duration = Duration::from_millis(300);
const VERIFY_TIME: Duration = Duration::from_millis(1500);
/// Minimum advantage (centipawns) of a material puzzle, and minimum gap to the second move.
const MATERIAL_WIN: i32 = 250;
/// The second best move of a material puzzle must not win more than this.
const SECOND_MAX: i32 = 60;
/// A material puzzle is skipped if the side to move is already this far ahead before the move.
const ALREADY_AHEAD: i32 = 150;

fn analyze(search: &mut AlphaBeta, pos: &Chess, history: &[u64], time: Duration) -> Option<Analysis> {
    search.analyze(pos, history, 2, time, &AtomicBool::new(false), &mut |_| {}).filter(|a| a.lines.len() == 2)
}

fn mates_within(score: Score, n: i32) -> bool {
    matches!(score, Score::Mate(m) if m > 0 && m <= n)
}

/// A mate in `n` whose solver moves are all unique, verified with a longer search.
fn mate_puzzle(search: &mut AlphaBeta, pos: &Chess, history: &[u64], n: i32, line: &[Move]) -> Option<Puzzle> {
    let length = (2 * n - 1) as usize;
    if line.len() < length {
        return None;
    }
    let solution = line[..length].to_vec();
    let mut board = pos.clone();
    for (step, &m) in solution.iter().enumerate() {
        // every solver move (even steps) must be the only one that keeps the mate
        if step % 2 == 0 {
            let remaining = n - step as i32 / 2;
            let check = analyze(search, &board, history, VERIFY_TIME)?;
            if check.lines[0].moves[0] != m || !mates_within(check.lines[0].score, remaining) || mates_within(check.lines[1].score, remaining) {
                return None;
            }
        }
        board.play_unchecked(m);
    }
    board.is_checkmate().then(|| Puzzle { start: pos.clone(), solution, theme: Theme::Mate(n as u8) })
}

fn find_puzzle(search: &mut AlphaBeta, game: &Game) -> Option<Puzzle> {
    let pos = game.current();
    let history = game.context().history;
    let scan = analyze(search, pos, history, SCAN_TIME)?;
    let (best, second) = (&scan.lines[0], &scan.lines[1]);
    match best.score {
        Score::Mate(n) if (1..=3).contains(&n) && !mates_within(second.score, n) => mate_puzzle(search, pos, history, n, &best.moves),
        Score::Cp(cp) if cp >= MATERIAL_WIN && evaluate_static(pos) <= ALREADY_AHEAD => {
            let unique = |s: Score| matches!(s, Score::Cp(c) if c <= SECOND_MAX && cp - c >= MATERIAL_WIN) || matches!(s, Score::Mate(m) if m < 0);
            if !unique(second.score) {
                return None;
            }
            // verify with a longer search: same move, still winning, still unique
            let check = analyze(search, pos, history, VERIFY_TIME)?;
            let still_wins = matches!(check.lines[0].score, Score::Cp(c) if c >= MATERIAL_WIN - 50);
            let gap = match (check.lines[0].score, check.lines[1].score) {
                (Score::Cp(a), Score::Cp(b)) => a - b >= MATERIAL_WIN - 50,
                (Score::Cp(_), Score::Mate(m)) => m < 0,
                _ => false,
            };
            (check.lines[0].moves[0] == best.moves[0] && still_wins && gap)
                .then(|| Puzzle { start: pos.clone(), solution: vec![best.moves[0]], theme: Theme::Material })
        }
        _ => None,
    }
}

fn play_game(seed: u64, tx: &mpsc::Sender<Puzzle>, done: &AtomicBool) {
    let mut rng = StdRng::seed_from_u64(seed);
    let mut players = [MiniMaxEngine::new(), MiniMaxEngine::new()];
    for p in &mut players {
        p.set_level(rng.random_range(3..=6));
    }
    let mut game = Game::default();
    for _ in 0..4 {
        let m = *game.current().legal_moves().choose(&mut rng).expect("legal moves");
        game.play(m);
    }
    let mut search = AlphaBeta::new();
    let mut cooldown = 0u32;
    let stop = AtomicBool::new(false);
    while !game.status().is_over() && game.ply() < 160 && !done.load(Ordering::Relaxed) {
        if game.ply() >= 8 && cooldown == 0 {
            if let Some(puzzle) = find_puzzle(&mut search, &game) {
                let _ = tx.send(puzzle);
                // nearby positions of the same game would give the same puzzle again
                cooldown = 8;
            }
        }
        cooldown = cooldown.saturating_sub(1);
        let side = usize::from(game.current().turn() == shakmaty::Color::Black);
        let m = players[side].choose(&game.context(), Duration::from_millis(200), &stop, &mut |_| {}).expect("legal moves");
        game.play(m);
    }
}

fn main() {
    let target: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(120);
    let (tx, rx) = mpsc::channel();
    let done = Arc::new(AtomicBool::new(false));
    let next_seed = Arc::new(AtomicU64::new(0));
    for _ in 0..8 {
        let (tx, done, next_seed) = (tx.clone(), done.clone(), next_seed.clone());
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                play_game(next_seed.fetch_add(1, Ordering::SeqCst), &tx, &done);
            }
        });
    }
    drop(tx);

    let mut seen = HashSet::new();
    let mut puzzles: Vec<Puzzle> = Vec::new();
    for puzzle in rx {
        if seen.insert(chess_rs::pgn::to_fen(&puzzle.start)) {
            eprintln!("{} {}", puzzles.len() + 1, puzzle.to_line());
            puzzles.push(puzzle);
            if puzzles.len() >= target {
                done.store(true, Ordering::Relaxed);
                break;
            }
        }
    }
    // easiest first: mate in 1, material, mate in 2, mate in 3
    let order = |p: &Puzzle| match p.theme {
        Theme::Mate(1) => 0,
        Theme::Material => 1,
        Theme::Mate(n) => n as i32,
    };
    puzzles.sort_by_key(order);

    let mut text = String::from("# Generated by examples/make_puzzles.rs with the chess-rs engine. Do not edit by hand.\n# FEN;solution in UCI (solver, reply, solver...);theme\n");
    for p in &puzzles {
        text.push_str(&p.to_line());
        text.push('\n');
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/puzzles.txt");
    std::fs::write(&path, text).expect("can write assets/puzzles.txt");
    let count = |t: fn(&Theme) -> bool| puzzles.iter().filter(|p| t(&p.theme)).count();
    println!(
        "{} puzzles: {} mate in 1, {} mate in 2, {} mate in 3, {} material -> {}",
        puzzles.len(),
        count(|t| *t == Theme::Mate(1)),
        count(|t| *t == Theme::Mate(2)),
        count(|t| *t == Theme::Mate(3)),
        count(|t| *t == Theme::Material),
        path.display()
    );
}
