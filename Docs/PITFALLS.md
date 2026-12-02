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

**Asking the window's first responder for its delegate crashed Velm.** To tell which search
field held the keyboard, every layout sent `delegate` to the first responder; when that was a
canvas, which has no such method, objc2 panicked inside an AppKit callback and the app aborted.
Check what an object is (`isKindOfClass`, here `NSTextView`, the field editor) before sending it
a message only some classes answer.

**A design token was trusted over the picture.** Geist's `heading-48` spacing (−2.88 points,
−0.06 em) ran the hero figure's digits into each other ("57.79%"); the snapshot showed it tight,
and it shipped anyway because the value was Geist's own. A heading's negative spacing is drawn for
words; a number set in a heading class (`Typo::figure`) drops it. Look at large type at full
resolution, cropped, before calling it done, and believe the picture over the token.

**Charts and breakdowns drew from one pool of colours.** The Disk page showed purple for both
its reads and macOS's share of the disk, and blue for writes, apps and data, and the busy dot.
Colours had been chosen piece by piece, never as one system with one job per hue. A new colour use
starts from `theme::role`, `series` or `kind`, and the screen it lands on is checked for any hue
that now means two things.

**The menu bar and the window disagreed about the same reading.** The menu bar item kept
thresholds of its own (red from 85%, a battery amber under 40%, memory by how full it was) while
the pages used 90%, 20% and memory pressure, so the gauge could turn red over a page saying all
was well; the Overview's memory line had drifted the same way. A surface that colours a reading
takes the colour from the function its page uses (`load_state`, `charge_color`, `sensors_dot`,
`pressure_severity`), never from limits of its own.

## Tools on this Mac

**`pkill -f 'cat' -U 501 -x` quit every app in /Applications.** BSD `pkill` stops reading options
at the first pattern, so `-U 501 -x` became more patterns, and `-f` matched "cat" inside
"/Applications". Record `$!` and kill that PID; never kill by name or pattern.

