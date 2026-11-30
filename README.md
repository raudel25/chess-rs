# chess-rs

Ajedrez en Rust con interfaz gráfica ([egui](https://github.com/emilk/egui)) y varios motores:

| Jugador | Descripción |
|---|---|
| Humano | Mueve con clic o arrastrando la pieza |
| Aleatorio | Jugada legal al azar |
| Voraz | Mejor evaluación a profundidad 1 |
| MiniMax | Negamax con poda alfa-beta, iterative deepening, tabla de transposición, quiescence search, null move y extensión de jaque. Aprovecha el nivel de búsqueda incompleto y no empieza uno que no le dé tiempo a aprovechar |
| MCTS | Monte Carlo Tree Search con evaluación por quiescence, priors PUCT, solver de mates e *implicit minimax backups* |
| Stockfish | Motor externo por UCI (hay que tenerlo instalado) |

Es el port a Rust de [Chess](https://github.com/raudel25/Chess) (Python + pygame). Los cambios de cada versión están en [CHANGELOG.md](CHANGELOG.md).

### Evaluación

Todos los motores propios usan la misma evaluación estática (`src/eval.rs`):

- Tablas [PeSTO](https://www.chessprogramming.org/PeSTO%27s_Evaluation_Function) de medio juego y final, mezcladas según el material que queda.
- Estructura de peones: peones pasados (según su fila), doblados y aislados.
- Pareja de alfiles y torres en columnas abiertas o semiabiertas.

Contra la evaluación clásica anterior (material + una tabla por pieza) gana un 83 % de las partidas con el mismo motor: `cargo run --release --example eval_ab -- 32 0.5`.

## Uso

Requiere Rust 1.87 o posterior.

```sh
cargo run --release
```

- **Preparación:** al abrir o al pulsar *Nueva* la partida queda en preparación: eliges jugadores, niveles y control de tiempo, y nadie mueve hasta pulsar **▶ Empezar**.
- **Niveles 1–10** para MiniMax, MCTS y Stockfish; el 10 es la fuerza completa. En el MiniMax cada nivel analiza ~1,7× más posiciones que el anterior y los niveles bajos cometen errores "humanos" (eligen entre jugadas casi tan buenas como la mejor). Medido en partidas del motor contra sí mismo, cada nivel le gana al anterior un 70–80 %.
- **Tiempo:** tiempo fijo por jugada para los motores, o **reloj** de partida con incremento (1+0, 3+2, 5+3, 10+5…) para los dos jugadores. Quien se queda sin tiempo pierde. Con reloj, el motor reparte su tiempo pero nunca piensa más que un máximo por jugada configurable (5 s por defecto).
- **Solo motores:** una *pausa entre jugadas* configurable (1 s por defecto) permite seguir la partida; esa pausa no cuenta en el reloj.
- **Pistas:** el botón 💡 (o `H`) dibuja una flecha con la mejor jugada. Opcionalmente, una flecha azul muestra la jugada que está pensando el motor (⚙ Opciones).
- **Partida (📄):** copiar la FEN de la posición, copiar o guardar la partida en PGN (en `~/Documents/chess-rs/`) y cargar una FEN o un PGN pegado.
- **Lista de jugadas:** haz clic en una jugada para revisar esa posición.
- **Opciones (⚙):** idioma (español o inglés), tema del tablero, coordenadas, jugadas legales, barra de evaluación y flecha del motor.
- **Idioma:** la interfaz está en español e inglés. La primera vez usa el idioma del sistema; si ya tenías una configuración guardada de una versión anterior, se mantiene en español.
- **Atajos:** `←`/`→` navegar, `↑`/`↓` inicio/final, `F` girar, `H` pista, `Ctrl+Z` deshacer, `Ctrl+N` nueva partida.

Los motores piensan en otro hilo, así que la ventana nunca se congela. La configuración se guarda entre sesiones.

### Menús

En macOS los menús (*Partida* y *Ver*) están en la barra de menús del sistema, con atajos: `⌘N` nueva partida, `⌘↩` empezar, `⌘Z` deshacer, `⌘P` pausar, `⌘S` guardar PGN, `⌘O` cargar, `⌘⇧C` copiar PGN y `⌘Q` salir. En Linux están dentro de la ventana (⚙ Opciones y 📄 Partida).

## Instalación

### macOS

```sh
./scripts/bundle-macos.sh            # crea target/release/bundle/Chess.app
./scripts/bundle-macos.sh --install  # y lo copia a ~/Applications
```

El `.app` incluye el icono, el nombre localizado y una firma ad-hoc: funciona en el Mac donde se compila. En otro Mac, macOS pedirá confirmación la primera vez, porque no está firmado con un certificado de desarrollador.

### Linux

```sh
./scripts/install-linux.sh              # binario, iconos y entrada en el menú de aplicaciones (~/.local)
./scripts/install-linux.sh --uninstall
```

`PREFIX` cambia el destino (por ejemplo, `PREFIX=/usr/local`). Para compilar hacen falta las bibliotecas de desarrollo de X11/Wayland que pide egui. En Debian/Ubuntu: `sudo apt install libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libgl1-mesa-dev`.

### Icono

El icono es `assets/icon.svg`. Si se modifica, los PNG se regeneran con `cargo run --release --example make_icon`.

### Stockfish

Se busca en `STOCKFISH_PATH`, en el `PATH` y en las rutas habituales (`/opt/homebrew/bin`, `/usr/local/bin`, `/usr/games`). En macOS: `brew install stockfish`.

## Partidas sin interfaz

```sh
cargo run --release --bin match -- --white minimax --black mcts --games 10 --time 1 --threads 8
```

Opciones: `--games`, `--time` (segundos por jugada), `--max-plies`, `--random-plies` (jugadas aleatorias de apertura, compartidas por cada pareja de partidas), `--threads`, `--white-level`/`--black-level` (1–10, para los motores `--white` y `--black`) y los parámetros del MCTS (`--c-puct`, `--minimax-weight`, `--value-scale`, `--prior-temperature`).

Por ejemplo, para comprobar la gradación de los niveles:

```sh
cargo run --release --bin match -- --white minimax --black minimax --white-level 3 --black-level 4 --games 16 --time 0.3 --threads 8 --random-plies 4
```

## Tests

```sh
cargo test --release
```

Posiciones tácticas (mate en 1 con cada color, mate en 2 con sacrificio de dama, dama colgada, evitar el ahogado), límite de tiempo, simetría y términos de la evaluación, niveles, reparto del tiempo con reloj, lectura y escritura de PGN/FEN y detección de triple repetición.

## Estructura

| Ruta | Contenido |
|---|---|
| `src/engine.rs` | Trait `Engine`, contexto de partida, puntuaciones y reparto del tiempo con reloj |
| `src/eval.rs` | Evaluación estática (PeSTO + estructura de peones) |
| `src/alphabeta.rs` | MiniMax y sus niveles |
| `src/mcts.rs` | Monte Carlo Tree Search y sus niveles |
| `src/players.rs`, `src/stockfish.rs` | Aleatorio, voraz y Stockfish por UCI |
| `src/game.rs`, `src/pgn.rs` | Estado de la partida, fin de partida y PGN/FEN |
| `src/ui/` | Interfaz: aplicación, tablero, traducciones (`i18n.rs`), menú nativo de macOS (`native_menu.rs`) e imágenes de las piezas |
| `assets/icon.svg`, `assets/icon/` | Icono de la aplicación y sus PNG |
| `packaging/`, `scripts/` | `Info.plist` y `.desktop`, y los scripts de empaquetado e instalación |
| `src/bin/match.rs` | Partidas sin interfaz |
| `examples/eval_ab.rs` | Comparación de la evaluación actual con la clásica |

## Créditos

Piezas e icono: set de [Cburnett](https://commons.wikimedia.org/wiki/Category:SVG_chess_pieces) (Wikimedia Commons), con licencia GFDL / BSD / GPL. Reglas del ajedrez: [shakmaty](https://github.com/niklasf/shakmaty).
