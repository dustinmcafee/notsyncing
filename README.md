# Not Syncing

A roguelike where you are a process inside a kernel that is going down.

You are PID 4242. Get from the userland heap, down through the kernel, to the
network card, and transmit yourself off the box before the panic.

![The title screen](docs/title.png)
![A run in progress](docs/play.png)

## The three rules

1. **Your health is your threat.** Health is your resident memory, and so
   is your strength: the more you hold, the harder you hit. When the
   machine runs out, the OOM killer arrives and kills whichever process on
   the floor holds the most. Being healthy makes you the target. Shed
   memory and you are safer and weaker; or make sure something else is
   bigger. Every process is drawn as
   an orb the size of its memory, so you can see who that is.
2. **The map is evicted least-recently-used first.** Pressure rises every
   tick. Past 60%, `kswapd` reclaims ground you have seen but are not
   looking at, oldest first, and the level dissolves behind you. Ground you
   have never seen is never taken.
3. **Turn order is the scheduler.** The process with the lowest virtual
   runtime acts next, weighted by `nice`.

## What is in it

- **Eight regions**, each generated differently and each with its own rule:
  the heap, the stack, shared libraries with jump slots, the page cache, the
  syscall gate, the slab allocator, interrupt context (where you may not
  wait) and the NIC ring buffer.
- **Sixteen kinds of process** to deal with, among them leaks that grow
  until the OOM killer takes them, fork bombs, deadlocks that hold you in
  place, daemons whose supervisor restarts them, zombies that cannot be
  hurt, and two bosses: the Scheduler and the Watchdog.
- **Twelve syscalls**, learned from man pages and paid for in CPU quantum:
  `fork`, `kill`, `mmap`, `madvise`, `nice`, `mlock`, `pipe`, `sigaction`,
  `ptrace`, `dup2`, `exec` and `wait`.
- **File descriptors**: three slots for one-use items such as `/dev/null`,
  a swapfile and a core dump. **Shared objects** are perks for the run.
- **Six classes**, unlocked by play: `sh`, `sshd`, `crond`, `python3`,
  `cargo` and `kworker`.
- A codex, run history, a daily seed, replays of every run, four colour
  themes, and hints the first time each situation comes up.

## Run it

```sh
cargo run --release                    # the game, in its own window
cargo run --release -- --fullscreen
cargo run --release -p notsyncing-term # the same game in a terminal
```

There are two executables. `notsyncing` opens a window and draws the game
with vector graphics. `notsyncing-term` runs in a terminal as a character
grid. They share everything except how they draw, including the save file.

| Key | Action |
|---|---|
| `h j k l y u b n`, arrows, Home/End/PgUp/PgDn | Move, or attack by walking into something |
| `.` or space | Wait |
| `>` or Enter | Take the exit while standing on it |
| the letter beside each syscall | Make that call. Ones that need a target open a cursor: aim, then Enter |
| `3` `4` `5` | Use a file descriptor |
| `c` | Status sheet |
| Tab | Next target while aiming; next panel on narrow screens |
| `?` | Help |
| `q` | Quit |

The mouse works everywhere: click a cell to walk there, click something next
to you to hit it, click a syscall to call it, click a target to fire.

Useful options: `--seed 0x2a` for a particular run, `--replay FILE` to watch
a recording (the last run is always saved as `last.replay`), `--data-dir` and
`--no-save` to control where progress is kept, and `--print-data-dir` to see
where that is.

## Android

![On a phone](docs/android.png)

```sh
cargo install cargo-ndk
cd android && ./gradlew assembleDebug
# android/app/build/outputs/apk/debug/app-debug.apk
```

Gradle runs `android/build-native.sh`, which cross-compiles the Rust library
for arm64-v8a, armeabi-v7a and x86_64. It needs an Android NDK; set
`ANDROID_NDK_HOME`, or the newest one under the SDK is used. The app is one
activity that shows the frames the Rust renderer draws and passes touches
back. Tap to walk, tap things to hit or use them; the back gesture steps
out a level at a time.

## How it is put together

| Crate | What it is |
|---|---|
| `crates/core` | The simulation. Deterministic: no I/O, no floating point, its own PRNG. The same seed, class and actions give the same game on every platform, which is what replays and daily seeds rest on. Also holds the built-in bot. |
| `crates/ui` | The application: screens, input handling, the run lifecycle, profile, tips and replays, plus the terminal view. It hands both views the same plain data to draw. |
| `crates/render` | The graphical view. Draws a frame to a pixel image with an anti-aliased vector rasteriser. Needs no GPU and no display, so it can be tested and screenshotted anywhere. |
| `crates/desktop` | `notsyncing`: a native window around the renderer. |
| `crates/term` | `notsyncing-term`: the terminal frontend. |
| `crates/android` | The JNI layer for the Android app in `android/`. |

Input is abstract (`Move`, `Sys(fork)`, `MapCell`, `Confirm`...), so each
frontend only translates its own keys, clicks or touches.

## Development

```sh
cargo test                  # about 230 tests
cargo clippy --all-targets

# Bot win rates and causes of death, per class:
cargo run -p notsyncing-core --release --example balance 300 40
# One bot run, narrated turn by turn:
cargo run -p notsyncing-core --release --example trace 7 sh
# Every region's floor, printed:
cargo run -p notsyncing-core --example maps 4

# A frame as a PNG, with no window:
cargo run --release -- --seed 3 --screenshot frame.png --keys '{enter}f'
# A frame of the terminal version, as text:
cargo run -p notsyncing-term -- --seed 1 --dump 80x24 --keys '{enter}'
# Frame times:
cargo run -p notsyncing-render --release --example bench
```

The tests include map validity over hundreds of seeds per region, random-play
fuzzing with invariants checked after every step, a test for each enemy,
syscall, item, perk and class, and `crates/core/tests/golden.rs`, which pins
whole recorded games so that an unintended change to the rules cannot slip
by. After an intended one, regenerate that table as its header says.

Windows builds cross-compile from Linux with
`cargo build --release --target x86_64-pc-windows-gnu`. The release workflow
builds Linux, Windows and macOS executables and the APK when a `v*` tag is
pushed.

## Credits

The bundled font is Noto Sans Mono, © Google, under the SIL Open Font
License 1.1 (`crates/render/assets/OFL.txt`).

"Not Syncing" is a working title, from `Kernel panic - not syncing`.
