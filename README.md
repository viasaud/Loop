<p align="center">
  <img src="Docs/icon.png" width="112" alt="">
</p>

<h1 align="center">Velm</h1>

<p align="center">
  See what your Mac is doing, and why.<br>
  <sub>Native&ensp;·&ensp;Private&ensp;·&ensp;Under 50 MB</sub>
</p>

<br>

<p align="center">
  <img src="Docs/cpu.png" width="880" alt="Velm's CPU page">
</p>

<br>

**Apps, not processes.** Helpers fold into the app behind them. Filter with `cpu>10`, `mem>1GB` or `port:3000`.

**Every sensor.** Load per core, memory pressure, GPU, disk, network by app, battery health, temperatures and fans.

**A month of history.** One reading a minute. Point at any moment to see what was busy.

**Sleep, explained.** What is keeping the Mac awake now, and what woke it overnight.

**Battery, accounted for.** Each app's share of the charge since you unplugged.

**Nothing hidden.** Every login item, agent and daemon set to run, and who signed it.

**Built for developers.** Listening ports with the project behind each, and the coding agents at work.

<br>

<p align="center">
  <img src="Docs/apps.png" width="49%" alt="The Apps page">
  <img src="Docs/battery.png" width="49%" alt="The Battery page">
</p>

<br>

## Private by design

Velm makes no network connections. Nothing to install alongside it, no administrator prompts, and nothing you run ever leaves the Mac.

## Install

Apple silicon and macOS 26 or later. Build with [rustup](https://rustup.rs) and the Xcode Command Line Tools:

```sh
Scripts/build.sh
ditto --norsrc --noextattr --noacl build/Velm.app /Applications/Velm.app
```

<br>

<p align="center">
  <sub>
    Designed with <a href="https://vercel.com/geist/introduction">Geist</a>&ensp;·&ensp;Icons by <a href="https://hugeicons.com">Hugeicons</a>&ensp;·&ensp;Cleaning by <a href="https://github.com/tw93/Mole">Mole</a>, when installed<br>
    <a href="Docs/DETAILS.md">Velm in detail</a>&ensp;·&ensp;<a href="Docs/DECISIONS.md">Why it is built this way</a>
  </sub>
</p>
