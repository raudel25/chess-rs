//! Tunes the evaluation weights with Texel's method and rewrites `src/eval_params.rs`.
//! cargo run --release --example texel_tune -- [positions] [epochs] [regularization]
//!
//! Each position (from `texel_data`) has the result of its game. The evaluation is turned into an
//! expected result with a sigmoid, `1 / (1 + 10^(-K * eval / 400))`, and the weights are moved to
//! minimise the mean squared error against the real results. The evaluation is linear in the
//! weights (a `Trace` counts every term), so the gradient is exact and cheap. K is fitted first
//! with the current weights and then kept fixed. One position in ten (in blocks, since
//! consecutive positions come from the same game) is kept aside to check the fit generalises:
//! the weights written are those of the epoch with the lowest validation loss.
//!
//! Terms that rarely appear (a king on the eighth rank, a pawn about to promote on some file)
//! would otherwise take extreme values that only fit the noise. The regularization adds
//! `lambda * (weight - starting weight)²` to the loss, so a weight only moves far from its
//! starting value when many positions ask for it.

use std::fmt::Write as _;
use std::time::Instant;

use chess_rs::eval::{
    BISHOP_PAIR, DOUBLED_PAWN, ISOLATED_PAWN, KING_ATTACK, KING_OPEN_FILE, MAX_PHASE, MOBILITY, PARAM_COUNT, PASSED_PAWN,
    PAWN_SHIELD, PSQT, ROOK_OPEN_FILE, ROOK_SEMI_OPEN_FILE, TEMPO, trace,
};
use chess_rs::pgn::parse_fen;

const THREADS: usize = 10;
const LEARNING_RATE: f64 = 1.0;
const OUTPUT: &str = "src/eval_params.rs";

/// The positions as flat arrays: the terms of position `i` are `terms[offsets[i]..offsets[i + 1]]`.
#[derive(Default)]
struct Data {
    offsets: Vec<usize>,
    terms: Vec<(u16, i16)>,
    /// Middlegame share of the evaluation (phase / MAX_PHASE).
    mg_share: Vec<f64>,
    results: Vec<f64>,
}

impl Data {
    fn len(&self) -> usize {
        self.results.len()
    }

    fn push(&mut self, terms: &[(u16, i16)], phase: i32, result: f64) {
        if self.offsets.is_empty() {
            self.offsets.push(0);
        }
        self.terms.extend_from_slice(terms);
        self.offsets.push(self.terms.len());
        self.mg_share.push(f64::from(phase) / f64::from(MAX_PHASE));
        self.results.push(result);
    }

    fn evaluate(&self, i: usize, params: &[[f64; 2]]) -> f64 {
        let (mut mg, mut eg) = (0.0, 0.0);
        for &(term, count) in &self.terms[self.offsets[i]..self.offsets[i + 1]] {
            mg += params[term as usize][0] * f64::from(count);
            eg += params[term as usize][1] * f64::from(count);
        }
        mg * self.mg_share[i] + eg * (1.0 - self.mg_share[i])
    }
}

fn sigmoid(k: f64, eval: f64) -> f64 {
    1.0 / (1.0 + 10f64.powf(-k * eval / 400.0))
}

/// Splits `0..n` into one range per thread.
fn chunks(n: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
    let size = n.div_ceil(THREADS);
    (0..THREADS).map(move |t| (t * size).min(n)..((t + 1) * size).min(n))
}

/// Mean squared error of the predictions.
fn loss(data: &Data, params: &[[f64; 2]], k: f64) -> f64 {
    let total: f64 = std::thread::scope(|s| {
        let handles: Vec<_> = chunks(data.len())
            .map(|range| {
                s.spawn(move || range.map(|i| (sigmoid(k, data.evaluate(i, params)) - data.results[i]).powi(2)).sum::<f64>())
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).sum()
    });
    total / data.len() as f64
}

/// Gradient of the loss with respect to every weight.
fn gradient(data: &Data, params: &[[f64; 2]], k: f64) -> Vec<[f64; 2]> {
    let partials: Vec<Vec<[f64; 2]>> = std::thread::scope(|s| {
        let handles: Vec<_> = chunks(data.len())
            .map(|range| {
                s.spawn(move || {
                    let mut g = vec![[0.0; 2]; PARAM_COUNT];
                    for i in range {
                        let p = sigmoid(k, data.evaluate(i, params));
                        // d(loss)/d(eval) for this position
                        let d = 2.0 * (p - data.results[i]) * p * (1.0 - p) * k * std::f64::consts::LN_10 / 400.0;
                        let (mg, eg) = (d * data.mg_share[i], d * (1.0 - data.mg_share[i]));
                        for &(term, count) in &data.terms[data.offsets[i]..data.offsets[i + 1]] {
                            g[term as usize][0] += mg * f64::from(count);
                            g[term as usize][1] += eg * f64::from(count);
                        }
                    }
                    g
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let n = data.len() as f64;
    let mut total = vec![[0.0; 2]; PARAM_COUNT];
    for g in partials {
        for (t, p) in total.iter_mut().zip(g) {
            t[0] += p[0] / n;
            t[1] += p[1] / n;
        }
    }
    total
}

/// K that minimises the loss with the current weights (golden-section search).
fn fit_k(data: &Data, params: &[[f64; 2]]) -> f64 {
    let (mut a, mut b) = (0.1, 3.0);
    let ratio = (5f64.sqrt() - 1.0) / 2.0;
    for _ in 0..40 {
        let (c, d) = (b - ratio * (b - a), a + ratio * (b - a));
        if loss(data, params, c) < loss(data, params, d) {
            b = d;
        } else {
            a = c;
        }
    }
    (a + b) / 2.0
}

fn load(path: &str) -> (Data, Data) {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    // traces in parallel, keeping the order (the validation blocks depend on it)
    let traced: Vec<Vec<(Vec<(u16, i16)>, i32, f64)>> = std::thread::scope(|s| {
        let handles: Vec<_> = chunks(lines.len())
            .map(|range| {
                let lines = &lines[range];
                s.spawn(move || {
                    lines
                        .iter()
                        .map(|line| {
                            let (fen, result) = line.rsplit_once(';').expect("FEN;result");
                            let t = trace(&parse_fen(fen).expect("valid FEN"));
                            (t.terms, t.phase, result.parse().expect("result"))
                        })
                        .collect()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let (mut train, mut validation) = (Data::default(), Data::default());
    for (i, (terms, phase, result)) in traced.into_iter().flatten().enumerate() {
        let data = if (i / 100) % 10 == 9 { &mut validation } else { &mut train };
        data.push(&terms, phase, result);
    }
    (train, validation)
}

/// Writes the weights in the format of `src/eval_params.rs`.
fn write_params(params: &[[f64; 2]]) {
    let round = |i: usize| (params[i][0].round() as i32, params[i][1].round() as i32);
    let row = |range: std::ops::Range<usize>| range.map(|i| format!("{:?}", round(i))).collect::<Vec<_>>().join(", ");
    let mut out = String::new();
    out.push_str("//! Evaluation weights as (middlegame, endgame) centipawns, in the layout of `eval.rs`.\n");
    out.push_str("//! Generated by `cargo run --release --example texel_tune`: do not edit by hand.\n\n");
    out.push_str("use crate::eval::PARAM_COUNT;\n\n#[rustfmt::skip]\npub static PARAMS: [(i32, i32); PARAM_COUNT] = [\n");
    for (piece, name) in ["pawn", "knight", "bishop", "rook", "queen", "king"].iter().enumerate() {
        writeln!(out, "    // {name}: material and square, from its own side (rank 1 first, a to h)").unwrap();
        for rank in 0..8 {
            let start = PSQT + 64 * piece + 8 * rank;
            writeln!(out, "    {},", row(start..start + 8)).unwrap();
        }
    }
    let sections = [
        ("doubled pawn", DOUBLED_PAWN, 1),
        ("isolated pawn", ISOLATED_PAWN, 1),
        ("passed pawn by rank, from its own side", PASSED_PAWN, 8),
        ("bishop pair", BISHOP_PAIR, 1),
        ("rook on an open file", ROOK_OPEN_FILE, 1),
        ("rook on a half-open file", ROOK_SEMI_OPEN_FILE, 1),
        ("mobility per square: knight, bishop, rook, queen", MOBILITY, 4),
        ("attacked squares around the enemy king: knight, bishop, rook, queen", KING_ATTACK, 4),
        ("pawn shield", PAWN_SHIELD, 1),
        ("king on a file without own pawns", KING_OPEN_FILE, 1),
        ("tempo (side to move)", TEMPO, 1),
    ];
    for (name, start, len) in sections {
        writeln!(out, "    // {name}\n    {},", row(start..start + len)).unwrap();
    }
    out.push_str("];\n");
    assert_eq!(sections.last().map(|s| s.1 + s.2), Some(PARAM_COUNT), "every parameter is written");
    std::fs::write(OUTPUT, out).expect("write the parameters");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).cloned().unwrap_or_else(|| "target/texel/positions.txt".into());
    let epochs: usize = args.get(2).map_or(2000, |a| a.parse().expect("epochs"));
    let lambda: f64 = args.get(3).map_or(0.0, |a| a.parse().expect("regularization"));

    let start = Instant::now();
    let (train, validation) = load(&path);
    println!("{} training and {} validation positions ({:.1}s)", train.len(), validation.len(), start.elapsed().as_secs_f64());

    let mut params: Vec<[f64; 2]> = chess_rs::eval::params().iter().map(|&(mg, eg)| [f64::from(mg), f64::from(eg)]).collect();
    let prior = params.clone();
    let k = fit_k(&train, &params);
    println!("K = {k:.4}; loss {:.6} (validation {:.6})", loss(&train, &params, k), loss(&validation, &params, k));

    // Adam
    let (beta1, beta2, epsilon) = (0.9, 0.999, 1e-8);
    let mut m = vec![[0.0; 2]; PARAM_COUNT];
    let mut v = vec![[0.0; 2]; PARAM_COUNT];
    let mut best = (loss(&validation, &params, k), 0, params.clone());
    for epoch in 1..=epochs {
        let g = gradient(&train, &params, k);
        for i in 0..PARAM_COUNT {
            for phase in 0..2 {
                let g = g[i][phase] + 2.0 * lambda * (params[i][phase] - prior[i][phase]);
                m[i][phase] = beta1 * m[i][phase] + (1.0 - beta1) * g;
                v[i][phase] = beta2 * v[i][phase] + (1.0 - beta2) * g.powi(2);
                let m_hat = m[i][phase] / (1.0 - beta1.powi(epoch as i32));
                let v_hat = v[i][phase] / (1.0 - beta2.powi(epoch as i32));
                params[i][phase] -= LEARNING_RATE * m_hat / (v_hat.sqrt() + epsilon);
            }
        }
        if epoch % 10 == 0 {
            let validation_loss = loss(&validation, &params, k);
            if validation_loss < best.0 {
                best = (validation_loss, epoch, params.clone());
            }
        }
        if epoch % 100 == 0 || epoch == epochs {
            println!(
                "epoch {epoch}: loss {:.6} (validation {:.6}), {:.0}s",
                loss(&train, &params, k),
                loss(&validation, &params, k),
                start.elapsed().as_secs_f64()
            );
        }
    }
    let (validation_loss, epoch, params) = best;
    write_params(&params);
    println!("weights of epoch {epoch} (validation {validation_loss:.6}) written to {OUTPUT}");
}
