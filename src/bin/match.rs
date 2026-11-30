//! Engine-vs-engine games without a graphical interface.
//!
//! cargo run --release --bin match -- --white minimax --black mcts --games 10 --time 1

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chess_rs::game::Game;
use chess_rs::mcts::{MctsEngine, MctsParams};
use chess_rs::{Engine, PlayerKind};
use rand::SeedableRng;
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use shakmaty::{Color, Position};

struct Options {
    white: PlayerKind,
    black: PlayerKind,
    games: usize,
    time: Duration,
    max_plies: usize,
    random_plies: usize,
    threads: usize,
    /// Levels of the `--white` and `--black` engines (they alternate colors).
    level_a: u8,
    level_b: u8,
    mcts: MctsParams,
}

const USAGE: &str = "uso: match [--white MOTOR] [--black MOTOR] [--games N] [--time SEG] [--max-plies N]
             [--random-plies N] [--threads N] [--white-level 1-10] [--black-level 1-10]
             [--c-puct X] [--minimax-weight X] [--value-scale X] [--prior-temperature X]
motores: random, greedy, minimax, mcts, stockfish";

fn parse_args() -> Result<Options, String> {
    let mut o = Options {
        white: PlayerKind::MiniMax,
        black: PlayerKind::Mcts,
        games: 4,
        time: Duration::from_secs(1),
        max_plies: 300,
        random_plies: 2,
        threads: 1,
        level_a: chess_rs::MAX_LEVEL,
        level_b: chess_rs::MAX_LEVEL,
        mcts: MctsParams::default(),
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        if flag == "-h" || flag == "--help" {
            return Err(USAGE.into());
        }
        let value = args.get(i + 1).ok_or_else(|| format!("falta el valor de {flag}\n{USAGE}"))?;
        let num = || value.parse::<f64>().map_err(|_| format!("valor invalido para {flag}: {value}"));
        let kind = || PlayerKind::from_name(value).ok_or_else(|| format!("motor desconocido: {value}\n{USAGE}"));
        match flag {
            "--white" => o.white = kind()?,
            "--black" => o.black = kind()?,
            "--games" => o.games = num()? as usize,
            "--time" => o.time = Duration::from_secs_f64(num()?),
            "--max-plies" => o.max_plies = num()? as usize,
            "--random-plies" => o.random_plies = num()? as usize,
            "--threads" => o.threads = (num()? as usize).max(1),
            "--white-level" => o.level_a = num()? as u8,
            "--black-level" => o.level_b = num()? as u8,
            "--c-puct" => o.mcts.c_puct = num()? as f32,
            "--minimax-weight" => o.mcts.minimax_weight = num()? as f32,
            "--value-scale" => o.mcts.value_scale = num()? as f32,
            "--prior-temperature" => o.mcts.prior_temperature = num()? as f32,
            _ => return Err(format!("opcion desconocida: {flag}\n{USAGE}")),
        }
        i += 2;
    }
    if o.white == PlayerKind::Human || o.black == PlayerKind::Human {
        return Err("el humano no puede jugar sin interfaz".into());
    }
    Ok(o)
}

fn create(kind: PlayerKind, level: u8, o: &Options) -> Box<dyn Engine> {
    if kind == PlayerKind::Mcts {
        let mut engine = MctsEngine::with_params(o.mcts);
        engine.set_level(level);
        return Box::new(engine);
    }
    kind.create_engine(level).unwrap_or_else(|e| panic!("{e}")).expect("not a human")
}

#[derive(Default)]
struct Stats {
    /// Wins of the `--white` / `--black` engine (they alternate colors) and draws.
    wins_a: usize,
    wins_b: usize,
    draws: usize,
    time_a: Duration,
    moves_a: u32,
    time_b: Duration,
    moves_b: u32,
}

fn play_game(index: usize, o: &Options, stats: &Mutex<Stats>) {
    // colors alternate; each pair of games shares its opening
    let a_is_white = index % 2 == 0;
    let (white_kind, black_kind) = if a_is_white { (o.white, o.black) } else { (o.black, o.white) };
    let (white_level, black_level) = if a_is_white { (o.level_a, o.level_b) } else { (o.level_b, o.level_a) };
    let mut white = create(white_kind, white_level, o);
    let mut black = create(black_kind, black_level, o);

    let mut game = Game::default();
    let mut rng = StdRng::seed_from_u64((index / 2) as u64);
    for _ in 0..o.random_plies {
        let moves = game.current().legal_moves();
        let Some(&m) = moves.choose(&mut rng) else { break };
        game.play(m);
    }

    let stop = AtomicBool::new(false);
    let (mut time_w, mut moves_w, mut time_b, mut moves_b) = (Duration::ZERO, 0, Duration::ZERO, 0);
    while !game.status().is_over() && game.ply() < o.max_plies {
        let white_to_move = game.current().turn() == Color::White;
        let engine = if white_to_move { &mut white } else { &mut black };
        let start = Instant::now();
        let m = engine.choose(&game.context(), o.time, &stop, &mut |_| {}).expect("there are legal moves");
        if white_to_move {
            time_w += start.elapsed();
            moves_w += 1;
        } else {
            time_b += start.elapsed();
            moves_b += 1;
        }
        assert!(game.play(m), "{} jugo una jugada ilegal", engine.name());
    }

    let status = game.status();
    let winner = match status.winner() {
        Some(Color::White) => white_kind.to_string(),
        Some(Color::Black) => black_kind.to_string(),
        None => "tablas".to_string(),
    };
    let reason = if status.is_over() { status.description() } else { "limite de jugadas" };
    println!("Partida {:>2}: {white_kind} (B) vs {black_kind} (N) -> {winner} en {} plies ({reason})", index + 1, game.ply());

    let mut s = stats.lock().unwrap();
    let (time_a, moves_a, time_b2, moves_b2) =
        if a_is_white { (time_w, moves_w, time_b, moves_b) } else { (time_b, moves_b, time_w, moves_w) };
    s.time_a += time_a;
    s.moves_a += moves_a;
    s.time_b += time_b2;
    s.moves_b += moves_b2;
    match status.winner() {
        Some(c) if (c == Color::White) == a_is_white => s.wins_a += 1,
        Some(_) => s.wins_b += 1,
        None => s.draws += 1,
    }
}

fn main() {
    let o = match parse_args() {
        Ok(o) => Arc::new(o),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let stats = Arc::new(Mutex::new(Stats::default()));
    let next = Arc::new(AtomicUsize::new(0));

    let workers: Vec<_> = (0..o.threads)
        .map(|_| {
            let (o, stats, next) = (o.clone(), stats.clone(), next.clone());
            std::thread::spawn(move || {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= o.games {
                        break;
                    }
                    play_game(i, &o, &stats);
                }
            })
        })
        .collect();
    for w in workers {
        w.join().expect("a game failed");
    }

    let s = stats.lock().unwrap();
    let avg = |t: Duration, n: u32| if n == 0 { 0.0 } else { t.as_secs_f64() / n as f64 };
    println!("\nResultado: {} {} - {} {}, tablas {}", o.white, s.wins_a, s.wins_b, o.black, s.draws);
    let score = (s.wins_a as f64 + 0.5 * s.draws as f64) / o.games.max(1) as f64;
    println!("Puntuacion de {}: {:.1}%", o.white, score * 100.0);
    println!("Tiempo medio por jugada: {} {:.2}s, {} {:.2}s", o.white, avg(s.time_a, s.moves_a), o.black, avg(s.time_b, s.moves_b));
}
