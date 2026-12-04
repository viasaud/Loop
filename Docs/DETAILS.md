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
- **Hardware pages** with live charts (1 minute to 1 hour): CPU (each core's load grouped by
  cluster, each core and cluster with its clock, from the chip's own 24 MHz counts
  while its page is open; the user and system split at any moment of the line),
  memory
  (its breakdown down to what is reserved at boot, what macOS will reclaim next, what
  compression saves, the app memory in swap and how fast pages go to and from the disk, every
  figure an exact kernel count named on hover), GPU (busy time from every app's GPU time; while its page
  is open, its clock and power, and only when they happen, heat and power limits and driver
  restarts), disk (throughput from the drives alone, disk images never counted twice; how long reads and writes take; the startup SSD's temperature, wear and lifetime writes from its own health log, read while the page is open, with rows for errors, heat and health warnings only when there are any; each drive's share when more than one is attached; where the startup disk's space has gone, and other volumes), network (the route to the internet and whether a VPN really carries it; each interface's traffic now and since it attached; the Wi-Fi radio's signal and its quality, signal to noise, rate, channel, standard and security, and when Bluetooth audio shares it; errors and drops while they happen; per-app traffic followed connection by connection, all read while the page is open), battery (while its page is open: the watts coming in from the adapter and how they split between the Mac and the battery, adding up to the milliwatt; the charge and a full charge in milliamp-hours against design; cycles of those rated; how far apart the cells have drifted; and the coldest and hottest the pack has been; each named on hover by the key it comes from), every temperature sensor, read on its own and shown by group to a tenth of a degree, every fan, and macOS's thermal pressure. A chart keeps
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
- **Energy.** Its own page: the energy each app used over the last seven days in watt-hours,
  summed exactly from the kernel's own per-process counters, with each app's share and the
  average draw; only the apps you run, as macOS keeps other users' processes' energy to itself.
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
  `apps`, `energy`, `cpu`, `memory`, `gpu`, `disk`, `network`, `battery`, `sensors`, `specs`, `developer`,
  `background`, `mole`, `settings`), `&filter=chrome` to filter Apps, or `&select=top` to select
  the busiest app.

## Not included

Fan control, a per-app volume mixer, Docker and Homebrew management, AI plan limits and costs, an
MCP server, localisation, and themes beyond Geist light and dark. Fan control needs administrator rights, which Velm
deliberately never asks for.

## Building

Requires an Apple silicon Mac running macOS 26 or later, [rustup](https://rustup.rs) (the first
build fetches the Rust that `rust-toolchain.toml` pins), and the Xcode Command Line Tools for
`codesign`.

```sh
Scripts/build.sh            # builds build/Velm.app (release)
open build/Velm.app
Scripts/check.sh            # what every change must pass
```

`Scripts/check.sh` is the definition of done: Clippy with warnings as errors, the tests, and
Velm's own rules that a compiler can't see (never opening Terminal, no network connections
outside Mole's installer, one version, no source file past 1,500 lines). A check that can't run
fails rather than passing.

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
  src/ui                 Drawing: geometry, Geist tokens, type, painter, widgets, charts.
  src/pages              One file per page; each draws itself from the store on every pass.
  src/bin/make-icon.rs   Redraws the app icon.
Resources                Info.plist, the typefaces, and the icons (AppIcon.icon is the source; the rest is drawn by make-icon).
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
two. On an M5 Pro MacBook, version 1.2.13 used about 0.3% of one core with only the menu bar item
on show, and 0.9% to 1.6% with the window open (the CPU page most, for its clock speeds), in
21 MB and about 40 MB. Version 1.4, on battery (readings every 5 seconds, the default there),
uses 0.2% in 18 MB with only the menu bar item, and 0.4% to 0.7% in 39 to 43 MB with the window
open. A window's footprint moves by 9 MB with whether it holds two pixel buffers or three when
measured, and a build run from `target/` reads default settings, not the installed app's, so
compare builds side by side in one run rather than against figures written down.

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

The alert log and the stretch on battery are saved in the format the Swift version of Velm wrote
(S3 in `DECISIONS.md`); a small adapter beside each type reads and writes that format unchanged.

## Where things are kept

History is kept in `~/Library/Application Support/Velm/history.velm`: a 16-byte header that says
how many readings each record holds, then fixed-size records, so a later version that tracks more
can still read an older file. Beside it, `apps.velm` keeps the busiest few apps of each minute in
the same way (a header, then fixed-size records found by binary search, read through a memory
map), with their names in `apps-names.txt`, for as long as the readings are kept. Settings are in
the `app.velm.monitor` defaults domain.

`apps-energy.txt` beside them is the week's energy for each app, as whole nanojoules: every
reading of the process list adds the change in the kernel's billed-energy counters to the app's
ten-minute chunk, a line each, and the Energy page adds the chunks up: the week's total and a
row for each app that used a milliwatt-hour or more. Chunks older than a week and a day are dropped; apps run by other users aren't counted.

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

The look is Vercel's [Geist](https://vercel.com/geist/introduction) design system, followed
strictly, in its light and dark themes (Settings → Theme: System, Light or Dark; System follows
macOS as it changes). All of it lives in `crates/velm/src/ui/theme.rs`, under Geist's own names,
with the values taken from vercel.com's stylesheets (the documentation names the tokens but does
not print them), in Display P3 as a Mac's display shows them:

- **Colour**: Geist's scales (gray, gray alpha, blue, red, amber, green, teal, purple, pink), each
  step used for the one job Geist gives it: 100–300 a component's background at rest, under the
  pointer and pressed; 400–600 its border; 700–800 a high-contrast fill; 900 secondary text and
  icons; 1000 primary. The page is background 100, the sidebar background 200, and the sidebar's
  gray runs on round the page as the window's frame: the page sits in a rounded panel (12-point
  radius, Geist's border) inset 4 to 24 points, as Settings chooses. Every colour holds
  its light and dark value and is resolved for the theme on show as it is drawn; the menu bar
  item is drawn for the menu bar's own shade.
- **Every colour has one meaning across the whole app** (`theme::role`, `subject`, `kind`), so a
  hue never means two things on one screen. Gray is the interface: text, borders, a meter's unlit
  ticks (gray alpha 400), anything idle, waiting or unknown, and a neutral note (an informational
  alert, space Mole can free, a switch that is on) in gray 1000. Each subject has a hue that all
  of its data is drawn in, so each page is in one hue: the CPU blue, the GPU purple, memory teal,
  the disk pink, and two of Velm's own: the network sky, power fuchsia. That hue is its chart's line and the wash
  under it, its meters' lit ticks, its page's big figure (drawn in the
  colour, with no dot; secondary gray while idle), the icon on its badge in an
  app's details, and its column in every app list. The sidebar's icons are gray; its one
  colour is the footer's state icon, a green check with no alerts, an amber or red warning sign
  while one is open. A page's headline sentence is drawn in its state's colour, with nothing before it; a state elsewhere is marked by an icon in its colour, never a dot (`widgets::state_mark`). The app icon is
  the spark in white on Geist's dark page; Settings offers it on ink and on white, each with the
  spark in the theme's ink or in blue, teal or pink. The one chosen is put on Velm.app itself, so Finder,
  Launchpad and the Dock keep it while Velm is closed (DECISIONS D13). A second line drawn over the first (reading, downloading)
  takes its 1000 step, nearly white in the dark theme and nearly black in the light, over a wash
  still in the hue; a breakdown's parts take its 700, 1000 and 500 steps, the three furthest apart
  (in the dark theme the hue, nearly white, then dark), then gray 600 for what can be handed back and gray 400 for what is free. Amber and red are states: past a threshold a reading's
  line, meter and dot turn amber, then red (red 800, Geist's gauge and error red); words in a
  state's colour take its 900 step. Green is the healthy state: no alerts, a listener only this
  Mac can reach, a job done, and the readings of the Mac's condition rather than its work (heat,
  fans, the charge), which are their state. A breakdown's rows, and readings of a condition, carry no
  mark before their names: each row's meter, lit in its part's colour or its state's, is its key. The menu bar item's gauges are drawn in the menu bar's own ink until a reading
  needs attention.
- **Type**: OpenMono for everything, as chosen in Settings under a preview of the style: the
  family (OpenMono, or OpenMono Kinky with eleven letters curved, tailed and looped), the width
  (five, Normal to Ultra-condensed), the weight (Thin to Black), the slant, code ligatures (off
  unless chosen, so a name shows "->" as typed) and OpenMono's four alternate letters. Every style is one of Geist's classes
  (`heading-*`, `label-*`, `copy-*`, `button-*`) with its size and line height; its weight moves
  with the chosen weight, a heavier class staying that much heavier, and Geist's negative letter
  spacing is left out, as it runs monospaced letters together. Each piece takes the class made for it: a page's name
  `heading-24`, the hero sentence `heading-32` and hero figure `heading-48`, supporting figures
  `heading-24` over a `label-14` name (Overview's tiles and each page's stats alike), table rows
  `label-14` with their secondary text the same size in gray, table heads, footnotes and nested
  rows `label-13`, axes and small marks `label-12`, sentences `copy-14` (the line under a page's
  headline included, the size of the line under a hardware page's figure). The headline sentence
  is Medium, not its class's Semibold: a long sentence of semibold monospace at 32 points shouts;
  figures stay Semibold. Every figure is tabular, as every glyph is one width. The menu bar item's
  stacked letters are the one thing smaller than the scale.
- **Components** are Geist's, built to its markup: the material surfaces (radius 6, 12 for a
  floating panel, a one-point border ring), buttons (secondary, 32 tall), the switch for two or
  three choices, the select for more, checkboxes for any number, secondary tabs for a chart's
  ranges, the toggle, the badge, the status dot, and the input around each search field. A share
  in a table, and a breakdown's whole, keep Velm's own tick meters, drawn in Geist's colours.
- **Menus and tooltips** in the window are Geist's, drawn by Velm (`app/overlay.rs`) in a canvas
  only as big as they are: a menu opens at the pointer, walks with the arrow keys and closes on a
  choice, Escape or a click elsewhere; a tooltip opens 150 ms after the pointer rests, with its
  stem. The menu bar item's menu, the app's menu bar and dialogs stay macOS's own.

Icons are [Hugeicons](https://hugeicons.com) from the free stroke-rounded set (MIT, © 2025
Hugeicons), kept in `crates/velm-core/src/hugeicons.rs` and keyed by the SF Symbol each replaces,
drawn at Geist's icon size (16 points, 14 beside small text) and 1.5-point line in Geist's icon
grays; Geist's own icon set is not published under a licence an open-source app can ship. OpenMono's
and OpenMono Kinky's 180 styles ship inside the app as WOFF2 under the SIL Open Font License (`Resources/Fonts`); each
style drawn is copied out once as TrueType into Velm's caches, which Core Text maps rather than
holds unpacked in memory.

Motion is small, and drawn only while something moves (DECISIONS D4): rows and buttons light and
let go, a toggle's thumb crosses, a switch's choice slides, a checkbox fills, and an app opens on
Apps in a card that grows with its details while the rows under it make room. The surface asks
the display for frames, at up to 60 a second, only while something is on its way, and an opening
costs about 70 ms of processor in all. Menus and tooltips fade in from the side they open from
and fade out. Live readings, page changes and anything done from the keyboard are never animated,
a press shows at once, and a chart's scale eases towards a new range rather than jumping.

## Reviewing the interface

A debug build can render every page and the menu bar item to PNG files:

```sh
cargo build && target/debug/velm --hidden --snapshot /tmp/velm-pages
```

It adds a second menu bar item while it runs, but reads the saved history without writing to it,
so an installed Velm's records are left alone.
