# Pitfalls

Mistakes already made in this repository, each with the rule that prevents it. Add one in the
same change whenever a mistake is worth not repeating.

## Reading the Mac

**Network totals lost a reading every 4 GB.** The routing table's interface list
(`NET_RT_IFLIST2`) hands a process without privileges only the low 32 bits of each byte counter,
so the total wrapped and the "counter went backwards" guard dropped that reading. Read each link's
interface MIB entry (`net.link.generic.ifdata.<index>.general`, 64-bit), and sum each link's change
apart so a link that appears doesn't add its whole history as one spike.

**A benchmark measured a cost the app never pays.** Advancing a fake clock by 100 s a run kept
reloading the sensor list, so power stages that never answer were asked every time and a sensor
reading looked 80 ms long instead of 40. Advance fake time at the pace the app samples, and check a
surprising number against the app before acting on it.

**The GPU's energy channel was given up as broken.** A GPU at rest is powered off and honestly
counts 0 joules, so "five empty readings" is a dead channel only for the CPU, which always draws
something. Before treating a zero as "can't read", ask whether the part could truly be idle.

**IOReport's cost is per provider, not per channel.** Subscribing to fewer channels of the CPU's
states saved nothing; leaving the provider out did. Measure at the app's own spacing (a second
apart): a tight loop gave different figures.

## Memory and threads

**The whole history was copied every minute.** The store kept its own `Arc` of the saved minutes,
so the sampling thread's `Arc::make_mut` append always found it shared and cloned all of it (38 MB
a minute at a year of history). Don't hold a long-lived clone of an `Arc` another thread appends
to with `make_mut`; ask for it when needed.

## Drawing and snapshots

**A chart kept two whole drawing styles nobody used.** `TimeChart` had a `mirrored` switch no
page had turned on since the first Rust version, and a non-`bare` style that `lead_over`, its
only caller, always switched off: about 160 lines of axes, legends and labels that never ran.
The compiler flags an unused function, never an option that is always set the same way. When a
struct has switches, grep for who sets each one; a switch set one way everywhere is a constant.

**A snapshot showed a page without its page-specific readings.** Snapshot mode paints a page right
after switching to it, before a reading taken with that page's options arrives. Launch with
`--tab <page>` when checking readings only that page asks for (every sensor, clock speeds).

**Hidden snapshots showed pages that were still loading, or empty.** With `--hidden` the window
did not exist until the moment of saving, so no page was drawn before then: the Developer page
showed "0 agents" while one ran, Network never started counting each app's traffic, and the Battery
page's sums only began as its picture was taken. A page's own readings and its background work
start only once it is on show. Snapshot mode now opens its window at the first pass; before
reporting a loading state from a picture, check whether the page was ever drawn before it.

## Tools on this Mac

**`pkill -f 'cat' -U 501 -x` quit every app in /Applications.** BSD `pkill` stops reading options
at the first pattern, so `-U 501 -x` became more patterns, and `-f` matched "cat" inside
"/Applications". Record `$!` and kill that PID; never kill by name or pattern.

