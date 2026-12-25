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
   bigger. Every process is drawn as an orb the size of its memory, so you
   can see who that is. The killer is slow and nothing stops it, walls
   included: outpace it to the exit, or stop being the biggest.
2. **The map is evicted least-recently-used first.** Pressure rises every
   tick, and faster the longer you stay on a floor. Past 60%, `kswapd`
   reclaims ground you have seen but are not looking at, oldest first, and
   the level dissolves behind you until it has freed all it can. Ground you
   have never seen is never taken, and `mmap` bridges what was.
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
- **Sound, all of it synthesised**: there is not one sound file. A
  soundtrack that is made up as it plays, in a different key, scale and pace
  for each region, with memory pressure as its conductor: the tempo rises,
  the filter opens and the drums come in as memory runs out, and a heartbeat
  sits on top when the OOM killer is after you. Forty-six effects, placed
  left and right by where on the map they happened, in a little reverb.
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
| `s` | Explore: walk to what you have not seen, pick up what is lying about, and stop when something needs a decision |
| Shift with a move letter | Run that way until something is in the way |
| `.` or space | Wait |
| `>` or Enter | Take the exit while standing on it |
| the letter beside each syscall | Make that call. Ones that need a target open a cursor: aim, then Enter |
| `3` `4` `5` | Use a file descriptor |
| `c` | Status sheet |
| Tab | Next target while aiming; next panel on narrow screens |
| `?` | Help |
| Esc | Stop walking; otherwise the pause menu: keys, status, settings, abandon the run, quit |
| `q` | Abandon the run |

The mouse works everywhere: click a cell to walk there, click something next
to you to hit it, click a syscall to call it, click a target to fire. The
button on the map explores, and becomes the way down when you stand on the
exit.

How long a floor is safe to stay on is the game's clock. Explore it all and
you find more man pages, items and memory, and you will usually meet the OOM
killer; head straight for the exit and you rarely will, and arrive poorer.
The status line counts down to it once it is close.

Sound level and music are in the settings and in the pause menu. The window
and the Android app have sound; the terminal build is silent.

Useful options: `--seed 0x2a` for a particular run, `--replay FILE` to watch
a recording (the last run is always saved as `last.replay`), `--data-dir` and
`--no-save` to control where progress is kept, `--print-data-dir` to see
where that is, and `--mute` to open no sound device at all.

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
back. Tap to walk, tap things to hit or use them, tap the button on the map
to explore; the back gesture opens the pause menu during a run and steps out
a level at a time elsewhere.

## How it is put together

| Crate | What it is |
|---|---|
| `crates/core` | The simulation. Deterministic: no I/O, no floating point, its own PRNG. The same seed, class and actions give the same game on every platform, which is what replays and daily seeds rest on. Also holds the built-in bot. |
| `crates/ui` | The application: screens, input handling, the run lifecycle, profile, tips and replays, plus the terminal view. It hands both views the same plain data to draw. |
| `crates/render` | The graphical view. Draws a frame to a pixel image with an anti-aliased vector rasteriser. Needs no GPU and no display, so it can be tested and screenshotted anywhere. |
| `crates/audio` | The sound. A synthesiser, a generative soundtrack and a mixer that fill buffers of samples on demand. Needs no sound device, so it is tested by looking at the numbers. |
| `crates/desktop` | `notsyncing`: a native window around the renderer. |
| `crates/term` | `notsyncing-term`: the terminal frontend. |
| `crates/android` | The JNI layer for the Android app in `android/`. |

Input is abstract (`Move`, `Sys(fork)`, `MapCell`, `Confirm`...), so each
frontend only translates its own keys, clicks or touches.

## Development

```sh
cargo test                  # about 290 tests
cargo clippy --all-targets

# Bot win rates and causes of death, per class:
cargo run -p notsyncing-core --release --example balance 300 40
# How long each floor takes and how often the OOM killer is called:
cargo run -p notsyncing-core --release --example pressure 200 40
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
# A minute of the sound as a WAV file, to listen to without playing:
cargo run -p notsyncing-audio --release --example preview preview.wav
```

The tests include map validity over hundreds of seeds per region, random-play
fuzzing with invariants checked after every step, a test for each enemy,
syscall, item, perk and class, and `crates/core/tests/golden.rs`, which pins
whole recorded games so that an unintended change to the rules cannot slip
by. After an intended one, regenerate that table as its header says.

Windows builds cross-compile from Linux with
`cargo build --release --target x86_64-pc-windows-gnu`.

## Releases

A version tag such as `v0.2.0`, once it reaches GitHub, builds and publishes
everything. `.github/workflows/release.yml` runs the whole test suite, builds
the game for Linux (x86_64 and arm64), Windows (x86_64), macOS (one universal
build for Apple silicon and Intel, as an app bundle) and Android (one APK for
arm64-v8a, armeabi-v7a and x86_64), and attaches them to a GitHub release
with generated notes and a `SHA256SUMS.txt`.

The same workflow can be started by hand from the Actions tab, on the default
branch, with no tag at all: type a version and it creates the tag itself, on
the commit the run started from. A version with a suffix, such as
`0.2.0-rc.1`, becomes a pre-release.

The tag is the version. `scripts/set-version.sh` stamps it into the
workspace's `Cargo.toml`, which is the one place a version is written: every
crate inherits it, `--version` reports it, and the Android build derives its
`versionName` and `versionCode` from it. Nothing needs editing or committing
before a release.

Android releases are signed if the repository has the secrets below, and are
a debug build signed with a throwaway key if it does not. With a throwaway
key each release has to be uninstalled before the next will install, so it is
worth setting them once:

```sh
keytool -genkeypair -keystore release.jks -alias notsyncing \
        -keyalg RSA -keysize 4096 -validity 10000
base64 -w0 release.jks | gh secret set ANDROID_KEYSTORE_BASE64
gh secret set ANDROID_KEYSTORE_PASSWORD
gh secret set ANDROID_KEY_ALIAS --body notsyncing
gh secret set ANDROID_KEY_PASSWORD    # only if it differs from the keystore's
```

Keep `release.jks` somewhere safe and out of the repository: an app can only
be updated by a build signed with the same key. The pipeline builds the APK
unsigned in one job and signs it in another, so the key is never in the same
job as the compiler, the dependencies' build scripts or Gradle's plugins. The
signing job prints the certificate's fingerprint in its summary; it should be
the same for every release. Signing settings that are only half there stop
the release, and no keystore at all is said in the release notes.

The workflows pin every action to an exact commit, the release builds use no
cache from earlier runs, and `rust-toolchain.toml` pins the compiler, so a
release is built by the same tools every time until one of those is changed
on purpose.

The signing job runs in a GitHub environment named `release`. The secrets
work at repository level, but there any workflow on any branch can read
them. To close that, create the `release` environment in the repository's
settings, restrict it to `main` and `v*` tags, and set the four secrets on it
instead (the same commands with `--env release`). A tag ruleset that limits
who can create `v*` tags is worth adding alongside.

The macOS build is not notarised, so macOS will not open it the first time.
Either allow it under System Settings, Privacy & Security, Open Anyway, or
clear the quarantine flag on the whole extracted folder with
`xattr -dr com.apple.quarantine notsyncing-*-macos-universal`.

`.github/workflows/ci.yml` runs on every push to `main` and every pull
request: format, lint, the tests on Linux, Windows and macOS, and an Android
build.

## Credits

The bundled font is Noto Sans Mono, © Google, under the SIL Open Font
License 1.1 (`crates/render/assets/OFL.txt`).

"Not Syncing" is a working title, from `Kernel panic - not syncing`.
