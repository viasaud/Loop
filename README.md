# Basalt

A system monitor for Mac, built in Swift and SwiftUI. It lives in the menu bar and opens into a
full window: apps (not raw processes), CPU, memory, GPU, disk, network, battery, temperatures and
fans, listening ports, coding-agent sessions, and history.

Nothing about what you run leaves the Mac. Basalt makes no network connections.

![The Overview page](Docs/overview.png)

## Build and run

Requires an Apple silicon Mac running macOS 26 or later, and the Swift 6.2 toolchain (Xcode 26 or
the Command Line Tools).

```sh
Scripts/build.sh            # builds build/Basalt.app (release)
open build/Basalt.app
swift test
```

The app is ad-hoc signed. To keep it, drag `build/Basalt.app` to `/Applications`. Only one copy
runs at a time: opening a second brings the first forward.

The icon is checked in ready-made. `swift Scripts/make-icon.swift` redraws it, and needs Xcode
(for `actool`) to compile it.

## What it does

- **Apps, not processes.** Helpers are rolled up into the app responsible for them, and the table
  keeps your apps, background helpers and macOS's own processes in separate sections. It is a
  native outline view: arrow keys, type-to-select, right-click and VoiceOver work as in any Mac
  table. Expand a row to see its processes. Filter with `chrome`, `cpu>10`, `mem>1GB`, `power>1`,
  `user:root`, `pid:123`, `port:3000`, `is:suspended`, or a `/regex/`. A filter word Basalt can't
  read is pointed out rather than ignored.
- **Whole-system figures without a helper.** macOS only shares detailed accounting for your own
  processes; Basalt fills in CPU and memory for the rest from `ps`, so nothing needs installing or
  approving. For those processes memory is the resident size `ps` reports, which can differ a
  little from Activity Monitor's figure, and power and disk activity are shown as unknown.
- **Details.** For a process: signature, team, sandbox and hardened-runtime state, arguments,
  working directory, open files, listening ports, CPU time, peak memory, disk totals. Quit, force
  quit, suspend and resume, always after asking, and only offered where macOS will allow it.
- **Hardware pages** with live charts (1 minute to 1 hour): per-core load by core type, memory
  breakdown and pressure, GPU, disk throughput and volumes, network with connection details and
  per-app traffic, battery health and power draw, every temperature sensor and fan. A chart keeps
  the highest reading in each stretch of time (the lowest, for battery charge), so a spike or a
  dip is never averaged away.
- **Developer page.** Listening TCP ports with the project behind each and whether other devices
  can reach it; running Claude Code, Codex, Gemini CLI and other agent sessions with the processor
  and memory each is using.
- **History.** One reading a minute, kept on disk for 30 days by default (up to a year), shown as
  one timeline: point at any moment to read every figure as it was then. Alerts are logged
  alongside and survive a relaunch.
- **Health and alerts.** A score and a one-line status, plus alerts for runaway apps, memory
  pressure, fast memory growth, heat and low storage. Notifications are optional.
- **Menu bar.** Choose the readings to show; click for a panel with the essentials.
- **Command line.** The same readings in a terminal, as text or JSON:

  ```sh
  build/Basalt.app/Contents/MacOS/Basalt status|top|ports|sensors|agents [--json]
  build/Basalt.app/Contents/MacOS/Basalt help
  ```

  To call it `basalt`, link it into your `PATH`:
  `ln -s /Applications/Basalt.app/Contents/MacOS/Basalt /usr/local/bin/basalt`.
  A command it doesn't know is an error (exit status 64), never a reason to open the app.
- **URL scheme.** `basalt://open` shows the window. Add `?tab=cpu` to open a page (`overview`,
  `apps`, `cpu`, `memory`, `gpu`, `disk`, `network`, `battery`, `sensors`, `developer`, `history`,
  `settings`), `&filter=chrome` to filter Apps, or `&select=top` to select the busiest app.
  `basalt://popover` toggles the menu bar panel.

## Not included

Fan control, a per-app volume mixer, Docker and Homebrew management, AI plan limits and costs, an
MCP server, themes, and localisation. Fan control and per-app GPU time need administrator rights,
which Basalt deliberately never asks for.

## Layout

```
Sources/BasaltCore   Sampling, grouping, history, insights, filters, command line. No UI.
Sources/Basalt       The app: store, window, menu bar item, views.
Tests               Unit tests for BasaltCore.
Resources           Info.plist and the icon (AppIcon.icon is the source; the rest is compiled).
Scripts             build.sh, make-icon.swift
Docs                The screenshot this page uses.
```

History is kept in `~/Library/Application Support/Basalt/history.basalt`: a 16-byte header that
says how many readings each record holds, then fixed-size records, so a later version that tracks
more can still read an older file. Settings are in the `app.basalt.monitor` defaults domain.

## Design

Opaque shades of black with hairline borders, six text sizes, and one hue per reading; colour is
reserved for data. Motion follows Emil Kowalski's guidance and is documented on `Motion` in
`Sources/Basalt/Theme.swift`: nothing over 300 ms, ease-out for anything entering, a no-bounce
spring for highlights that travel, 97% press feedback on controls, overlays that grow from the
control that opened them, transforms and opacity only, tooltips that wait once and then show
instantly, and no animation for live readings, page changes beyond a 120 ms fade, or anything
done from the keyboard. Reduce Motion drops movement and keeps fades.

## Reviewing the interface

A debug build can render every page, the menu bar panel and the menu bar item to PNG files:

```sh
swift build && .build/debug/Basalt --hidden --snapshot /tmp/basalt-pages
```

It adds a second menu bar item while it runs, but reads the saved history without writing to it,
so an installed Basalt's records are left alone.
