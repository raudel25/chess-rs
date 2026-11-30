# Changelog

Cambios notables del proyecto. Formato basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/).

## [Sin publicar]

### Añadido
- **Menú nativo de macOS** (Partida, Ver, Ventana) con atajos de teclado. En Linux los menús siguen dentro de la ventana.
- **Icono de la aplicación** (`assets/icon.svg`: caballo Cburnett sobre un tablero de madera) en la ventana, el Dock y el lanzador. El ejemplo `make_icon` genera los PNG.
- **Empaquetado:** `scripts/bundle-macos.sh` crea `Chess.app` (Info.plist, `.icns`, firma ad-hoc) y `scripts/install-linux.sh` instala el binario, los iconos y la entrada `.desktop`.
- El título de la ventana sigue el idioma.
- **Interfaz en inglés y español** (⚙ Opciones → Idioma). Por defecto, el idioma del sistema; una configuración guardada de una versión anterior se mantiene en español.
- Errores tipados `PgnError` y `StockfishError` en la biblioteca, para que la interfaz los traduzca.
- **Preparación de la partida:** al abrir o al pulsar *Nueva*, la partida espera en la posición inicial hasta pulsar **▶ Empezar**, para poder configurarlo todo antes de que mueva un motor.
- **Niveles 1–10** para MiniMax, MCTS y Stockfish:
  - **MiniMax:** presupuesto de nodos (~1,7× por nivel) y errores "humanos" en los niveles bajos. Cada nivel le gana al anterior un 70–80 % en partidas del motor contra sí mismo.
  - **MCTS:** límite de iteraciones y azar en la elección final.
  - **Stockfish:** el nivel se traduce a su *Skill Level*.
- **Reloj de partida** con incremento y presets (1+0, 3+2, 5+0, 5+3, 10+5, 15+10). Se pierde por tiempo salvo que el rival no pueda dar mate. Deshacer restaura los relojes.
- **Máximo del motor por jugada** con reloj, configurable (5 s por defecto).
- **Pausa entre jugadas** configurable cuando solo juegan motores, para poder seguir la partida. No cuenta en el reloj.
- **Pistas:** botón 💡 o tecla `H`, que muestra una flecha con la mejor jugada.
- **Flecha opcional** con la jugada que está pensando el motor.
- **PGN y FEN:** copiar la FEN, copiar o guardar el PGN (en `~/Documents/chess-rs/`) y cargar una FEN o un PGN pegado. Nuevo módulo `pgn` con tests.
- `CLAUDE.md` y este `CHANGELOG.md`.

### Cambiado
- Comentarios, documentación del código y mensajes internos en inglés.
- La biblioteca ya no contiene textos en español: `GameStatus` y `PlayerKind` se muestran en inglés con `Display` (para logs y la línea de comandos), y la interfaz los traduce.
- El binario `match`, los ejemplos y los mensajes de los tests están en inglés.
- El nivel de Stockfish usa el mismo selector 1–10 que los demás motores, en lugar de un deslizador propio de 0–20.
- `match`: `--white-level` y `--black-level` sustituyen a `--skill`.
- Los menús ⚙ Opciones y 📄 Partida ocupan su propia fila.

### Corregido
- Los niveles bajos del MiniMax podían quedarse pensando indefinidamente: el paso que puntúa cada jugada no tenía límite de nodos, tiempo ni profundidad. Además, si se interrumpía, elegía entre una lista parcial de jugadas.
- Con relojes largos el motor pensaba minutos por jugada (con 60 minutos, ~2 minutos).
- Los menús se dibujaban encima de la línea del jugador de arriba.
- La pausa antes de que mueva un motor contaba en su reloj.

## 2026-11-29

### Añadido
- Evaluación por fases con tablas PeSTO, estructura de peones (pasados, doblados, aislados), pareja de alfiles y torres en columnas abiertas. Gana un 83 % al MiniMax con la evaluación clásica y un 81 % al MCTS. El ejemplo `eval_ab` reproduce la comparación.
- Test de que los motores juegan en una posición que aparece por segunda vez.
- `cargo run` abre la interfaz por defecto.

### Cambiado
- MiniMax: si se acaba el tiempo a mitad de un nivel, aprovecha las jugadas ya analizadas que superen a la mejor anterior. Además, estima el coste del siguiente nivel y no lo empieza si no va a poder aprovecharlo.

### Notas
- Se probaron y descartaron dos mejoras del MCTS:
  - **Evaluación perezosa:** ~90× más iteraciones, pero jugaba peor.
  - **Paralelización por la raíz:** perdía contra un solo hilo.

  Los detalles están en `CLAUDE.md`.

## 2026-11-28

### Añadido
- Port a Rust del proyecto [Chess](https://github.com/raudel25/Chess) (Python + pygame).
- **Motores:**
  - Aleatorio y voraz.
  - MiniMax (negamax alfa-beta con iterative deepening, tabla de transposición, quiescence, null move y extensión de jaque).
  - MCTS (evaluación por quiescence, priors PUCT, solver de mates e implicit minimax backups).
  - Stockfish por UCI.
- **Interfaz en egui:**
  - Panel de jugadores y tiempo.
  - Tablero con clic o arrastre, jugadas legales, coronación, enroque y animaciones.
  - Barra de evaluación, piezas capturadas y lista de jugadas navegable.
  - Motores en otro hilo y configuración persistente.
- Binario `match` para partidas sin interfaz y tests tácticos.
