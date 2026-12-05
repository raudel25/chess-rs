# Changelog

Notable changes to the project. The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added
- **Mobile app for iOS and Android** (`mobile/`, Flutter): play against MiniMax, MCTS, Greedy or Random with a level and a time per move, or two people on the same phone (optionally turning the board every move). Pieces move by tapping or dragging and slide into place; player bars show whose turn it is, the captured pieces and the material advantage; undo, board flip, the move list and English/Spanish texts. The engines run in Rust through `flutter_rust_bridge` (`mobile/rust`).

- **Hint in the mobile app:** an arrow with the move full-strength MiniMax would play (1.5 s of thinking, as on the desktop).
- **Android APK in the releases** (arm64), built by the release workflow and signed with the release key from the repository secrets.
- **Makefile** to run and install both apps: `make desktop`, `make mobile`, `make install-desktop` and `make install-mobile`, the mobile ones on the device given by `DEVICE` (`scripts/install-mobile.sh`).

### Changed
- The desktop interface is behind the `gui` feature (on by default), so the library builds without egui for the mobile app.

## [0.3.0] - 2026-11-30

### Added
- **MiniMax went from ~2450 to ~2700 Elo** at 0.5 s per move, measured against Stockfish limited by rating (47.5 % against 2800 and 10 % against 3000 in 40 games each), with the three changes below.
- **Stronger MiniMax search (~2450 → ~2600 Elo at 0.5 s per move, measured against Stockfish limited by rating):**
  - Aspiration windows and principal variation search at the root.
  - Pruning from the static evaluation: reverse futility, futility and late move pruning, a null move reduced more the further the position is above beta, and late move reductions adjusted by node type and by whether the position is improving.
  - Static exchange evaluation: captures that lose material are skipped in the quiescence search and ordered last.
  - In the same time it reaches depth 15 instead of 12 in the reference position, and it scores 82 % (73-10, 17 draws) against the previous search. The `search_ab` example reproduces the comparison.
- **Better move ordering for MiniMax:** countermove heuristic (the quiet reply that refuted the previous move) and continuation history (how good a quiet move is after the previous move and after our own one before it). The history tables are updated with "gravity" and the quiet moves searched before a cutoff are penalized. It scores 63 % (44-18, 38 draws) against the previous search.
- **Tuned evaluation (Texel's method):** the weights were fitted on 1.6 million quiet positions from 20 000 games of the engine against itself, starting from the PeSTO tables, with regularization and early stopping against overfitting. New terms: mobility of the pieces, attacks around the enemy king, pawn shield, king on an open file and tempo. It scores 62 % (50-27, 23 draws) against the PeSTO evaluation with the same search. The weights live in the generated `src/eval_params.rs`; the `texel_data` and `texel_tune` examples regenerate them, and `eval_ab` compares against the frozen PeSTO evaluation.
- `match --stockfish-elo N` plays Stockfish limited to a rating (1320–3190) and the result shows the Elo difference, to measure the absolute strength of our engines.

### Changed
- The transposition table is a fixed array of 32 MiB (two-entry buckets, the deeper search and the newest) instead of a hash map that was cleared when it reached 4 million entries. New `tt` module.
- The node budgets of MiniMax levels 1–9 were recalibrated (after the search changes and again after the tuned evaluation) so each level plays like before: about 50 % against the same level of the previous engine in 96 games.
- The release commit on `develop` is marked `[skip ci]`: the release workflow on `main` already runs the tests, so they no longer run twice per release.

### Fixed
- The *Undo*, *Flip* and *Puzzles* buttons showed `□` instead of their icon: egui's fonts have no glyph for `↶`, `⇅` or `🧩`. They now use `↩`, `🔃` and `🎯`, and a test checks that every interface text can be drawn with the default fonts.

## [0.2.0] - 2026-11-29

### Added
- **CI and releases:** GitHub Actions tests every push and pull request on Linux and macOS, and every push to `main` publishes a release (tag `vX.Y.Z`, macOS app, Linux package and notes from this changelog). `scripts/release.sh` and the `/release` Claude Code skill prepare the release from `develop`.
- The Linux installer uses the prebuilt binary when run from a release package.
- **MiniMax: late move reductions, history heuristic and principal variation search.** Late quiet moves are searched less deeply (and re-searched if they turn out better). It reaches about 4 more plies in the same time (depth 12 instead of 8 in the reference position) and scores 66 % (17-7, 8 draws) against the previous search. The `search_ab` example reproduces the comparison. Levels 1–8 are practically unchanged (LMR only acts from depth 3) and the gap between neighbouring levels is still 70–85 %.
- **Game review:** evaluation graph, inaccuracies/mistakes/blunders graded by the drop in winning chances (lichess formula) with the best alternative on the board, and accuracy and ACPL per side. New `review` module.
- **Live analysis** with the three best lines (multi-PV) of the position on the board; it pauses while an engine thinks. `AlphaBeta::analyze` and `pv_from_tt` in the library.
- **Puzzle mode** with 119 puzzles (mates in 1–3, material wins) generated with our engine (`examples/make_puzzles.rs`) and confirmed by Stockfish (`examples/verify_puzzles.rs`). Hints, solution, retry and saved statistics. New `puzzle` module.
- **Sounds** (move, capture, check, end of game, puzzle right/wrong), synthesised as WAV and played with the system player, with no audio dependency.
- **The game in progress is saved** and restored, with its clocks, when the app opens again.
- **Native macOS menu bar** (Game, View, Window) with keyboard shortcuts. On Linux the menus stay inside the window.
- **Application icon** (`assets/icon.svg`: Cburnett knight on a wooden board) for the window, the Dock and the launcher. The `make_icon` example renders the PNGs.
- **Packaging:** `scripts/bundle-macos.sh` builds `Chess.app` (Info.plist, `.icns`, ad-hoc signature) and `scripts/install-linux.sh` installs the binary, the icons and a `.desktop` entry.
- The window title follows the language.
- **English and Spanish interface** (Options → Language). The system language by default; settings saved by an earlier version keep Spanish.
- Typed `PgnError` and `StockfishError` in the library, so the interface can translate them.
- **Game setup:** when the app opens or *New* is pressed, the game waits in the starting position until **▶ Start** is pressed, so everything can be configured before an engine moves.
- **Levels 1–10** for MiniMax, MCTS and Stockfish:
  - **MiniMax:** node budget (~1.7× per level) and "human" mistakes on the low levels. Each level beats the previous one 70–80 % of the time in engine-vs-itself games.
  - **MCTS:** iteration limit and randomness in the final choice.
  - **Stockfish:** the level maps to its *Skill Level*.
- **Game clock** with increment and presets (1+0, 3+2, 5+0, 5+3, 10+5, 15+10). Running out of time loses unless the opponent cannot mate. Undo restores the clocks.
- **Engine maximum per move** with a clock, configurable (5 s by default).
- Configurable **pause between moves** when only engines play, so the game can be followed. It does not count on the clock.
- **Hints:** 💡 button or `H` key, which shows an arrow with the best move.
- **Optional arrow** with the move the engine is considering.
- **PGN and FEN:** copy the FEN, copy or save the PGN (in `~/Documents/chess-rs/`) and load a pasted FEN or PGN. New `pgn` module with tests.
- `CLAUDE.md` and this `CHANGELOG.md`.

### Changed
- Comments, code documentation, internal messages and project documents are in English.
- The library no longer contains Spanish text: `GameStatus` and `PlayerKind` are shown in English through `Display` (for logs and the command line), and the interface translates them.
- The `match` binary, the examples and the test messages are in English.
- The Stockfish level uses the same 1–10 selector as the other engines, instead of its own 0–20 slider.
- `match`: `--white-level` and `--black-level` replace `--skill`.
- The ⚙ Options and 📄 Game menus take their own row.

### Fixed
- The lines of the multi-PV analysis are shown best first (with reductions, a later line can come out slightly better than an earlier one).
- The low MiniMax levels could keep thinking forever: the step that scores every move had no node, time or depth limit. Also, when interrupted, it chose among a partial list of moves.
- With long clocks the engine thought for minutes per move (~2 minutes with 60 minutes).
- The menus were drawn over the top player's line.
- The pause before an engine moves counted on its clock.

## 2026-11-29

### Added
- Phased evaluation with PeSTO tables, pawn structure (passed, doubled, isolated), bishop pair and rooks on open files. It scores 83 % against MiniMax with the classic evaluation and 81 % with MCTS. The `eval_ab` example reproduces the comparison.
- Test that engines move in a position that appears for the second time.
- `cargo run` opens the interface by default.

### Changed
- MiniMax: when time runs out in the middle of a depth, it uses the already searched moves that beat the previous best. It also estimates the cost of the next depth and does not start it if it could not use it.

### Notes
- Two MCTS improvements were tried and discarded:
  - **Lazy evaluation:** ~90× more iterations, but it played worse.
  - **Root parallelization:** it lost against a single thread.

  The details are in `CLAUDE.md`.

## 2026-11-28

### Added
- Rust port of the [Chess](https://github.com/raudel25/Chess) project (Python + pygame).
- **Engines:**
  - Random and greedy.
  - MiniMax (alpha-beta negamax with iterative deepening, transposition table, quiescence, null move and check extension).
  - MCTS (quiescence evaluation, PUCT priors, mate solver and implicit minimax backups).
  - Stockfish over UCI.
- **egui interface:**
  - Players and time panel.
  - Board with click or drag, legal moves, promotion, castling and animations.
  - Evaluation bar, captured pieces and a navigable move list.
  - Engines on another thread and persistent settings.
- `match` binary for games without the interface, and tactical tests.
