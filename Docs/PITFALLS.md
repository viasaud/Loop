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

**Text was centred by the wrong box, then fixed the wrong way.** `text_in` centred each line's
whole glyph box, so in the sidebar every name sat a point below its icon and the smaller figure at
the row's end a point above the name's baseline. Putting the figure on the name's baseline only
moved the problem: a figure at the far end of a row is a piece of its own, centred like the icon.
Decide first whether text is a row's piece (centre it, by its capitals: `text_in`) or reads on
from other text (share its baseline: `text_at_baseline`), as DECISIONS D11 says.

**Rows were lined up across columns by leaving empty bands.** To cut the guide count,
Settings rounded every section and noted row up to a 48-point grid, and Specs, Sensors and
Disk pushed each table down to the 40-point rows beside it: a band of nothing under the app icon's
name, between "Keep for" and its note and "Clear history", and an empty row before headings. A
lower count is not better layout. Blocks follow each other at the normal gap; never round a
height up or push a block down to match the column beside it.

**The search field's text sat 2.5 points above the title beside it.** `widgets::input` centred
the native field's frame in the input, but AppKit sets that field's baseline a point short of an
ascender below the frame's top, not where `text_in` would. The guides can't see it: the text is
AppKit's, not Velm's canvas. Text that a native view draws is placed from where that view puts
its baseline, measured from a snapshot's pixels against canvas text in the same row.

**A one-point ring cost as much as filling the card it edged.** Core Graphics works out a
shape's coverage across every row of its whole box, so the two rings around each card and the
card's own fill were a third of the Overview's painting. They are now drawn in pieces clipped to
the corners and sides (DECISIONS D12). Clipping is not free of side effects: a clipped fill whose
edge falls between pixels rounds that edge's coverage one step in 255 differently, which only a
byte-for-byte test caught. Prove a drawing shortcut keeps every pixel with such a test, not by
looking.

**Charts and breakdowns drew from one pool of colours.** The Disk page showed purple for both
its reads and macOS's share of the disk, and blue for writes, apps and data, and the busy dot.
Colours had been chosen piece by piece, never as one system with one job per hue. A new colour use
starts from `theme::role`, `subject` or `kind`, and the screen it lands on is checked for any hue
that now means two things.

**Colour was kept so scarce the app looked dead, then spread so wide it meant nothing.** With
every line and meter gray, the one rule that colour is for meaning left nothing on screen to look
at; colouring each reading by its load instead put green on every calm meter, so green no longer
said "healthy". Colour is meaning, but data has a meaning too: what it measures. A new piece of
data takes its subject's hue (`theme::subject`), a state colour only past a threshold, and gray
only when it is idle.

**The menu bar and the window disagreed about the same reading.** The menu bar item kept
thresholds of its own (red from 85%, a battery amber under 40%, memory by how full it was) while
the pages used 90%, 20% and memory pressure, so the gauge could turn red over a page saying all
was well; the Overview's memory line had drifted the same way. A surface that colours a reading
takes the colour from the function its page uses (`load_color`, `charge_color`, `sensors_dot`,
`pressure_color`, read through `role::state`), never from limits of its own.

**Mole's last line gave the disk a second free-space figure.** A finished Clean showed Mole's
own "Free space: 782.55GB (+621.8MB)" while the sidebar said "796 GB free": Mole counts as `df`
does, Velm as Finder does (with what macOS can purge), and Mole writes sizes its own way. Text
from another tool that names a reading Velm already shows is reworded (`closing` on the Mole
page): keep what only that tool knows, here the change, and write sizes with `fmt::storage`.

**A font format cost 5 MB of memory a face.** OpenMono went in as WOFF2, a fifth of the
TrueType files' size, and Core Text reads it directly, but holds each face registered that way
unpacked in Velm's own memory: the menu bar item alone went from 20 MB to 27, the window from about
42 to 58. A TrueType file it maps from disk instead. Measure memory after adding a resource Core
Text or AppKit loads, not only the files' size.

**A font without a `meta` table cost 3.4 MB in every process.** The first time Core Text drew
OpenMono's glyphs it asked which scripts the face is designed for, found no `meta` table, and
worked them out by building a character set for each of hundreds of languages and testing the
face against it, then kept them all: 305 sets of 10 KB, in the menu bar item as much as the
window. The TrueType copy Velm writes now carries a `meta` table naming Latin, Greek, Cyrillic and
Armenian, and the item went from 21 MB to 18. When a system framework's memory shows up under
Velm's own drawing, follow the allocation's stack to the end before assuming it is the cost of
drawing.

## Tools on this Mac

**`pkill -f 'cat' -U 501 -x` quit every app in /Applications.** BSD `pkill` stops reading options
at the first pattern, so `-U 501 -x` became more patterns, and `-f` matched "cat" inside
"/Applications". Record `$!` and kill that PID; never kill by name or pattern.

