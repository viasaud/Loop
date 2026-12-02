# Velm

A system monitor for Apple silicon Macs, in Rust on native AppKit: a menu bar item that opens
into a window. Free and open source; it has to stay far lighter and deeper than the paid monitors.

Read before changing anything: [`Docs/PITFALLS.md`](Docs/PITFALLS.md) (mistakes already made),
[`Docs/DECISIONS.md`](Docs/DECISIONS.md) (why things are as they are), and
[`Docs/DETAILS.md`](Docs/DETAILS.md) (what Velm does and how it stays light).

## Where things live

| Path | What |
| --- | --- |
| `crates/velm-core` | Every reading of the Mac, grouping, history, alerts, filters. No UI. Talks to CoreFoundation, IOKit, libproc and sysctl directly. |
| `crates/velm-core/tests` | Its tests; `examples/bench.rs` times each reading. |
| `crates/velm/src/store.rs` | The one `Store` on the main thread, and the sampling thread. |
| `crates/velm/src/app.rs` | The delegate, window, menu bar item, and the plumbing to the views. |
| `crates/velm/src/pages` | One file per page; each draws itself from the store on every pass. |
| `crates/velm/src/ui` | Painter, widgets, charts, theme (the Vesper palette), the IOSurface canvas. |
| `Scripts` | `build.sh` (the app bundle), `check.sh` (the gate), `perf.sh` (whole-build costs). |

## Done means

- `Scripts/check.sh` passes: Clippy with warnings as errors, the tests, and the rules below that
  a compiler can't see. A check that can't run is a failure, never a pass.
- A change a person would see is looked at, not assumed: a debug build renders pages to PNG with
  `target/debug/velm --hidden --snapshot <folder> [--only cpu,apps] [--wait 10]`. A page shows
  the readings taken for it only after a reading has come in, so open it at launch with `--tab`
  when what it shows depends on the page (clock speeds, every sensor).
- Every commit bumps `version` under `[workspace.package]` in the root `Cargo.toml`, the only
  place it lives: `1.<big>.<small>`, a feature or page bumps the middle number, anything else the
  last. Never 2.x unless told.
- A mistake worth not repeating goes into `Docs/PITFALLS.md` in the same change as its fix; a
  choice others might undo goes into `Docs/DECISIONS.md`.

## Speed is measured, not guessed

Profile before changing, and measure again after; say what the numbers were. Claims in comments
and commit messages must be the measured ones.

```sh
cargo run --release -p velm-core --example bench   # each reading: time, slowest, processor time
VELM_PERF=1 target/release/velm --tab apps         # startup stages, then each page's passes every 10 s
cargo build --profile perf                          # release with symbols, for `sample <pid>`
Scripts/perf.sh <older build> target/release/velm   # processor share and memory, side by side
```

Time spent waiting on the kernel or a sensor is not processor time: `bench` prints both.

## Rules for Velm itself

- **No network.** Velm makes no connections; the one exception is Mole's own installer, run when
  the person asks. A line that could reach the network needs a `// network: <why>` note.
- **No administrator prompt unasked.** Only behind a control labelled as needing one. Background
  items come from the background-task store (Full Disk Access), never `sfltool`.
- **Never open Terminal.** Every action, Mole's included, runs as a child process with its outcome
  shown in Velm's window. A command that wants input is answered in-app or given its
  non-interactive flag.
- **No interface text ends in "…"**: buttons, menus, tooltips, loading text.
- **Read only what is on show.** A new reading slows down or stops when its page or the window is
  closed; ask the kernel as little as the page needs.
- **Explicit states.** Anything that moves through stages is one small type with its rules in its
  module comment (`Fetch<T>`, `Latch`, `Status`, `SamplerMode`), not a set of loose flags. Touched
  code with flags standing in for a state is converted in the same change.
- **Colours** come from the Vesper palette in `crates/velm/src/ui/theme.rs` (peach `#FFC799`,
  mint `#99FFE4`, coral `#FF8080`, greys). Show options rendered before choosing a new one.
- **The app icon** is monochrome and flat (white on ink) with only a light Liquid Glass edge;
  explore the mark's shape, never glows or gradients, and never edit the icon files until told.

## Rules for working on this Mac

- **Never load the Mac to test.** No CPU burners, no many copies at once. Test high-load states by
  reasoning, unit tests on threshold functions, or a debug-only fake value. Run snapshot and perf
  launches one at a time.
- **Stop only what you started, by its PID** (`kill $pid`). Never `pkill` or `killall` by name or
  pattern.
- A build run from `target/` (no bundle) reads Velm's history but never writes it, so an installed
  copy is left alone; it does add a second menu bar item while it runs.
- Ask before replacing `/Applications/Velm.app`, pushing, or anything else hard to undo.
