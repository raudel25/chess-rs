# CLAUDE.md

Guía para trabajar en este repositorio con Claude Code.

## Comandos

```sh
cargo run --release                     # interfaz (default-run = chess-rs)
cargo test --release                    # tests (unitarios + tests/tactics.rs)
cargo build --release --all-targets     # compila también el binario match y los ejemplos
cargo run --release --bin match -- --white minimax --black mcts --games 16 --time 0.5 --threads 8
cargo run --release --example eval_ab -- 32 0.5
```

- Usa siempre `--release`: los tests tácticos dependen del tiempo y en debug el motor es mucho más lento.
- Toolchain fijada a **Rust 1.87** (`rust-version` en `Cargo.toml`, edition 2024). El resolver elige versiones de dependencias compatibles con esa versión (eframe 0.32, shakmaty 0.29). No subas dependencias a versiones que exijan un compilador más nuevo.
- La red puede ser lenta: si las dependencias ya están en caché, usa `--offline`.

## Arquitectura

Biblioteca (`src/lib.rs`) más dos binarios: la interfaz (`src/main.rs` + `src/ui/`) y `match` (`src/bin/match.rs`).

- `engine.rs`: trait `Engine` (`choose`, `reset`, `set_level`), `GameContext`, `Score`, `SearchInfo`, `allocate_time`.
  - Todo motor debe respetar `limit` y el flag `stop`.
  - Los motores corren en otro hilo dentro de un `Arc<Mutex<Box<dyn Engine>>>`.
- `eval.rs`: tablas PeSTO por fase, estructura de peones, pareja de alfiles, torres en columnas abiertas. `piece_value` (valores simples) solo se usa para ordenar jugadas y podar.
- `alphabeta.rs`: negamax con iterative deepening, TT, MVV-LVA, killers, null move, extensión de jaque y quiescence con delta pruning. La evaluación es intercambiable (`with_eval`), lo que permite hacer A/B de evaluaciones.
  - Niveles 1–9: presupuesto de nodos (`LEVELS`) + elegir al azar entre jugadas dentro de un margen (`pick_with_margin`).
  - `root_scores` está acotado por nodos, tiempo y profundidad: sin esos límites se colgaba.
- `mcts.rs`: arena de nodos (`Vec<Node>`). Cada expansión evalúa **todos** los hijos con quiescence. Priors PUCT, solver de mates, implicit minimax backups, reutilización del árbol entre jugadas.
  - Niveles: límite de iteraciones + temperatura en la elección final.
- `game.rs`: posiciones, SAN, hashes y `GameStatus` (mate, ahogado, material insuficiente, 50 jugadas, triple repetición).
- `pgn.rs`: lectura tolerante de PGN (comentarios, variantes, NAGs, enroque con ceros) y FEN; escritura de PGN.
- `ui/app.rs`: fases `Setup`/`Playing`, motores en hilos, reloj, pistas (motor propio a fuerza completa), PGN/FEN y configuración persistente (`Settings` con `#[serde(default)]`).
- `ui/board.rs`: dibujo del tablero e interacción (clic o arrastre, coronación, enroque, flechas, animaciones).
- `ui/i18n.rs`: traducciones de la interfaz (inglés y español). Ver *i18n* más abajo.
- `ui/native_menu.rs` (solo macOS): barra de menús nativa con `muda`.
  - Cada acción es un `MenuAction`, y `app.rs` las ejecuta en `run_menu_action` con los mismos métodos que los menús de la ventana (`copy_fen`, `toggle_pause`…).
  - Las marcas se sincronizan cada frame y el menú se reconstruye al cambiar de idioma.
  - `muda` es dependencia solo de macOS, porque en Linux necesita GTK. Allí los menús siguen dentro de la ventana (`top_menus`).

## Plataformas

- **macOS:** `scripts/bundle-macos.sh` crea el `.app` (`packaging/macos/Info.plist`, icono `.icns` generado con `iconutil`, firma ad-hoc). Una app abierta desde Finder no tiene `LANG` ni el `PATH` de la terminal: por eso el idioma se lee de `AppleLanguages` y Stockfish se busca también en `/opt/homebrew/bin`.
- **Linux:** `scripts/install-linux.sh` instala el binario, los iconos (`hicolor`) y `packaging/linux/chess-rs.desktop`. El app id de Wayland y el `StartupWMClass` son `chess-rs` (`APP_ID` en `main.rs`); si cambian, hay que cambiar también el `.desktop`.
  - No hay máquina Linux para probar. Como mínimo, comprueba que compila: `cargo check --release --target x86_64-unknown-linux-gnu --all-targets`.
- **Icono:** la fuente es `assets/icon.svg`. Los PNG de `assets/icon/` se generan con `cargo run --release --example make_icon`.

## i18n

- La biblioteca no produce textos para el usuario: devuelve datos (`GameStatus`, `PlayerKind`) y errores tipados (`PgnError`, `StockfishError`). Su `Display` en inglés es solo para logs y la línea de comandos.
- La interfaz traduce con `Tr` (`ui/i18n.rs`): `self.settings.tr()`.
  - Los textos fijos se añaden a la macro `texts!` con el inglés y el español juntos, así que no puede faltar ninguna de las dos.
  - Los textos con parámetros, o que dependen de un enum, son métodos de `Tr`.
- Para añadir un idioma: una variante en `Language`, su columna en `texts!` y sus ramas en los métodos. El compilador señala todo lo que falta.
- Idioma por defecto: el del sistema (`LC_ALL`/`LC_MESSAGES`/`LANG` y, en macOS, `AppleLanguages`), salvo que haya una configuración guardada de antes de la i18n, que mantiene el español.
- El binario `match`, los ejemplos y los mensajes de los tests están en inglés.

## Convenciones

- Comentarios, documentación del código (`///`, `//!`) y mensajes internos (`expect`, `panic!`) en **inglés**. Los textos visibles para el usuario no van en el código de la lógica: la interfaz los traduce (ver i18n).
- **Perspectiva de las puntuaciones:**
  - Búsqueda y `evaluate_static`: desde el jugador que mueve.
  - Nodos del MCTS: desde el jugador que movió hacia el nodo, y el signo se invierte en cada nivel al retropropagar.
  - Interfaz: convierte siempre a la perspectiva de las blancas.
- **Enroque en shakmaty:** `Move::to()` devuelve la casilla de la **torre**. En la interfaz usa `destination()` (`ui/board.rs`) para la casilla final del rey.
- Las puntuaciones de mate se ajustan por ply al guardarlas y leerlas de la TT (`to_tt` / `from_tt`).
- Las posiciones de los tests deben ser **legales**: shakmaty rechaza las ilegales (python-chess las aceptaba en silencio y un test antiguo probaba una posición imposible).

## Cómo medir cambios de fuerza

- Ningún cambio de motor o evaluación se da por bueno sin un A/B con partidas: `match` para motores distintos, o un ejemplo como `examples/eval_ab.rs` para dos variantes del mismo motor.
  - Usa aperturas aleatorias (`--random-plies`) y alterna colores.
  - Con menos de ~16 partidas hay mucho ruido.
- En partidas de un motor contra sí mismo las diferencias se exageran.
- Experimentos descartados (no repetirlos sin una idea nueva):
  - **MCTS con evaluación perezosa** (priors heurísticos y solo la hoja con quiescence): ~90× más iteraciones, pero solo 9–16 % contra la expansión completa.
  - **MCTS paralelizado por la raíz** (un árbol por hilo con ruido en los priors): 25 % contra un solo hilo.
  - **Niveles por profundidad máxima:** cada nivel le ganaba ~95 % al anterior. Los nodos dan una gradación mucho más suave.

## Trampas del entorno (macOS + zsh)

- En zsh, `set -- $var` no separa palabras: en bucles usa variables explícitas.
- No existe `timeout`. Para detectar cuelgues, pon un vigilante dentro del propio programa.
- No hay permiso de captura de pantalla: los cambios visuales de la interfaz los tiene que comprobar el usuario.
- Stockfish se busca en `STOCKFISH_PATH`, el `PATH` y `/opt/homebrew/bin`.
