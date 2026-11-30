//! Lectura y escritura de partidas en PGN y de posiciones en FEN.

use shakmaty::fen::Fen;
use shakmaty::san::San;
use shakmaty::{CastlingMode, Chess, Color, EnPassantMode, Position};

use crate::game::{Game, GameStatus};

/// FEN de una posicion.
pub fn to_fen(pos: &Chess) -> String {
    Fen::from_position(pos, EnPassantMode::Legal).to_string()
}

/// Posicion a partir de una FEN.
pub fn parse_fen(text: &str) -> Result<Chess, String> {
    let fen = Fen::from_ascii(text.trim().as_bytes()).map_err(|e| format!("FEN invalida: {e}"))?;
    fen.into_position(CastlingMode::Standard).map_err(|e| format!("posicion ilegal: {e}"))
}

/// Resultado en notacion PGN.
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
    /// Fecha en formato `AAAA.MM.DD`.
    pub date: &'a str,
    /// `1-0`, `0-1`, `1/2-1/2` o `*`.
    pub result: &'a str,
}

/// Escribe la partida en PGN.
pub fn write_pgn(game: &Game, headers: &PgnHeaders) -> String {
    let mut out = String::new();
    let tags = [
        ("Event", "Partida de chess-rs"),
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

    // texto de las jugadas, cortado en lineas de como mucho 80 caracteres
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

/// Quita comentarios `{...}` y `;...`, variantes `(...)` y anotaciones `$n`.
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

/// Lee una partida en PGN (solo la linea principal de la primera partida).
pub fn read_pgn(text: &str) -> Result<Game, String> {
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
        // numeros de jugada, sueltos o pegados a la jugada: "12.", "12...", "12.e4"
        let token = match raw.find(|c: char| !c.is_ascii_digit()) {
            None => continue,
            Some(i) if i > 0 && raw[i..].starts_with('.') => raw[i..].trim_start_matches('.'),
            _ => raw,
        };
        // algunos programas escriben el enroque con ceros
        let token = token.replace("0-0-0", "O-O-O").replace("0-0", "O-O");
        let clean = token.trim_end_matches(['+', '#', '!', '?']);
        if clean.is_empty() {
            continue;
        }
        let san = San::from_ascii(clean.as_bytes()).map_err(|_| format!("jugada no reconocida: {token}"))?;
        let m = san
            .to_move(game.current())
            .map_err(|_| format!("jugada ilegal en la jugada {}: {token}", game.ply() / 2 + 1))?;
        game.play(m);
    }
    Ok(game)
}

/// Lee una posicion FEN o una partida PGN, segun lo que parezca el texto.
pub fn read_game(text: &str) -> Result<Game, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("no hay texto".into());
    }
    // una FEN es una sola linea con las filas separadas por '/'
    if !text.contains('\n') && !text.starts_with('[') && text.split_whitespace().next().is_some_and(|b| b.matches('/').count() == 7) {
        return parse_fen(text).map(Game::new);
    }
    read_pgn(text)
}

/// Fecha UTC de hoy en formato PGN (`AAAA.MM.DD`).
pub fn today() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    format!("{y:04}.{m:02}.{d:02}")
}

/// Dias desde 1970-01-01 a fecha civil (algoritmo de Howard Hinnant).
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
        assert!(read_pgn("1. e4 e5 2. Ke3 Ke6 3. Qh5").is_err());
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
