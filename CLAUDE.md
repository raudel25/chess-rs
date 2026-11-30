# CLAUDE.md

Guide for working on this repository with Claude Code.

## Commands

```sh
cargo run --release                     # interface (default-run = chess-rs)
cargo test --release                    # tests (unit tests + tests/tactics.rs)
cargo build --release --all-targets     # also builds the match binary and the examples
cargo run --release --bin match -- --white minimax --black mcts --games 16 --time 0.5 --threads 8
cargo run --release --example eval_ab -- 32 0.5
```

- Always use `--release`: the tactical tests depend on time and the engine is much slower in debug.
- The toolchain is pinned to **Rust 1.87** (`rust-version` in `Cargo.toml`, edition 2024). The resolver picks dependency versions compatible with it (eframe 0.32, shakmaty 0.29, muda 0.19). Do not bump dependencies to versions that need a newer compiler.
- The network can be slow: if the dependencies are already cached, use `--offline`. Ask before anything that downloads a lot (for example installing another target).

## Architecture

A library (`src/lib.rs`) plus two binaries: the interface (`src/main.rs` + `src/ui/`) and `match` (`src/bin/match.rs`).

- `engine.rs`: `Engine` trait (`choose`, `reset`, `set_level`), `GameContext`, `Score`, `SearchInfo`, `allocate_time`.
  - Every engine must respect `limit` and the `stop` flag.
  - Engines run on another thread inside an `Arc<Mutex<Box<dyn Engine>>>`.
- `eval.rs`: PeSTO tables per phase, pawn structure, bishop pair, rooks on open files. `piece_value` (simple values) is only used to order moves and prune.
- `tt.rs`: fixed transposition table (32 MiB, buckets with a depth-preferred and an always-replace entry, a generation per search). Entries are packed into two `u64` so the table is zeroed memory that costs nothing until used; moves are stored as 16 bits (`encode_move`/`decode_move`).
- `alphabeta.rs`: negamax with iterative deepening and aspiration windows, TT, MVV-LVA, killers, countermoves, history and continuation history (with gravity and penalties for the quiet moves tried before a cutoff), PVS (also at the root), late move reductions (`lmr_reduction`, from depth 3 and the 4th move, quiet moves only; less in PV nodes, more when not *improving*), static exchange evaluation (`see`), adaptive null move, reverse futility, futility and late move pruning (non-PV nodes only), check extension and quiescence with delta and SEE pruning. The evaluation is pluggable (`with_eval`), which allows A/B testing of evaluations.
  - `evals[ply]` keeps the static evaluation along the path for the *improving* flag, and `stack[ply]` the move made (as `piece_to`) for the countermove and continuation history; the root and `root_scores`/`root_excluding` set index 0.
  - Levels 1–9: node budget (`LEVELS`) plus a random pick among moves within a margin (`pick_with_margin`).
  - Any search change alters what a node budget is worth: recalibrate `LEVELS` so each new level scores ~50 % against the same level of the previous search (`search_ab <games> <secs> <level>`, ≥96 games: node-limited games are fast).
  - `root_scores` is bounded by nodes, time and depth: without those limits it could hang.
- `mcts.rs`: node arena (`Vec<Node>`). Each expansion evaluates **all** children with quiescence. PUCT priors, mate solver, implicit minimax backups, tree reuse between moves.
  - Levels: iteration limit plus a temperature for the final choice.
- `alphabeta.rs` also has the multi-line analysis (`analyze`: best move, then the best excluding it…) and `pv_from_tt`, used by the live analysis, the review and the puzzle generator.
- `review.rs`: grades every move by the drop in winning chances (lichess formula and thresholds), plus accuracy and ACPL per side.
- `puzzle.rs`: puzzle format (`FEN;UCI solution;theme`), move checking (any mate is accepted as the last move) and the bundled collection (`assets/puzzles.txt`, `include_str!`).
- `game.rs`: positions, SAN, hashes and `GameStatus` (mate, stalemate, insufficient material, 50 moves, threefold repetition).
- `pgn.rs`: lenient PGN reading (comments, variations, NAGs, castling with zeros) and FEN; PGN writing.
- `ui/app.rs`: `Setup`/`Playing` phases, engines on threads, clock, hints (own full-strength engine), PGN/FEN and persistent settings (`Settings` with `#[serde(default)]`).
- `ui/app/` (submodules of `app.rs`, so they can use its private fields): `review.rs` (review job and board annotations), `analysis.rs` (live analysis thread, paused while an engine thinks and off in puzzles), `puzzles.rs` (puzzle mode; the game in Play mode is stashed and restored).
- `ui/sound.rs`: sounds synthesised as WAV in the temp folder and played with `afplay`/`paplay`/`aplay`; no audio crate (they would need downloading and system libraries). `ui/review_view.rs`: evaluation graph and review summary.
- `ui/board.rs`: board drawing and interaction (click or drag, promotion, castling, arrows, animations).
- `ui/i18n.rs`: interface translations (English and Spanish). See *i18n* below.
- `ui/native_menu.rs` (macOS only): native menu bar with `muda`.
  - Each action is a `MenuAction`; `app.rs` runs them in `run_menu_action` with the same methods as the in-window menus (`copy_fen`, `toggle_pause`…).
  - Check marks are synced every frame and the menu is rebuilt when the language changes.
  - `muda` is a macOS-only dependency because it needs GTK on Linux. There the menus stay inside the window (`top_menus`).

## Branches, CI and releases

- `develop` is the working branch (default on GitHub). `main` only receives releases.
- `.github/workflows/ci.yml`: build and tests on Linux and macOS, on every push (except `main`) and on every pull request. It is also called by the release workflow.
- `.github/workflows/release.yml`: on every push to `main`, if the version in `Cargo.toml` has no tag yet, it runs the tests, builds `Chess.app` (zip) and the Linux package (tar.gz), and publishes the GitHub release `vX.Y.Z` with the notes of that version from `CHANGELOG.md`.
- To release, use the `/release` skill (`.claude/skills/release/`) or `scripts/release.sh <major|minor|patch|X.Y.Z> [--dry-run]` from a clean `develop` in sync with origin. The script bumps the version, dates the changelog, runs the tests, merges `develop` into `main` and pushes both. Always confirm with the user before running it without `--dry-run`.
- Keep `## [Unreleased]` in `CHANGELOG.md` up to date as changes land: it becomes the release notes.
- macOS runner minutes count 10× in private repositories; keep the workflows lean.

## Platforms

- **macOS:** `scripts/bundle-macos.sh` builds the `.app` (`packaging/macos/Info.plist`, `.icns` icon made with `iconutil`, ad-hoc signature). An app opened from Finder has neither `LANG` nor the terminal's `PATH`: that is why the language is read from `AppleLanguages` and Stockfish is also looked up in `/opt/homebrew/bin`.
- **Linux:** `scripts/install-linux.sh` installs the binary, the icons (`hicolor`) and `packaging/linux/chess-rs.desktop`. The Wayland app id and the `StartupWMClass` are `chess-rs` (`APP_ID` in `main.rs`); if they change, the `.desktop` must change too.
  - There is no Linux machine to test on, and the Linux compile check has not been run (it needs downloading the target, and the network is slow). When possible: `cargo check --release --target x86_64-unknown-linux-gnu --all-targets`.
- **Icon:** the source is `assets/icon.svg`. The PNGs in `assets/icon/` are generated with `cargo run --release --example make_icon`. A rendered PNG can be opened with the Read tool to check it visually.

## i18n

- The library produces no user-facing text: it returns data (`GameStatus`, `PlayerKind`) and typed errors (`PgnError`, `StockfishError`). Their English `Display` is only for logs and the command line.
- The interface translates with `Tr` (`ui/i18n.rs`): `self.settings.tr()`.
  - Fixed texts are added to the `texts!` macro with English and Spanish together, so neither can be missing.
  - Texts with parameters, or that depend on an enum, are methods of `Tr`.
- To add a language: a `Language` variant, its column in `texts!` and its arms in the methods. The compiler points out everything that is missing.
- Default language: the system one (`LC_ALL`/`LC_MESSAGES`/`LANG` and, on macOS, `AppleLanguages`), except for settings saved before i18n existed, which keep Spanish.
- The `match` binary, the examples and the test messages are in English.

## Conventions

- Comments, code documentation (`///`, `//!`), internal messages (`expect`, `panic!`) and the project documents (README, CHANGELOG, this file) are in **English**. User-facing text does not live in the logic code: the interface translates it (see i18n).
- **Score perspective:**
  - Search and `evaluate_static`: from the side to move.
  - MCTS nodes: from the player who moved into the node; the sign flips at each level during backpropagation.
  - Interface: always converts to White's point of view.
- **Castling in shakmaty:** `Move::to()` returns the **rook's** square. In the interface use `destination()` (`ui/board.rs`) for the king's final square.
- Mate scores are adjusted by ply when stored in and read from the TT (`to_tt` / `from_tt`).
- Test positions must be **legal**: shakmaty rejects illegal ones (python-chess accepted them silently, and an old test checked an impossible position).

## Measuring strength changes

- **Absolute strength:** `match --white minimax --black stockfish --stockfish-elo N --games 40 --time 0.5 --threads 10 --random-plies 4` at two ratings around the expected one. At 0.5 s per move MiniMax measured ~2450 before aspiration/pruning/SEE and ~2600 after (26 % against 2800, 9 % against 3000). It is Stockfish's `UCI_Elo` scale (engine lists), not FIDE.
- No engine or evaluation change counts as an improvement without an A/B with games: `match` for different engines, or an example like `examples/eval_ab.rs` for two variants of the same engine.
  - Use random openings (`--random-plies`) and alternate colors.
  - With fewer than ~16 games there is a lot of noise.
- Engine-vs-itself games exaggerate differences.
- `examples/search_ab.rs` keeps a frozen copy of an earlier search (`examples/search_ab/old_alphabeta.rs`, now the search before aspiration windows, the static-eval pruning and SEE) to A/B search changes; refresh it when a change is accepted. `examples/budget_depth.rs` shows the depth each level reaches.
  - LMR/history/PVS scored 66 % in 32 games at 0.5 s.
  - Cumulative, 100 games at 0.2 s: aspiration + root PVS 60 %; + static-eval pruning 77 %; + SEE 82 %. Engine-vs-engine results exaggerate: against Stockfish it was +150 Elo.
  - Fixed transposition table alone: 50 % at 0.2 s (the old map never filled up in such short searches, and the fixed table is a bit slower per node). With countermove and continuation history: 63 %.
- Level gradation needs **at least ~48 games per pair**: with 16 games a 2-vs-3 pair came out 50 % and with 48 it was 84 %.
- **Puzzles:** after regenerating them with `make_puzzles`, run `verify_puzzles` (Stockfish) and remove the reported ones: a puzzle where another move also wins is unfair.
- Discarded experiments (do not repeat them without a new idea):
  - **MCTS with lazy evaluation** (heuristic priors and only the leaf evaluated with quiescence): ~90× more iterations, but only 9–16 % against full expansion.
  - **MCTS root parallelization** (one tree per thread with noise in the priors): 25 % against a single thread.
  - **Levels by maximum depth:** each level beat the previous one ~95 % of the time. Node budgets give a much smoother progression.

## Environment pitfalls (macOS + zsh)

- In zsh, `set -- $var` does not split words: use explicit variables in loops.
- There is no `timeout`. To detect hangs, put a watchdog inside the program itself.
- There is no screen-capture or accessibility permission: visual changes to the interface (and the native menu) must be checked by the user.
- Stockfish is looked up in `STOCKFISH_PATH`, the `PATH` and `/opt/homebrew/bin`.
