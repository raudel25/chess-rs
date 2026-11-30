//! Stockfish as an external engine through the UCI protocol.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, EnPassantMode, Move};

use crate::engine::{Engine, GameContext, MAX_LEVEL, Score, SearchInfo};

/// Level 1-10 to Stockfish's "Skill Level" (0-20).
fn skill_for_level(level: u8) -> u8 {
    ((level.clamp(1, MAX_LEVEL) as u32 - 1) * 20 / (MAX_LEVEL as u32 - 1)) as u8
}

/// Looks for the executable: `STOCKFISH_PATH`, the `PATH` or the usual locations.
pub fn find_stockfish() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("STOCKFISH_PATH") {
        return Some(PathBuf::from(path));
    }
    let in_path = std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).map(|p| p.join("stockfish")).collect::<Vec<_>>())
        .unwrap_or_default();
    let common = ["/opt/homebrew/bin/stockfish", "/usr/local/bin/stockfish", "/usr/games/stockfish", "/usr/bin/stockfish"]
        .map(PathBuf::from);
    in_path.into_iter().chain(common).find(|p| p.is_file())
}

pub struct StockfishEngine {
    process: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    skill: u8,
}

impl StockfishEngine {
    /// Starts Stockfish with a playing level between 1 and `MAX_LEVEL`.
    pub fn new(level: u8) -> Result<StockfishEngine, String> {
        let skill = skill_for_level(level);
        let path = find_stockfish().ok_or("no se encontro el ejecutable de Stockfish (instalalo o define STOCKFISH_PATH)")?;
        let mut process = Command::new(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("no se pudo ejecutar {}: {e}", path.display()))?;
        let stdin = process.stdin.take().ok_or("sin stdin")?;
        let stdout = BufReader::new(process.stdout.take().ok_or("sin stdout")?);
        let mut engine = StockfishEngine { process, stdin, stdout, skill: skill.min(20) };
        engine.send("uci")?;
        engine.wait_for("uciok")?;
        engine.send(&format!("setoption name Skill Level value {}", engine.skill))?;
        engine.send("isready")?;
        engine.wait_for("readyok")?;
        Ok(engine)
    }

    fn send(&mut self, command: &str) -> Result<(), String> {
        writeln!(self.stdin, "{command}").map_err(|e| e.to_string())?;
        self.stdin.flush().map_err(|e| e.to_string())
    }

    fn read_line(&mut self) -> Result<String, String> {
        let mut line = String::new();
        match self.stdout.read_line(&mut line) {
            Ok(0) => Err("Stockfish termino inesperadamente".into()),
            Ok(_) => Ok(line.trim().to_string()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn wait_for(&mut self, token: &str) -> Result<(), String> {
        while self.read_line()? != token {}
        Ok(())
    }

    fn think(
        &mut self,
        ctx: &GameContext,
        limit: Duration,
        stop: &AtomicBool,
        report: &mut dyn FnMut(SearchInfo),
    ) -> Result<Option<Move>, String> {
        let start = Instant::now();
        let fen = Fen::from_position(ctx.start, EnPassantMode::Legal);
        let moves: Vec<String> = ctx.moves.iter().map(|m| m.to_uci(CastlingMode::Standard).to_string()).collect();
        let position = if moves.is_empty() {
            format!("position fen {fen}")
        } else {
            format!("position fen {fen} moves {}", moves.join(" "))
        };
        self.send(&position)?;
        self.send(&format!("go movetime {}", limit.as_millis().max(10)))?;

        let mut stop_sent = false;
        loop {
            if !stop_sent && stop.load(Ordering::Relaxed) {
                self.send("stop")?;
                stop_sent = true;
            }
            let line = self.read_line()?;
            if let Some(rest) = line.strip_prefix("bestmove ") {
                let uci = rest.split_whitespace().next().unwrap_or("");
                return Ok(UciMove::from_ascii(uci.as_bytes()).ok().and_then(|u| u.to_move(ctx.pos).ok()));
            }
            if line.starts_with("info ") && line.contains(" pv ") {
                report(parse_info(&line, ctx, start));
            }
        }
    }
}

fn parse_info(line: &str, ctx: &GameContext, start: Instant) -> SearchInfo {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let value = |key: &str| tokens.iter().position(|t| *t == key).and_then(|i| tokens.get(i + 1)).copied();
    let score = match (value("cp"), value("mate")) {
        (Some(cp), _) => cp.parse().ok().map(Score::Cp),
        (None, Some(mate)) => mate.parse().ok().map(Score::Mate),
        _ => None,
    };
    SearchInfo {
        depth: value("depth").and_then(|d| d.parse().ok()),
        iterations: None,
        nodes: value("nodes").and_then(|n| n.parse().ok()).unwrap_or(0),
        score,
        best: value("pv")
            .and_then(|uci| UciMove::from_ascii(uci.as_bytes()).ok())
            .and_then(|u| u.to_move(ctx.pos).ok()),
        elapsed: start.elapsed(),
    }
}

impl Engine for StockfishEngine {
    fn name(&self) -> &'static str {
        "Stockfish"
    }

    fn choose(
        &mut self,
        ctx: &GameContext,
        limit: Duration,
        stop: &AtomicBool,
        report: &mut dyn FnMut(SearchInfo),
    ) -> Option<Move> {
        match self.think(ctx, limit, stop, report) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("Stockfish: {e}");
                None
            }
        }
    }

    fn reset(&mut self) {
        let _ = self.send("ucinewgame");
    }

    fn set_level(&mut self, level: u8) {
        self.skill = skill_for_level(level);
        let _ = self.send(&format!("setoption name Skill Level value {}", self.skill));
    }
}

impl Drop for StockfishEngine {
    fn drop(&mut self) {
        let _ = self.send("quit");
        let _ = self.process.wait();
    }
}
