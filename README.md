# Not Syncing

A roguelike where you are a process inside a kernel that is going down.

You are PID 4242. Get from the userland heap, down through the kernel, to the
network card, and transmit yourself off the box before the panic.

> Working title, from `Kernel panic - not syncing`.

## Status

Early. What exists today:

- A playable three-floor run in the terminal: cave floors, field of view,
  three kinds of hostile process, free pages to pick up, a win and a death
  screen.
- Turn order from a CFS-style scheduler: lowest virtual runtime acts next,
  weighted by `nice`.
- A sidebar that is `top` and a message log that is `dmesg`.
- Keyboard, mouse and tap-to-walk input, and a narrow layout for
  phone-sized screens.

Still to come: memory pressure and the OOM killer, syscalls as abilities,
the remaining regions and enemies, replays, daily seeds, meta-progression,
and the browser and Android builds.

## Play

```sh
cargo run --release
cargo run --release -- --seed 0x2a   # a specific run
```

| Key | Action |
|---|---|
| `h j k l y u b n`, arrows, numpad | Move, or attack by walking into something |
| `.` or space | Wait |
| `>` or Enter | Take the exit while standing on `>` |
| mouse click | Walk to a cell, or hit an adjacent hostile |
| Tab | Switch the bottom panel (narrow screens) |
| `?` | Help |
| `q` | Quit |

Your memory (`RES` in the sidebar) is your health. Walk over `+` to map free
pages. Reach `>` on every floor.

## Layout

| Crate | What it is |
|---|---|
| `crates/core` | The simulation. Deterministic: no I/O, no floats, its own PRNG. Same seed and same inputs give the same game on every platform. |
| `crates/ui` | Screens, widgets and input handling, drawn into a ratatui buffer. Knows nothing about any particular terminal or device. |
| `crates/term` | The terminal binary (crossterm). |

## Development

```sh
cargo test                       # unit tests, fuzzing, map validity over 1,000 seeds
cargo clippy --all-targets
cargo run -p notsyncing-core --release --example balance 500   # bot win rate

# Print one frame as text without opening the UI:
cargo run -- --seed 1 --dump 80x24 --keys '{enter}hhjj'
```
