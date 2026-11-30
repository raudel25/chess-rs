//! Positions for tuning the evaluation with Texel's method (`texel_tune`).
//! cargo run --release --example texel_data -- <games> <ms per move> [output] [threads]
//!
//! MiniMax plays itself at full strength with a short time per move, after 8 random plies so the
//! games differ. Every quiet position (not in check, and the quiescence search does not change
//! the static evaluation, so there are no pending captures) is written as `FEN;result`, with the
//! result of the game from White's point of view (1, 0.5 or 0).

use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chess_rs::Engine;
use chess_rs::alphabeta::{AlphaBeta, MiniMaxEngine};
use chess_rs::eval::evaluate_static;
use chess_rs::game::Game;
use chess_rs::pgn::to_fen;
use rand::SeedableRng;
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use shakmaty::{Color, Position};

const RANDOM_PLIES: usize = 8;
/// Longer games are adjudicated as draws.
const MAX_PLIES: usize = 300;

fn play(index: usize, per_move: Duration) -> Vec<String> {
    let mut rng = StdRng::seed_from_u64(index as u64 + 77_000);
    let mut game = Game::default();
    for _ in 0..RANDOM_PLIES {
        let Some(&m) = game.current().legal_moves().choose(&mut rng) else { return Vec::new() };
        game.play(m);
    }
    let mut engines = [MiniMaxEngine::new(), MiniMaxEngine::new()];
    let mut quiet_check = AlphaBeta::new();
    let stop = AtomicBool::new(false);
    let mut fens = Vec::new();
    while !game.status().is_over() && game.ply() < MAX_PLIES {
        let pos = game.current();
        if !pos.is_check() && quiet_check.quiescence_eval(pos) == evaluate_static(pos) {
            fens.push(to_fen(pos));
        }
        let engine = &mut engines[pos.turn().fold_wb(0, 1)];
        let Some(m) = engine.choose(&game.context(), per_move, &stop, &mut |_| {}) else { break };
        game.play(m);
    }
    let result = match game.status().winner() {
        Some(Color::White) => "1",
        Some(Color::Black) => "0",
        None => "0.5",
    };
    fens.into_iter().map(|fen| format!("{fen};{result}")).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let games: usize = args.get(1).map_or(1000, |a| a.parse().expect("games"));
    let per_move = Duration::from_millis(args.get(2).map_or(10, |a| a.parse().expect("ms per move")));
    let output = args.get(3).cloned().unwrap_or_else(|| "target/texel/positions.txt".into());
    let threads: usize = args.get(4).map_or(10, |a| a.parse().expect("threads"));
    if let Some(dir) = std::path::Path::new(&output).parent() {
        std::fs::create_dir_all(dir).expect("output directory");
    }
    let out = Arc::new(Mutex::new(BufWriter::new(File::create(&output).expect("output file"))));
    let (next, done, positions) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let start = Instant::now();

    let workers: Vec<_> = (0..threads)
        .map(|_| {
            let (out, next, done, positions) = (out.clone(), next.clone(), done.clone(), positions.clone());
            std::thread::spawn(move || {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= games {
                        break;
                    }
                    let lines = play(i, per_move);
                    let total = positions.fetch_add(lines.len(), Ordering::SeqCst) + lines.len();
                    let mut out = out.lock().unwrap();
                    for line in lines {
                        writeln!(out, "{line}").expect("write");
                    }
                    let finished = done.fetch_add(1, Ordering::SeqCst) + 1;
                    if finished % 200 == 0 {
                        out.flush().expect("flush");
                        println!("{finished}/{games} games, {total} positions, {:.0}s", start.elapsed().as_secs_f64());
                    }
                }
            })
        })
        .collect();
    for w in workers {
        w.join().expect("a game failed");
    }
    out.lock().unwrap().flush().expect("flush");
    println!("{} games, {} positions in {output}", games, positions.load(Ordering::SeqCst));
}
