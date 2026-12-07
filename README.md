<p align="center">
  <img src="Docs/icon.png" width="96" alt="">
</p>

<h1 align="center">Loop</h1>

<p align="center">See what your Mac is doing, and why.</p>

<br>

A native system monitor for Apple silicon. It lives in the menu bar and opens into a window.

- **Apps, not processes.** Helpers fold into the app behind them.
- **Every sensor.** CPU, GPU, memory, disk, network, battery, temperatures and fans.
- **A month of history.** Point at any minute to see what was busy.
- **Sleep, explained.** What keeps the Mac awake, and what woke it.
- **Battery, accounted for.** Each app's share since you unplugged.
- **Nothing hidden.** Every login item, agent and daemon, and who signed it.
- **For developers.** Listening ports, their projects, and coding agents at work.

No network connections. No administrator prompts. Nothing leaves your Mac.

## Install

Requires Apple silicon and macOS 26. Build with [rustup](https://rustup.rs) and the Xcode Command Line Tools:

```sh
Scripts/build.sh
ditto --norsrc --noextattr --noacl build/Loop.app /Applications/Loop.app
```

<br>

<p align="center">
  <sub>Icons by <a href="https://hugeicons.com">Hugeicons</a>&ensp;·&ensp;Cleaning by <a href="https://github.com/tw93/Mole">Mole</a></sub>
</p>
