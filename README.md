# Not Syncing

A roguelike where you are a process inside a kernel that is going down.

You are PID 4242. Get from the userland heap, down through the kernel, to the
network card, and transmit yourself off the box before the panic.

> Working title, from `Kernel panic - not syncing`.

## The three rules

1. **Your health is your threat.** Health is your resident memory (`RES`).
   When memory runs out, the OOM killer `K` arrives and kills whichever
   process on the floor holds the most. Being healthy makes you the target.
   Shed memory, or make sure something else is bigger.
2. **The map is evicted least-recently-used first.** Pressure rises every
   tick. Past 60% `kswapd` reclaims ground you have seen but are not looking
   at, oldest first, so the level dissolves behind you. Ground you have never
   seen is never taken.
3. **Turn order is the scheduler.** The process with the lowest virtual
   runtime acts next, weighted by `nice`.

The sidebar is `top`: every process in view with its memory and OOM score,
with `►` on the one the killer would pick. The log is `dmesg`.

## Status

Early, and playable. What exists today:

- A three-floor run in the terminal with a win and a death screen.
- Memory pressure, LRU map reclaim, and the OOM killer.
- Four syscalls, paid for in CPU quantum: `fork`, `kill`, `mmap`, `madvise`.
- Three kinds of hostile process, and free pages to pick up.
- Keyboard, mouse and tap input, with a narrow layout for phone-sized screens.

Still to come: the other seven regions, most of the bestiary, more syscalls
and items, replays, daily seeds, meta-progression, and the browser and
Android builds.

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
| `f` | `fork`: split off a child that fights beside you. It takes a quarter of your memory. |
| `x` | `kill`: damage a process you can see, at range |
| `m` | `mmap`: turn nearby void or wall into floor |
| `d` | `madvise`: give back a quarter of your memory to lower your OOM score |
| mouse click | Walk to a cell, hit an adjacent hostile, or pick a target |
| Tab | Next target while aiming; next panel on narrow screens |
| `?` | Help |
| `q` | Quit |

`kill` and `mmap` open a cursor: move it, then Enter to fire or Esc to
cancel. Pressing the key twice fires at the suggested target.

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
cargo run -p notsyncing-core --release --example balance 500      # bot win rate, beelining
cargo run -p notsyncing-core --release --example balance 500 60   # ...exploring 60% of each floor

# Print one frame as text without opening the UI:
cargo run -- --seed 1 --dump 80x24 --keys '{enter}hhjj'
```
