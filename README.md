# chess-rs

Ajedrez en Rust con interfaz gráfica ([egui](https://github.com/emilk/egui)) y varios motores:

| Jugador | Descripción |
|---|---|
| Humano | Mueve con clic o arrastrando la pieza |
| Aleatorio | Jugada legal al azar |
| Voraz | Mejor evaluación a profundidad 1 |
| MiniMax | Negamax con poda alfa-beta, iterative deepening, tabla de transposición, quiescence search, null move y extensión de jaque |
| MCTS | Monte Carlo Tree Search con evaluación por quiescence, priors PUCT, solver de mates e *implicit minimax backups* |
| Stockfish | Motor externo por UCI (hay que tenerlo instalado) |

Es el port a Rust de [Chess](https://github.com/raudel25/Chess) (Python + pygame).

### Evaluación

Todos los motores propios usan la misma evaluación estática (`src/eval.rs`):

- Tablas [PeSTO](https://www.chessprogramming.org/PeSTO%27s_Evaluation_Function) de medio juego y final, mezcladas según el material que queda.
- Estructura de peones: peones pasados (según su fila), doblados y aislados.
- Pareja de alfiles y torres en columnas abiertas o semiabiertas.

Contra la evaluación clásica anterior (material + una tabla por pieza) gana un 83 % de las partidas con el mismo motor: `cargo run --release --example eval_ab -- 32 0.5`.

## Uso

```sh
cargo run --release
```

- **Panel derecho:** jugadores de cada color, tiempo por jugada, nivel de Stockfish, nueva partida, deshacer, girar el tablero y pausa.
- **Lista de jugadas:** haz clic en una jugada para revisar esa posición.
- **Opciones (⚙):** tema del tablero, coordenadas, jugadas legales y barra de evaluación.
- **Atajos:** `←`/`→` navegar, `↑`/`↓` inicio/final, `F` girar, `Ctrl+Z` deshacer, `Ctrl+N` nueva partida.

Los motores piensan en otro hilo, así que la ventana nunca se congela. La configuración se guarda entre sesiones.

### Stockfish

Se busca en `STOCKFISH_PATH`, en el `PATH` y en las rutas habituales (`/opt/homebrew/bin`, `/usr/local/bin`, `/usr/games`). En macOS: `brew install stockfish`.

## Partidas sin interfaz

```sh
cargo run --release --bin match -- --white minimax --black mcts --games 10 --time 1 --threads 8
```

Opciones: `--games`, `--time` (segundos por jugada), `--max-plies`, `--random-plies` (jugadas aleatorias de apertura, compartidas por cada pareja de partidas), `--threads`, `--skill` (Stockfish 0–20) y los parámetros del MCTS (`--c-puct`, `--minimax-weight`, `--value-scale`, `--prior-temperature`).

## Tests

```sh
cargo test --release
```

Posiciones tácticas (mate en 1 con cada color, mate en 2 con sacrificio de dama, dama colgada, evitar el ahogado), límite de tiempo, simetría de la evaluación y detección de triple repetición.

## Créditos

Piezas: set de [Cburnett](https://commons.wikimedia.org/wiki/Category:SVG_chess_pieces) (Wikimedia Commons), con licencia GFDL / BSD / GPL. Reglas del ajedrez: [shakmaty](https://github.com/niklasf/shakmaty).
