# Velm in detail

Velm is a system monitor for Mac, written in Rust on native AppKit. It lives in the menu bar and
opens into a full window.

## What it does

- **Apps, not processes.** Helpers are rolled up into the app responsible for them, and the table
  keeps your apps, background helpers and macOS's own processes in separate sections. Up and
  down arrows move through it, Return opens a row, and right-click offers the usual actions.
  Expand a row to see its processes. Filter with `chrome`, `cpu>10`, `mem>1GB`, `power>1`,
  `user:root`, `pid:123`, `port:3000` or `is:suspended`. A filter word Velm can't read is pointed
  out rather than ignored.
- **Whole-system figures without a helper.** macOS only shares detailed accounting for your own
  processes; Velm fills in CPU and memory for the rest from `ps`, so nothing needs installing or
  approving. For those processes memory is the resident size `ps` reports, which can differ a
  little from Activity Monitor's figure, and power and disk activity are shown as unknown.
- **Details.** An open row charts the app's CPU, GPU and memory over the last minute or two,
  with its power, disk and network figures and how long it has been running, and lists its
  processes. Quit, force quit, suspend and resume, always after asking; quitting what belongs to
  macOS or another user goes through macOS's own administrator prompt.
- **Hardware pages** with live charts (1 minute to 1 hour): per-core load by core type, memory
  breakdown and pressure, GPU, disk throughput and volumes, network with connection details and
  per-app traffic, battery health and power draw, every temperature sensor and fan. A chart keeps
  the highest reading in each stretch of time (the lowest, for battery charge), so a spike or a
  dip is never averaged away.
- **Developer page.** Listening TCP ports with the project behind each and whether other devices
  can reach it; running Claude Code, Codex, Gemini CLI and other agent sessions with the processor
  and memory each is using.
- **History.** One reading a minute, kept on disk for 30 days by default (up to a year). Every
  hardware page's range runs from the last minute to as far back as it is kept: over hours or
  days its line shows the saved minutes, the apps are ranked by what they used over the range,
  and pointing at any moment shows the apps that were busiest in that minute. Alerts are logged
  on the Overview and survive a relaunch.
- **Sleep and wake.** On the Battery page: every power assertion holding off system or display
  sleep right now, by type (`PreventUserIdleSystemSleep` and the like) and the name the process
  gave it, put down to the app behind it (an app that started `caffeinate` is named, not
  `caffeinate`); then the last day of sleeps and wakes, from macOS's own power log, each wake
  sorted by its logged cause (lid open, HID activity, `wifibt`, the process and task behind a
  scheduled wake such as `dasd: com.apple.Backup.Hourly`).
- **Since you unplugged.** On the Battery page: how much charge has gone since the adapter came
  off, and where it went: each app's share in percent of the battery, the display, chip and
  system, and sleep. Once plugged in again, the same for the last time on battery. If Velm
  wasn't running at the time, it works out when the Mac was unplugged from macOS's power log
  and its own saved readings.
- **Background.** Every login item, launch agent, daemon and background task, as System Settings
  knows them, plus any property list in the launch folders that it doesn't. Each says who made it
  (and warns when nobody signed it), whether it is on, and what it is using now.
- **Mole.** A window onto [Mole](https://github.com/tw93/Mole), the free open-source cleaner, if
  it's installed (and a button to install it if not). Preview what Clean, Optimize, Purge,
  Installer and Slim would do, uninstall apps after reviewing every file Mole would move to the
  Trash, and read what Mole has already cleaned. Installing and updating run Mole's own official
  installer inside Velm, only when asked; Velm itself makes no network connections.
- **Health and alerts.** A score and a one-line status, plus alerts for runaway apps, memory
  pressure, fast memory growth, heat and low storage. Notifications are optional.
- **Menu bar.** Choose the readings to show; click for a menu that opens Velm, cleans or optimizes the Mac with Mole, and pauses readings.
- **URL scheme.** `velm://open` shows the window. Add `?tab=cpu` to open a page (`overview`,
  `apps`, `cpu`, `memory`, `gpu`, `disk`, `network`, `battery`, `sensors`, `specs`, `developer`,
  `background`, `mole`, `settings`), `&filter=chrome` to filter Apps, or `&select=top` to select
  the busiest app.

## Not included

Fan control, a per-app volume mixer, Docker and Homebrew management, AI plan limits and costs, an
MCP server, themes, and localisation. Fan control needs administrator rights, which Velm
deliberately never asks for.

## Building

Requires an Apple silicon Mac running macOS 26 or later, Rust 1.88 or later (via
[rustup](https://rustup.rs)), and the Xcode Command Line Tools for `codesign`.

```sh
Scripts/build.sh            # builds build/Velm.app (release)
open build/Velm.app
Scripts/check.sh            # what every change must pass
```

`Scripts/check.sh` is the definition of done: Clippy with warnings as errors, the tests, and
Velm's own rules that a compiler can't see (no interface text ending in "…", never opening
Terminal, no network connections outside Mole's installer, one version, no source file past
1,500 lines). A check that can't run fails rather than passing.

The bundle is signed with the first Developer ID or Apple Development certificate in the keychain
(or the one named in `VELM_SIGN_IDENTITY`), so privacy grants such as Full Disk Access survive a
rebuild; without one it is signed ad hoc. Only one copy runs at a time: opening a second brings
the first forward. The version lives in one place, `[workspace.package]` in `Cargo.toml`.

The icon is checked in ready-made. `cargo run --bin make-icon` redraws it, and needs Xcode (for
`actool`) to compile it.

## Layout

```
crates/velm-core         Sampling, grouping, history, insights, filters, links. No UI.
                         Talks to the system through CoreFoundation, IOKit, libproc and sysctl directly.
crates/velm-core/tests   Unit tests for velm-core.
crates/velm              The app: store, window, menu bar item, pages, drawn with AppKit through objc2.
  src/ui                 Drawing: geometry, palette, type, painter, widgets, charts.
  src/pages              One file per page; each draws itself from the store on every pass.
  src/bin/make-icon.rs   Redraws the app icon.
Resources                Info.plist, the typeface and the icon (AppIcon.icon is the source; the rest is compiled).
Scripts                  build.sh, check.sh (the definition of done), perf.sh
Docs                     This page, DECISIONS.md (what Velm is built on, and why), PITFALLS.md
                         (mistakes already made), and the README's pictures.
AGENTS.md, CLAUDE.md     The brief coding agents read first; .claude/skills holds their workflows.
```

## How it stays light

Each of the window's surfaces is one view that paints, through Core Graphics, into an 8-bit
IOSurface of its own, which Core Animation shows without copying. There are two per surface, so a
frame is never seen half drawn, and the one off screen is marked purgeable. The page is only as
tall as its content, and a closed window is let go entirely, then rebuilt where it was.

Text sizes and attributes are cached between passes, nothing is built while a pass is only
measuring, and anything slow (the power log, a week of history, the background-item store) is
read on a thread of its own that hands its memory back when done. Sampling slows when nothing is
on show: temperatures, the process list and `ps` are read less often while only the menu bar item
is visible.

Sampling asks the system for no more than is shown. Only the Sensors page reads every sensor
at its own pace: everywhere else the chip's temperatures are enough (for the hottest reading, its
history and the heat alert), and the rest are read once a minute so the page has every row the
moment it opens. Network throughput reads each hardware link's own counters (a few microseconds) rather
than the list of every interface, and takes their full 64-bit values, which that list cuts to 32
bits for an app without privileges. The process list is shared between readings rather than
copied, another user's process is asked for its accounting once rather than every second (the
kernel refuses it every time), and the tables rebuilt each reading use a fast hash.

### Measuring

Three tools, so a change to Velm's speed is judged by numbers:

```sh
cargo run --release -p velm-core --example bench    # what each reading costs, one at a time
VELM_PERF=1 target/release/velm --tab apps          # startup's stages, then every 10 s each page's passes
cargo build --profile perf                           # a release build with symbols, for `sample` or Instruments
```

`bench` prints each reading's median time, its slowest, and the processor time it used, which
tells a reading that works from one that waits on the kernel or a sensor. `Scripts/perf.sh` runs
whole builds one at a time, with only the menu bar item and with the window open on a few pages,
and prints the processor share and memory of each; given an older build first, it compares the
two. On an M5 Pro MacBook, version 1.2.13 uses about 0.3% of one core with only the menu bar item
on show, and 0.9% to 1.6% with the window open (the CPU page most, for its clock speeds), in
21 MB and about 40 MB.

## How state changes

Everything the interface shows lives in one `Store` on the main thread; pages are drawn from it on
every pass and keep nothing of their own beyond view choices (`PageState`). Anything that moves
through stages goes through one of a few small types, each with its rules and a diagram in its
module comment, rather than loose flags:

- **`Fetch<T>`** (`crates/velm/src/fetch.rs`): a value read on a thread of its own (the power log,
  the background items, what keeps the Mac awake, Mole's install, apps and uninstall plans). It
  keeps the last answer while a fresher one is read, and a change Velm makes itself retires any
  read already under way, so a slow read can't undo it.
- **`Latch`** (`crates/velm-core/src/latch.rs`): how an alert is raised and let go. Each alert's
  behaviour is one `Rule` (how long it must last, how long until it lets go, whether the band
  between its two limits keeps counting), declared next to it in `insights.rs`.
- **The alert log**: each entry's `Status` is open, cleared at a moment, or cut short by Velm
  quitting (taken up again if still true just after the next launch).
- **`discharge::update`**: the stretch on battery, worked out afresh from the last one and each
  reading, so it survives a relaunch. Its `Stage` is on battery (perhaps with a gap still to check
  against the power log) or ended.
- **Mole's runs**: one `Option<Run>` at a time (what, the line Mole is on, how to stop it), driven by
  a `Job` that lists Mole's prompts and the answer to each.
- **The window**: one `Option<MainWindow>`, built when first shown and let go when closed. Whether
  it is on show, which sets how much Velm samples, is decided in one place, `App::window_changed`.
- **The sampling thread**: its `SamplerMode` is sampling, paused or stopping.
- **Requests to the Apps page** from links, menus and other pages (`AppsRequests`): show a row,
  focus the search, scroll the open row into view. Each is carried out once on the next pass.

The alert log and the stretch on battery are saved in the format the Swift version of Velm wrote;
a small adapter beside each type reads and writes that format unchanged.

## Where things are kept

History is kept in `~/Library/Application Support/Velm/history.velm`: a 16-byte header that says
how many readings each record holds, then fixed-size records, so a later version that tracks more
can still read an older file. Beside it, `apps.velm` keeps the busiest few apps of each minute in
the same way (a header, then fixed-size records found by binary search, read through a memory
map), with their names in `apps-names.txt`, for as long as the readings are kept. Settings are in
the `app.velm.monitor` defaults domain.

None of this needs a permission prompt or administrator rights: power assertions come from IOKit,
sleeps and wakes straight from macOS's power log store in `/var/log/powermanagement` (each
finished day read once and remembered in `power-log.json`; `pmset -g log`, which takes seconds of
processor time, only if the store can't be read), and background items from macOS's own
background-task store in `/private/var/db/com.apple.backgroundtaskmanagement` (the files
`sfltool dumpbtm` prints, which it asks a password for) plus the LaunchAgents and LaunchDaemons
folders. Reading the store takes Full Disk Access, switched on once in System Settings; without it
Velm keeps the last complete list and reads the folders. Turning an item off or on uses
`launchctl` (a system-wide daemon asks for your password) or, for a login item, System Events;
removing a launch item moves its property list to the Trash.

## Design

Opaque shades of black with hairline borders, seven text sizes, and colour only where it says
something. The palette is [Vesper](https://github.com/raunofreiberg/vesper)'s, with three roles,
all in `crates/velm/src/ui/theme.rs`: `Shade` for surfaces and text, `Series` for telling lines
apart within a chart, and `Status` for state. Series colours are handed to a chart's lines in a
fixed order; no reading owns one. Status keeps the warm colours to itself, plus green for all is
well, which is what an Overview reading's trend is drawn in.

Icons are [Hugeicons](https://hugeicons.com) from the free stroke-rounded set (MIT, © 2025
Hugeicons), kept in `crates/velm-core/src/hugeicons.rs` and keyed by the SF Symbol each replaces.
The typeface is [Victor Mono](https://rubjo.github.io/victor-mono/), shipped inside the app under
the SIL Open Font License (`Resources/Fonts`); the five weights from Light to Bold are the ones
drawn in. Settings → Typeface picks its zero (dotted, or `ss02`–`ss05`), the single-storey a
(`ss01`), the crossed 7 (`ss06`) and the straight 6 and 9 (`ss07`). Contextual alternates are on,
so `->` and `!=` draw as arrows and signs.

Motion is kept to a minimum: live readings, page changes and anything done from the keyboard are
never animated, and a chart's scale eases towards a new range rather than jumping.

## Reviewing the interface

A debug build can render every page and the menu bar item to PNG files:

```sh
cargo build && target/debug/velm --hidden --snapshot /tmp/velm-pages
```

It adds a second menu bar item while it runs, but reads the saved history without writing to it,
so an installed Velm's records are left alone.
