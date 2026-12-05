# chess-rs

Chess in Rust with a graphical interface ([egui](https://github.com/emilk/egui)) and several engines:

| Player | Description |
|---|---|
| Human | Moves by clicking or dragging the piece |
| Random | Random legal move |
| Greedy | Best evaluation at depth 1 |
| MiniMax | Negamax with alpha-beta pruning, iterative deepening with aspiration windows, transposition table, principal variation search, late move reductions, killer moves and history heuristic, static exchange evaluation, quiescence search, adaptive null move, reverse futility, futility and late move pruning, and check extension. It uses an unfinished search depth and does not start one it would not have time to use |
| MCTS | Monte Carlo Tree Search with quiescence evaluation, PUCT priors, a mate solver and *implicit minimax backups* |
| Stockfish | External engine over UCI (it must be installed) |

It is the Rust port of [Chess](https://github.com/raudel25/Chess) (Python + pygame). The changes of each version are in [CHANGELOG.md](CHANGELOG.md).

The interface is available in English and Spanish. There is also a **mobile app for iOS and Android** ([below](#mobile-app-ios-and-android)) that uses the same engines.

### Evaluation

All the built-in engines share the same static evaluation (`src/eval.rs`), with a middlegame and an endgame weight for every term, blended according to the material left:

- Material and a table of squares for each piece.
- Pawn structure: passed pawns (by rank), doubled and isolated pawns.
- Bishop pair and rooks on open or half-open files.
- Mobility of knights, bishops, rooks and queens.
- King safety: attacks on the squares around the king, pawn shield and open files.
- Tempo (the side to move).

The weights (`src/eval_params.rs`) were fitted with [Texel's tuning method](https://www.chessprogramming.org/Texel%27s_Tuning_Method) on 1.6 million positions from games of the engine against itself, starting from the [PeSTO](https://www.chessprogramming.org/PeSTO%27s_Evaluation_Function) tables. The tuned evaluation scores 62 % against the PeSTO one with the same search (`cargo run --release --example eval_ab -- 100 0.2`), which in turn scored 83 % against a classic evaluation of material and one table per piece (`eval_ab -- 32 0.5 classic`).

## Usage

Requires Rust 1.87 or later.

```sh
cargo run --release    # or: make desktop
```

`make help` lists the shortcuts to run and install the desktop and mobile apps.

- **Setup:** when the app opens or *New* is pressed, the game waits in a setup phase: you choose players, levels and time control, and nobody moves until you press **▶ Start**.
- **Levels 1–10** for MiniMax, MCTS and Stockfish; 10 is full strength. In MiniMax each level searches ~1.5× more positions than the previous one, and the low levels make "human" mistakes (they pick among moves almost as good as the best). Measured in engine-vs-itself games, each level beats the previous one 70–80 % of the time.
- **Time:** a fixed time per move for the engines, or a game **clock** with increment (1+0, 3+2, 5+3, 10+5…) for both players. Running out of time loses. With a clock, the engine spreads its time but never thinks longer than a configurable maximum per move (5 s by default).
- **Engines only:** a configurable *pause between moves* (1 s by default) lets you follow the game; the pause does not count on the clock.
- **Hints:** the 💡 button (or `H`) draws an arrow with the best move. Optionally, a blue arrow shows the move the engine is considering (Options).
- **Game (📄):** copy the FEN of the position, copy or save the game as PGN (in `~/Documents/chess-rs/`) and load a pasted FEN or PGN.
- **Game review:** when a game ends (or from the *Game* menu), every position is analysed: an evaluation graph (click it to jump to a move), inaccuracies `?!`, mistakes `?` and blunders `??` marked in the move list with the best alternative shown on the board, and the accuracy and average centipawn loss of each side. Moves are graded by the drop in winning chances, as lichess does.
- **Live analysis:** the three best lines with their evaluation for the position on the board (Options). It pauses while an engine is thinking, so it does not take CPU from it.
- **Puzzles (🎯):** 119 tactical puzzles (mates in 1–3 and material wins) with hints, solution, retry and statistics. They were generated with our own engine and every one is confirmed by Stockfish.
- **Sounds** for moves, captures, check, end of game and puzzles (they can be turned off in Options). They are synthesised by the app and played with the system player (`afplay`, `paplay` or `aplay`).
- **The game in progress is kept:** when the app opens again it is restored, with the clocks, ready to continue.
- **Move list:** click a move to review that position.
- **Options (⚙):** language (English or Spanish), board theme, coordinates, legal moves, evaluation bar, engine arrow, live analysis and sounds.
- **Language:** the first time, the system language is used; settings saved by a version older than the translations keep Spanish, which was the only language then.
- **Shortcuts:** `←`/`→` navigate, `↑`/`↓` first/last, `F` flip, `H` hint, `Ctrl+Z` undo, `Ctrl+N` new game.

The engines think on another thread, so the window never freezes. Settings are kept between sessions.

### Menus

On macOS the menus (*Game* and *View*) are in the system menu bar, with shortcuts: `⌘N` new game, `⌘↩` start, `⌘Z` undo, `⌘P` pause, `⌘R` review the game, `⌘S` save PGN, `⌘O` load, `⌘⇧C` copy PGN and `⌘Q` quit. On Linux they are inside the window (⚙ Options and 📄 Game).

## Installation

`make install-desktop` runs the script for the current system (below).

### macOS

```sh
./scripts/bundle-macos.sh            # builds target/release/bundle/Chess.app
./scripts/bundle-macos.sh --install  # and copies it to ~/Applications
```

The `.app` includes the icon, the localized name and an ad-hoc signature: it runs on the Mac where it is built. On another Mac, macOS asks for confirmation the first time, because it is not signed with a developer certificate.

### Linux

```sh
./scripts/install-linux.sh              # binary, icons and application menu entry (~/.local)
./scripts/install-linux.sh --uninstall
```

`PREFIX` changes the destination (for example `PREFIX=/usr/local`). Building needs the X11/Wayland development libraries egui requires. On Debian/Ubuntu: `sudo apt install libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libgl1-mesa-dev`.

### Puzzles

The collection is `assets/puzzles.txt`. To regenerate it and check it against Stockfish:

```sh
cargo run --release --example make_puzzles -- 120
cargo run --release --example verify_puzzles
```

Remove the puzzles that `verify_puzzles` reports (another move also wins, so they are ambiguous).

### Tuning the evaluation

```sh
cargo run --release --example texel_data -- 20000 10     # self-play positions (about 30 minutes on 10 cores)
cargo run --release --example texel_tune -- target/texel/positions.txt 1000 1e-8
```

`texel_tune` rewrites `src/eval_params.rs`. Check the new weights with `eval_ab` before keeping them.

### Icon

The icon is `assets/icon.svg`. After changing it, regenerate the PNGs with `cargo run --release --example make_icon`.

### Stockfish

It is looked up in `STOCKFISH_PATH`, in the `PATH` and in the usual locations (`/opt/homebrew/bin`, `/usr/local/bin`, `/usr/games`). On macOS: `brew install stockfish`.

## Mobile app (iOS and Android)

`mobile/` is a [Flutter](https://flutter.dev) app that runs the same Rust engines on the phone through [flutter_rust_bridge](https://github.com/fzyzcjy/flutter_rust_bridge):

- **Against the computer:** MiniMax, MCTS, Greedy or Random, levels 1–10 and a time per move, playing White, Black or a random colour.
- **Two players** on the same phone, optionally turning the board towards the side to move.
- Move by tapping or dragging; pieces slide into place. Player bars show whose turn it is, the captured pieces and the material advantage; the move list scrolls along the top. Undo, flip board, a hint (an arrow with the move full-strength MiniMax would play) and a result dialog at the end of the game.
- English and Spanish (the system language by default). Settings are kept between sessions.

Stockfish is not available on mobile (iOS does not allow starting other programs).

Each [release](../../releases) includes the Android APK (`chess-rs-X.Y.Z-android-arm64.apk`) for 64-bit ARM phones: open it on the phone and allow installing apps from that source.

Requirements: Flutter, Xcode (iOS) or the Android SDK and NDK (Android), plus the Rust targets and tools:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim aarch64-linux-android
cargo install cargo-ndk
cargo install flutter_rust_bridge_codegen --version 2.12.0   # only to regenerate the bindings
```

```sh
cd mobile
flutter run                            # on a connected phone, simulator or emulator
flutter build ios --simulator --debug
flutter build apk --release
```

Or from the repository root, where `DEVICE` is an id or name from `flutter devices` (`make devices`):

```sh
make mobile DEVICE=emulator-5554           # run in debug, with hot reload
make install-mobile DEVICE="iPhone 17"     # build and install; the first device when DEVICE is omitted
```

The Rust side is `mobile/rust` (`api/chess.rs`), compiled during the Flutter build. After changing it, regenerate the Dart bindings with `flutter_rust_bridge_codegen generate` from `mobile/`. The library builds without the desktop interface with `--no-default-features` (the interface is the `gui` feature, on by default).

## Games without the interface

```sh
cargo run --release --bin match -- --white minimax --black mcts --games 10 --time 1 --threads 8
```

Options: `--games`, `--time` (seconds per move), `--max-plies`, `--random-plies` (random opening moves, shared by each pair of games), `--threads`, `--white-level`/`--black-level` (1–10, for the `--white` and `--black` engines), `--stockfish-elo` (1320–3190: Stockfish limited to that rating instead of a level, to measure our engines) and the MCTS parameters (`--c-puct`, `--minimax-weight`, `--value-scale`, `--prior-temperature`).

For example, to check how the levels are graded:

```sh
cargo run --release --bin match -- --white minimax --black minimax --white-level 3 --black-level 4 --games 16 --time 0.3 --threads 8 --random-plies 4
```

And to estimate the Elo of MiniMax at full strength (about 2700 at 0.5 s per move, on Stockfish's rating scale):

```sh
cargo run --release --bin match -- --white minimax --black stockfish --stockfish-elo 2800 --games 40 --time 0.5 --threads 10 --random-plies 4
```

## Tests

```sh
cargo test --release
```

The tests of the mobile bridge (castling, promotion, undo and engine games) run with `cargo test --release` from `mobile/rust`.

Tactical positions (mate in 1 for each color, mate in 2 with a queen sacrifice, hanging queen, avoiding stalemate), multi-line analysis, game review, the bundled puzzles, time limit, symmetry and terms of the evaluation, levels, clock time allocation, PGN/FEN reading and writing, sounds, translations and threefold repetition detection.

## Layout

| Path | Contents |
|---|---|
| `src/engine.rs` | `Engine` trait, game context, scores and clock time allocation |
| `src/eval.rs`, `src/eval_params.rs` | Static evaluation and its tuned weights |
| `src/tt.rs` | Transposition table |
| `src/alphabeta.rs` | MiniMax and its levels |
| `src/mcts.rs` | Monte Carlo Tree Search and its levels |
| `src/players.rs`, `src/stockfish.rs` | Random, greedy and Stockfish over UCI |
| `src/game.rs`, `src/pgn.rs` | Game state, end of game and PGN/FEN |
| `src/review.rs`, `src/puzzle.rs` | Game review (move grading) and puzzles |
| `src/ui/` | Interface: application (`app.rs` and `app/` for the review, live analysis and puzzles), board, translations (`i18n.rs`), sounds, native macOS menu (`native_menu.rs`) and piece images |
| `assets/puzzles.txt` | Puzzle collection (generated, checked with Stockfish) |
| `assets/icon.svg`, `assets/icon/` | Application icon and its PNGs |
| `packaging/`, `scripts/` | `Info.plist` and `.desktop`, plus the packaging and installation scripts |
| `src/bin/match.rs` | Games without the interface |
| `mobile/` | Mobile app (Flutter): `lib/` interface, `rust/` bridge to the library, `rust_builder/` its build glue |
| `examples/eval_ab.rs`, `examples/search_ab.rs` | A/B of the current evaluation and search against earlier versions |
| `examples/budget_depth.rs` | Depth reached by each level (to calibrate the levels) |
| `examples/texel_data.rs`, `examples/texel_tune.rs` | Evaluation tuning (Texel's method) |
| `examples/make_puzzles.rs`, `examples/verify_puzzles.rs` | Puzzle generation and verification |

## Development

- `develop` is the working branch and `main` holds the released versions.
- GitHub Actions builds and tests every push and pull request on Linux and macOS.
- A push to `main` publishes the release: the version in `Cargo.toml` becomes the tag `vX.Y.Z`, with the macOS app, the Linux package and the notes of that version from the changelog.
- Releases are made with `scripts/release.sh <major|minor|patch|X.Y.Z> [--dry-run]` from `develop` (or the `/release` skill in Claude Code). Changes are recorded in the `[Unreleased]` section of `CHANGELOG.md` as they land.

## Credits

Pieces and icon: [Cburnett](https://commons.wikimedia.org/wiki/Category:SVG_chess_pieces) set (Wikimedia Commons), licensed GFDL / BSD / GPL. Chess rules: [shakmaty](https://github.com/niklasf/shakmaty).
