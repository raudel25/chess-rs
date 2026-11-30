//! MiniMax with the current evaluation against MiniMax with an earlier one: `pesto` (the PeSTO
//! tables with pawn structure, bishop pair and rooks, before Texel tuning) or `classic` (material
//! and simple tables).
//! cargo run --release --example eval_ab -- <games> <seconds> [pesto|classic]

#[path = "eval_ab/classic.rs"]
#[allow(dead_code)]
mod classic;
#[path = "eval_ab/pesto.rs"]
#[allow(dead_code)]
mod pesto;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chess_rs::Engine;
use chess_rs::alphabeta::MiniMaxEngine;
use chess_rs::game::Game;
use rand::SeedableRng;
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use shakmaty::{Color, Position};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let games: usize = args.get(1).map_or(32, |a| a.parse().unwrap());
    let secs: f64 = args.get(2).map_or(0.5, |a| a.parse().unwrap());
    let baseline = args.get(3).map_or("pesto", String::as_str).to_string();
    let old_eval: fn(&shakmaty::Chess) -> i32 = match baseline.as_str() {
        "pesto" => pesto::evaluate_static,
        "classic" => classic::evaluate_static,
        other => panic!("unknown evaluation: {other}"),
    };
    let score = Arc::new(Mutex::new((0, 0, 0)));
    let next = Arc::new(AtomicUsize::new(0));
    let workers: Vec<_> = (0..8)
        .map(|_| {
            let (score, next) = (score.clone(), next.clone());
            std::thread::spawn(move || loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= games {
                    break;
                }
                let new_is_white = i % 2 == 0;
                let mut new: Box<dyn Engine> = Box::new(MiniMaxEngine::new());
                let mut old: Box<dyn Engine> = Box::new(MiniMaxEngine::with_eval(old_eval));
                // each pair of games (one with each color) starts with the same 4 random moves
                let mut game = Game::default();
                let mut rng = StdRng::seed_from_u64((i / 2) as u64 + 1000);
                for _ in 0..4 {
                    let m = *game.current().legal_moves().choose(&mut rng).unwrap();
                    game.play(m);
                }
                let stop = AtomicBool::new(false);
                while !game.status().is_over() && game.ply() < 300 {
                    let white = game.current().turn() == Color::White;
                    let engine = if white == new_is_white { &mut new } else { &mut old };
                    let m = engine.choose(&game.context(), Duration::from_secs_f64(secs), &stop, &mut |_| {}).unwrap();
                    game.play(m);
                }
                let mut s = score.lock().unwrap();
                match game.status().winner() {
                    Some(c) if (c == Color::White) == new_is_white => s.0 += 1,
                    Some(_) => s.2 += 1,
                    None => s.1 += 1,
                }
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
    let (w, d, l) = *score.lock().unwrap();
    println!("new evaluation {w} - {l} {baseline}, draws {d} -> {:.0}%", (w as f64 + d as f64 / 2.0) / games as f64 * 100.0);
}
