//! Reading and writing games in PGN and positions in FEN.

use shakmaty::fen::Fen;
use shakmaty::san::San;
use shakmaty::{CastlingMode, Chess, Color, EnPassantMode, Position};

use crate::game::{Game, GameStatus};

/// Errors reading a FEN or a PGN game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PgnError {
    /// There is no text to read.
    Empty,
    /// The FEN is malformed.
    InvalidFen(String),
    /// The FEN is well formed but describes an illegal position.
    IllegalPosition(String),
    /// A token in the movetext is not a move.
    UnknownMove(String),
    /// A move is not legal in its position.
    IllegalMove { move_number: u32, san: String },
}

impl std::fmt::Display for PgnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PgnError::Empty => write!(f, "there is no text"),
            PgnError::InvalidFen(reason) => write!(f, "invalid FEN: {reason}"),
            PgnError::IllegalPosition(reason) => write!(f, "illegal position: {reason}"),
            PgnError::UnknownMove(token) => write!(f, "unrecognised move: {token}"),
            PgnError::IllegalMove { move_number, san } => write!(f, "illegal move at move {move_number}: {san}"),
        }
    }
}

impl std::error::Error for PgnError {}

/// FEN of a position.
pub fn to_fen(pos: &Chess) -> String {
    Fen::from_position(pos, EnPassantMode::Legal).to_string()
}

/// Position from a FEN.
pub fn parse_fen(text: &str) -> Result<Chess, PgnError> {
    let fen = Fen::from_ascii(text.trim().as_bytes()).map_err(|e| PgnError::InvalidFen(e.to_string()))?;
    fen.into_position(CastlingMode::Standard).map_err(|e| PgnError::IllegalPosition(e.to_string()))
}

/// Result in PGN notation.
pub fn result_token(status: GameStatus) -> &'static str {
    match status {
        GameStatus::Ongoing => "*",
        GameStatus::Checkmate { winner: Color::White } => "1-0",
        GameStatus::Checkmate { winner: Color::Black } => "0-1",
        _ => "1/2-1/2",
    }
}

pub struct PgnHeaders<'a> {
    pub white: &'a str,
    pub black: &'a str,
    /// Date as `YYYY.MM.DD`.
    pub date: &'a str,
    /// `1-0`, `0-1`, `1/2-1/2` or `*`.
    pub result: &'a str,
}

/// Writes the game as PGN.
pub fn write_pgn(game: &Game, headers: &PgnHeaders) -> String {
    let mut out = String::new();
    let tags = [
        ("Event", "chess-rs game"),
        ("Site", "chess-rs"),
        ("Date", headers.date),
        ("Round", "-"),
        ("White", headers.white),
        ("Black", headers.black),
        ("Result", headers.result),
    ];
    for (key, value) in tags {
        out.push_str(&format!("[{key} \"{}\"]\n", value.replace('"', "'")));
    }
    let start = game.start();
    if to_fen(start) != to_fen(&Chess::default()) {
        out.push_str("[SetUp \"1\"]\n");
        out.push_str(&format!("[FEN \"{}\"]\n", to_fen(start)));
    }
    out.push('\n');

    // movetext, wrapped at 80 characters
    let mut tokens = Vec::new();
    let mut number = start.fullmoves().get();
    let mut white_to_move = start.turn() == Color::White;
    for (i, san) in game.sans().iter().enumerate() {
        if white_to_move {
            tokens.push(format!("{number}."));
        } else if i == 0 {
            tokens.push(format!("{number}..."));
        }
        tokens.push(san.clone());
        if !white_to_move {
            number += 1;
        }
        white_to_move = !white_to_move;
    }
    tokens.push(headers.result.to_string());

    let mut line = String::new();
    for token in tokens {
        if !line.is_empty() && line.len() + 1 + token.len() > 80 {
            out.push_str(&line);
            out.push('\n');
            line.clear();
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&token);
    }
    out.push_str(&line);
    out.push('\n');
    out
}

/// Strips `{...}` and `;...` comments, `(...)` variations and `$n` annotations.
fn strip_movetext(text: &str) -> String {
    let mut out = String::new();
    let (mut braces, mut parens, mut line_comment) = (false, 0u32, false);
    for c in text.chars() {
        match c {
            '\n' if line_comment => {
                line_comment = false;
                out.push(' ');
            }
            _ if line_comment => {}
            '{' if !braces => braces = true,
            '}' if braces => {
                braces = false;
                out.push(' ');
            }
            _ if braces => {}
            ';' => line_comment = true,
            '(' => parens += 1,
            ')' if parens > 0 => {
                parens -= 1;
                out.push(' ');
            }
            _ if parens > 0 => {}
            _ => out.push(c),
        }
    }
    out
}

/// Reads a PGN game (only the main line of the first game).
pub fn read_pgn(text: &str) -> Result<Game, PgnError> {
    let mut start = Chess::default();
    let mut movetext = String::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(tag) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            if let Some((key, value)) = tag.split_once(' ') {
                if key == "FEN" {
                    start = parse_fen(value.trim().trim_matches('"'))?;
                }
            }
        } else {
            movetext.push_str(line);
            movetext.push('\n');
        }
    }

    let mut game = Game::new(start);
    for raw in strip_movetext(&movetext).split_whitespace() {
        if raw.starts_with('$') || matches!(raw, "1-0" | "0-1" | "1/2-1/2" | "*") {
            continue;
        }
        // move numbers, alone or glued to the move: "12.", "12...", "12.e4"
        let token = match raw.find(|c: char| !c.is_ascii_digit()) {
            None => continue,
            Some(i) if i > 0 && raw[i..].starts_with('.') => raw[i..].trim_start_matches('.'),
            _ => raw,
        };
        // some programs write castling with zeros
        let token = token.replace("0-0-0", "O-O-O").replace("0-0", "O-O");
        let clean = token.trim_end_matches(['+', '#', '!', '?']);
        if clean.is_empty() {
            continue;
        }
        let san = San::from_ascii(clean.as_bytes()).map_err(|_| PgnError::UnknownMove(token.clone()))?;
        let move_number = game.current().fullmoves().get();
        let m = san.to_move(game.current()).map_err(|_| PgnError::IllegalMove { move_number, san: token.clone() })?;
        game.play(m);
    }
    Ok(game)
}

/// Reads a FEN position or a PGN game, depending on what the text looks like.
pub fn read_game(text: &str) -> Result<Game, PgnError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(PgnError::Empty);
    }
    // a FEN is a single line with the ranks separated by '/'
    if !text.contains('\n') && !text.starts_with('[') && text.split_whitespace().next().is_some_and(|b| b.matches('/').count() == 7) {
        return parse_fen(text).map(Game::new);
    }
    read_pgn(text)
}

/// Today's UTC date in PGN format (`YYYY.MM.DD`).
pub fn today() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    format!("{y:04}.{m:02}.{d:02}")
}

/// Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::uci::UciMove;

    fn play(game: &mut Game, moves: &[&str]) {
        for uci in moves {
            let m = UciMove::from_ascii(uci.as_bytes()).unwrap().to_move(game.current()).unwrap();
            assert!(game.play(m));
        }
    }

    fn headers(result: &str) -> PgnHeaders<'_> {
        PgnHeaders { white: "Humano", black: "MiniMax (nivel 5)", date: "2026.11.29", result }
    }

    #[test]
    fn round_trip() {
        let mut game = Game::default();
        play(&mut game, &["e2e4", "e7e5", "g1f3", "b8c6", "f1c4", "g8f6", "e1g1", "f8c5"]);
        let pgn = write_pgn(&game, &headers("*"));
        assert!(pgn.contains("1. e4 e5 2. Nf3 Nc6 3. Bc4 Nf6 4. O-O Bc5 *"), "{pgn}");
        assert!(!pgn.contains("[FEN"));
        let read = read_pgn(&pgn).unwrap();
        assert_eq!(read.moves(), game.moves());
        assert_eq!(to_fen(read.current()), to_fen(game.current()));
    }

    #[test]
    fn custom_start_with_black_to_move() {
        let start = parse_fen("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1").unwrap();
        let mut game = Game::new(start);
        play(&mut game, &["e7e5", "g1f3"]);
        let pgn = write_pgn(&game, &headers("*"));
        assert!(pgn.contains("[FEN \"rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1\"]"));
        assert!(pgn.contains("1... e5 2. Nf3 *"), "{pgn}");
        assert_eq!(read_pgn(&pgn).unwrap().moves(), game.moves());
    }

    #[test]
    fn reads_comments_variations_and_annotations() {
        let pgn = "[Event \"x\"]\n[White \"a\"]\n\n1.e4 {mejor por prueba} e5 (1...c5 2.Nf3) 2. Nf3!? $1 Nc6\n; comentario de linea\n3.Bb5 a6?! 4. Ba4 Nf6 5. 0-0 1-0";
        let game = read_pgn(pgn).unwrap();
        assert_eq!(game.sans(), ["e4", "e5", "Nf3", "Nc6", "Bb5", "a6", "Ba4", "Nf6", "O-O"]);
    }

    #[test]
    fn rejects_illegal_moves() {
        // 2. Ke3 is not legal: the king is still on e1
        assert_eq!(read_pgn("1. e4 e5 2. Ke3 Ke6").err(), Some(PgnError::IllegalMove { move_number: 2, san: "Ke3".into() }));
        assert_eq!(read_pgn("1. e4 xyz").err(), Some(PgnError::UnknownMove("xyz".into())));
        assert_eq!(read_game("   ").err(), Some(PgnError::Empty));
    }

    #[test]
    fn read_game_detects_fen() {
        let game = read_game("8/8/8/4k3/8/8/4P3/4K3 w - - 0 1").unwrap();
        assert_eq!(game.ply(), 0);
        assert_eq!(to_fen(game.start()), "8/8/8/4k3/8/8/4P3/4K3 w - - 0 1");
        assert!(read_game("esto no es ajedrez").is_err());
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_786), (2026, 11, 29));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }
}
