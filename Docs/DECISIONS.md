# Decisions

Choices that shape Velm, with their reasons, so a change can tell a rule from an accident. Each
can be revisited; change this page with the code when one is.

## Product

| # | Decision | Reason |
| --- | --- | --- |
| P1 | Velm makes no network connections. The one exception is Mole's own installer, run only when the person asks for it. | Nothing a person runs should leave the Mac. `Scripts/check.sh` fails on any line that could reach the network without a `// network:` note. |
| P2 | No administrator prompt unless the person clicked something labelled as needing one (removing a system-wide daemon, quitting another user's process). | A monitor that asks for a password on its own trains people to type it anywhere. |
| P3 | Velm never opens Terminal. Every action, Mole's included, runs as a child process with its output shown in Velm's window. | One place to see what happened; nothing left running in a window the person didn't open. |
| P4 | Apple silicon and macOS 26 or later only. | The sensors, power accounting and GPU time Velm reads are Apple silicon's; one platform is one set of code paths to get right. |
| P5 | Apps, not processes: helpers fold into the app responsible for them. | What a person can act on is the app. |

## Reading the Mac

| # | Decision | Reason |
| --- | --- | --- |
| R1 | Per-process figures come from `proc_pid_rusage`; other users' processes, which the kernel refuses, from `ps`, which is setuid root. | The only way to see every process without a privileged helper. A refused process is asked once, not every reading. |
| R2 | Read only what is on show, and as often as it is shown. The process list, `ps`, sensors and per-app traffic slow down or stop when their page or the window is closed. | Most of a reading's cost is asking the kernel; the cheapest question is the one not asked. |
| R3 | Outside the Sensors page only the chip's and battery's temperatures are read at the usual pace; the rest once a minute. | Everything else shows only the hottest chip reading. The once-a-minute pass keeps every row ready for when the page opens. |
| R4 | Network throughput comes from each hardware link's interface MIB entry, with each link's change summed apart. | A few microseconds against a quarter of a millisecond for the whole interface list, and full 64-bit counters: the list hands an unprivileged app only the low 32 bits. Summing per link means a link that appears or goes away is not a spike. |
| R5 | Per-app traffic comes from one-shot `nettop` runs, only while Apps or Network is open. | It is the only unprivileged source, and a one-shot run leaves no helper behind. |
| R6 | Sleeps and wakes are read from the power log store directly, each finished day once; `pmset -g log` only as a fallback. | `pmset` takes seconds of processor time for the same lines. |
| R7 | Background items are read from macOS's background-task store, which takes Full Disk Access, never through `sfltool`. | `sfltool dumpbtm` asks for an administrator password on every run (P2). |
| R8 | Tables rebuilt every reading (process numbers, paths, app ids) use FxHash. | SipHash's resistance to chosen keys bought nothing here, and hashing was a fifth of grouping processes. |
| R9 | A reading's process list is shared (`Arc`), not copied. | It is replaced every few seconds at most, while a reading is taken every second. |

## Drawing

| # | Decision | Reason |
| --- | --- | --- |
| D1 | Each surface paints itself through Core Graphics into 8-bit Display P3 IOSurfaces of its own, two per surface (a third while the window server still holds one), and spare ones are marked purgeable. | Left to AppKit, a view on a wide-colour display is drawn into half-float surfaces through Core Animation's GPU path: tens of megabytes a window. A frame painted into a buffer on screen is seen half drawn. |
| D2 | The page canvas is as tall as its content, and scrolling moves pixels already painted. | A short page costs fewer pixels; scrolling repaints nothing. |
| D3 | Pages are drawn from the store on every pass and keep only view choices; a measuring pass runs before each paint. | One source of truth. The measuring pass also places native fields and settles requests (reveal a row, hold the order under the pointer), so it is not merged into the paint. |
| D4 | No animation for live readings, page changes or anything done from the keyboard; a chart's scale eases. | Motion that carries no meaning costs frames and attention. |
| D5 | The window is let go entirely when closed, and rebuilt where it was. | A closed window should cost nothing. |
| D6 | The CPU page lists the cores in the kernel's CPU order, 0 up, each kind of core under its own head where its first core falls; on Apple silicon that puts the slower tier first. | It is the numbering Activity Monitor and every tool use, so a core named here is the same core named there; fastest-first made the numbers run 10 to 14, then 0 to 9. |
| D7 | The interface follows Vercel's Geist design system, in its light and dark themes, strictly: its colour scales by each step's job, its type classes, materials and components, under Geist's names in `ui/theme.rs`. A piece of the interface takes the Geist component made for it (a select past three choices, checkboxes for many), not the nearest look-alike; Velm's own tick meters stay for shares and breakdowns, in Geist's colours. | One documented system instead of a palette and sizes chosen case by case; the values come from vercel.com's stylesheets, so a question about a colour or size has an answer outside Velm. It replaced the Vesper palette and Victor Mono. Menus and tooltips in the window are Geist's, drawn by Velm over the window in a canvas only as big as each (the menu bar's menu and dialogs stay macOS's); icons stay Hugeicons, at Geist's size and line, because Geist's icons carry no licence an open-source app can ship. |
| D8 | Each colour has one job across the whole app: green, amber and red are states; blue is information (and Geist's accent on a control that is on); purple, pink and teal are a breakdown's kinds; all data, lines and meters included, is gray, turning amber and red only past a threshold. Each reading has one set of thresholds, shared by its page, the Overview and the menu bar item: a load past 60% and 90%, memory by its pressure (not how full it is), heat as the Sensors page's dot, the battery under 20% and 10%; rates have none. | A hue that means two things on one screen (purple once meant both a disk's reads and macOS's share of it) can't be read at a glance; keeping colour for meaning lets the one coloured thing on a page be the thing to look at. The menu bar once turned red at 85% and a battery amber at 40%, while the window said all was well. |
| D9 | On a chart with thresholds, the wash under the line takes the colour of the line above it, stretch by stretch. | The wash was once one piece in the colour of the newest reading, so it would not stripe where a line wavers about a threshold; the line and the ground under it disagreeing read as a mistake. A dip too narrow to hold its own edges is left in the colour around it. |

## State

| # | Decision | Reason |
| --- | --- | --- |
| S1 | Anything that moves through stages is one small type with its rules in its module comment: `Fetch<T>`, `Latch`, the alert log's `Status`, `discharge::Stage`, `SamplerMode`. | Loose flags let impossible combinations happen; a type makes them unrepresentable. |
| S2 | History is fixed-size records behind a header that says how many readings each holds; app history is read through a memory map. | A later version that tracks more still reads an older file, and a year of history is one block of memory. |
| S3 | The alert log and the stretch on battery are saved in the format the Swift version wrote. | Updating Velm never loses what it remembered. |

## Building and checking

| # | Decision | Reason |
| --- | --- | --- |
| B1 | `Scripts/check.sh` is the definition of done: Clippy with warnings as errors, the tests, and the rules above that a compiler can't see. A check that can't run fails. | A rule that isn't checked drifts. A check that quietly passes when it can't run is worse than none. |
| B2 | Speed is judged by numbers: `cargo run --release -p velm-core --example bench` for each reading, `VELM_PERF=1` for startup and each page's passes, `Scripts/perf.sh` for whole builds side by side, and the `perf` profile for `sample` and Instruments. | Every saving in the 1.2.6 work came from a profile, and one claimed saving was found to be a measuring mistake by measuring again. |
| B3 | Release builds use fat LTO, one codegen unit and abort on panic. | Smallest, fastest binary; a panic inside an Objective-C callback can't unwind anyway. |
| B4 | One version number, in the root `Cargo.toml`, bumped on every commit as `1.<big>.<small>`. | The bundle, the menu, Settings and the lock file all take it from there. |
| B5 | `clippy.toml` bans starting a program with `Command::new` (use `sys::run_tool`), an unnamed thread (use `sys::spawn` or `app::job`), and the network types; the few lines that need one carry an `#[allow]` with the reason. `rust-toolchain.toml` pins the Rust version. | One place to check every program Velm starts and every thread it makes; the no-network rule enforced by the compiler, not only a search; the same compiler on every Mac. |
