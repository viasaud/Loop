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

**Every USB-C port said "No power" with a 60 W charger in.** The port table trusted each
port's own bus keys (`D?JV`, `D?JI`), which a MacBook Pro on macOS 27 leaves at zero while a
charger feeds it; the battery's `IsCharging` was right all along. The charger's port is the one
holding a power contract (`D?MP`), and what flows through it is the SMC's DC-in (`VD0R`, `ID0R`).
Some SMC keys on the same port are little-endian (`D2VR` reads 8270 for 20 000 mV) while
`read_number` assumes big-endian, so pick keys whose value checks out against `ioreg` before
relying on them. A reading that is zero for everyone may be a key this Mac doesn't fill, not an
idle part.

**Free memory was a gigabyte more than the kernel's free count.** The memory page worked "Free"
out as what was left of installed memory after the other kinds, so it also took in the 917 MB the
booter keeps (`boot_stolen_count`), which no page list holds and macOS never hands out. It showed
1.31 GB free while the kernel had 0.43 GB. Every kind now comes from a count of its own, with the
booter's pages as "Reserved", and a test checks the six add up to what is installed. Watch two
traps in the same counts: the kernel's `free_count` includes read-ahead pages that are also
counted as file-backed (`speculative_count`), and `vm_statistics64` grows every few macOS
releases, so declare the SDK's whole struct and read how much the kernel filled from the count it
hands back (`sys::vm_revision`).

**Two memory readings a moment apart were the same reading.** A test comparing Velm with
`vm_stat` found Velm's readings before and after `vm_stat` identical, and older than what
`vm_stat` saw between them: the kernel rations `host_statistics64` for apps, answering a few calls
a second and handing back a copy of the last answer for the rest of it (`vm_stat` is part of
macOS and is not rationed). Velm's readings a second apart are each fresh, but a rate worked out
across a copy would claim nothing moved. A copy is known by its fault count standing still, and
the sampler keeps its last fresh rates through one; a test that reads twice waits out the second.

**The GPU page said 0.00% while its apps used 11%.** "Device Utilization %" in the
accelerator's `PerformanceStatistics` is a whole percent the driver catches at one instant; a GPU
that works in bursts reads 0 most of each second, so a reading taken once a second showed 0 for
most samples, averaged a quarter of what the apps used, and the page printed it to two decimals.
A figure sampled at an instant is not a rate: take a counter that accumulates (here each process's
GPU time) and divide its change by the time between readings, and give no more decimals than the
source has.

**The CPU page gave each core two decimals of a 1% counter, and merged two clusters into one.**
`host_processor_info` counts whole 10 ms ticks (`kern.clockrate` stathz = 100), so a core's share
over a second moves in steps of about 1%, yet each row read "12.32%". And the rows were grouped by
kind of core, so an M5 Pro's two Performance clusters showed as "Performance cores (10)" with one
clock between them, and the cluster macOS had put to sleep looked like five idle cores of the
other. Before taking a figure, find how finely its source counts, and group hardware by what
shares a clock and power (the device tree's `cluster-id`), not by its name.

**A finer counter was taken for how busy each core was, and it described the wrong second.**
IOReport's `CPU Core Performance States` count each core's time on the 24 MHz timebase, so the
first fix showed each core to the hundredth from them. But a core's channel is brought up to date
only when the core changes state: a core running flat out at its top clock changes none, and its
counts arrive seconds late. Under a build, one second read 65% by the chip against 20% by the
ticks, and the cluster beside it the other way. Checking that the counts cover the time didn't
catch it, since a late window is shifted, not short. A test held the two sources to each other
over live readings, and only one run in six went wrong. A precise counter is not a timely one:
before trusting one, check it against an independent source, repeatedly and under load, not once
on a quiet Mac.

**Disk images were counted twice, and drives that came or went threw the totals.** Throughput
summed every `IOBlockStorageDriver`'s bytes as one number: a mounted disk image's reads were
counted once on the image and again on the SSD reading its file, a drive plugged in added its
whole history as one spike, and one ejected took its bytes out of "since Velm started". Follow
each driver by its registry entry ID, take its first reading only as a baseline, and sum
physical drives alone (`DeviceKind::Image` is left out).

**The startup drive was whichever internal block device IOKit listed first.** On a MacBook Pro
the SD card reader is an internal `IOBlockStorageDevice` too, so it could be taken for the SSD.
Find a volume's drive by walking up from its BSD device (`IOBSDNameMatching`, then parents in
the service plane) to the `IOBlockStorageDevice`, not by guessing from a list.

**CoreFoundation called the sealed system volume writable.** `kCFURLVolumeIsReadOnlyKey` says
false for `/`, which `mount` and `diskutil` both call read-only: the system is a sealed snapshot,
and writes reach the Data volume through firmlinks. Read a volume's flags from the kernel's mount
entry (`f_flags & MNT_RDONLY`), and check each volume reading against `diskutil` (tests/disk.rs).

**A process number handed to a new process carried the old one's counts.** Per-process counters
were kept by number alone, so a new process given a finished one's number had its CPU, energy
and disk rates worked out from the old process's counts, and disk, subtracted with
`wrapping_sub`, read as exabytes a second when the new counts were smaller. A process is its
number and its start time; a counter that went back is someone else's (`counter_rate`).

**Sensors with one name were averaged into one reading.** The HID temperature services were
summed by their vendor name, so the gas gauge's six sensors ("gas gauge battery", SMC keys TG0B
to TG2B) showed as one "Battery", and each die sensor, present once on each of three power
managers and half a degree apart, as their mean: a figure no sensor read. A name is not an
identity; each HID service carries its SMC key as its `LocationID`, and services that share both
are still separate parts. Show each reading on its own, and check a merged figure against the
raw services (`ioreg -a -r -c AppleARMPMUTempSensor`) before calling it one sensor.

**SMC keys were sorted as if their digits were numbers.** "CPU sensor Tm2n" came before
"Tm04" and "Tg08" after "Tg0C", because the sort pulled every digit out of the name and read
them as one number. A key is four characters, not a word and a number: order names by their
runs of digits, but a key at the end of a name letter by letter (`reading_order`).

**A second source was taken to be live when it publishes on a clock of its own.** The first
cross-checks for the Sensors page compared each HID die with the SMC's copy and the charger
port with the battery gauge's input, read moments apart, and failed whenever the Mac was busy:
the SMC refreshes its die copies once a second, smoothed, and the gauge publishes every 12 to 60
seconds a figure that isn't the moment's (56.28 W while the port read 46.41). Before holding one
reading to another, log both every half second for a minute and see how often each changes;
compare at the slower one's refresh, over an average, or only as loosely as that clock allows,
and break the code on purpose to see which checks catch what.

**The battery's power rows didn't add up.** Volts × amps at the pack said 42.85 W into the
battery beside 57.8 W in and 9.61 W to the Mac, because the pack's `Voltage` and
`InstantAmperage` and the gauge's `PowerTelemetryData` are sampled at different moments. Figures
shown as parts of one whole come from one source: the telemetry's `SystemLoad` and
`BatteryPower` add up to its `SystemPowerIn` to the milliwatt.

**The Network page said "VPN Active" with no VPN on.** It counted any tunnel interface (`utun`,
`ipsec`, `ppp`) holding an IPv4 address as a VPN in use; a disconnected Mullvad leaves `utun6` up
with an address and no route through it, so every packet left by `en0` while the page said
otherwise. A tunnel is a VPN only when traffic is routed through it: look the route up in the
routing table, as `route get` does, rather than inferring from an address.

**Per-app traffic went missing whenever a connection closed.** `nettop -P` gives a process's bytes
summed over its open connections, so a closing connection takes its bytes out of the total; the
change was clamped to zero, and everything the process's other connections moved in that time was
lost. Follow a counter that can lose parts by its parts (here each connection), never by its sum.

**Every interface's hardware address was 02:00:00:00:00:00.** `getifaddrs` and the kernel's
interface list (`NET_RT_IFLIST2`) both give an app that placeholder, while `ifconfig` and `netstat`,
system tools, see the real address. A value that looks like an answer can be a redaction: check a
reading against a system tool before showing it, and leave out what macOS withholds rather than
print its stand-in.

**A rate was divided by the wrong stretch of time, and a peak taken from the wrong line.** The
network's rates were bytes over the time between two sampler passes, not between the two reads of
the counters, so a pass that ran long elsewhere skewed them; and the page's Peak came from
`Store::series`, which keeps the first live reading and puts saved minutes at mid-minute, while the
stepped line drops the first and puts minutes at their start, so Peak could name a value the line
never drew (453 KB/s over a line topping out at 128). Time a counter as it is read, and work a
figure about a line out from the points the line draws.

**A test that compared Velm with a tool found the tool blind, then found itself in the count.**
`arp -an` printed the whole neighbour table in Terminal and nothing at all when the test started
it: macOS hides that table from a process an app without Local Network permission starts, however
it is started, and says nothing. And Velm's UDP socket count never matched `sysctl`'s, because each
fresh sampler's first read opens a few sockets of its own (60 page passes later Velm still held 3
descriptors, so nothing leaked). Before blaming either side, run the tool as the test runs it, and
compare with a reader that was already warm, leaving the count it measures alone.

**The network totals held 22 MB that no row showed.** Received and Sent add up every counted
hardware link, AirDrop's `awdl0` among them, but the Interfaces table listed only links that were
up with an address, which `awdl0` mostly isn't: Wi-Fi's row read 215.10 GB beside totals of
215.12. Figures that are parts of a total are listed from the same set of things the total sums;
a counted link that has carried traffic gets a row whatever its state.

**The Mole page said "Looking for Mole" for eight seconds.** Finding Mole was one job that also
ran `mole history`, and the app list and dry runs waited for it; that command re-reads Mole's
whole operations log (2.2 MB, 17,000 lines, each Velm dry run adding more) in shell, 7.6 s of
processor time whatever `--limit` says, and it ran again on every visit to the page and every
return to Velm. Detecting Mole (0.17 s) now gates the page alone; the log is read beside the dry
runs, at most every ten minutes or after a job run here. Time every command a page waits on, not
only the one it is named for, and keep a slow extra out of the path to the first picture.

**Network tests written on one network failed on the next.** On an iPhone hotspot `ifconfig`
prints `mtu 1500 constrained`, which the tests read as a whole number, and `system_profiler`
says "WPA2/WPA3 Personal" (what the network offers) where CoreWLAN says "WPA3 Personal" (what
the Mac joined with). Velm was right both times. A test that reads a system tool reads its
output field by field, not to the end of the line, and compares what both sides mean, not their
words: try it on a second kind of network before trusting it.

## Memory and threads

**Every child process held Velm's file locks.** `FileLock` opened its lock file without
`O_CLOEXEC`, so each `ps` run (and any Mole job) inherited the descriptor and with it the
`flock`: a store dropped while a child ran stayed locked, and lock tests failed one run in four
beside a test that sampled processes. A Mole job outliving Velm would have made the next launch
read-only. Open every descriptor Velm keeps with `O_CLOEXEC`.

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

**Tooltips showed over the wrong thing, or far from it.** `Ui::tip` gives its words to the region
registered last, but measuring registers none, so a tip met while a card or an opened Apps row was
measured landed on whatever came before it: the row above said a process's name, a card's heading
a figure's note. And a row across the page centred its tooltip on the row's middle, hundreds of
points from the pointer. A tip or menu added while measuring is now dropped, and a region wider
than its tooltip points it at the pointer's place along it. Anything that attaches to "the last
one" must check it is attaching to one made in the same pass.

**Tooltips said again what their rows already said.** The Sensors page's "Palm rest, 2 sensors
· coolest 27.8°C, mean 28.4°C, hottest 29.1°C" sat over a row reading "Palm rest  2 sensors
29.1°C"; ports, fans, Background items, power assertions and each app's battery drain did the
same, and a CPU cluster's tip gave its busy share and clock a second time. Each tip was written on
its own, not read over its row. A tooltip says only what the row doesn't: a row cut short now
gives its name and aside in full itself (`table_row`), so a tip never carries them in case.
`--guides` snapshots save `<page>.tips.txt`, each tip beside the text drawn under it, marked `!`
where it repeats some.

**Animations made of pictures already painted looked worse than none.** Asked for animations
"without affecting performance", Velm first painted nothing extra: Core Animation dissolved each
frame into the next, and slices of the frame before slid over the new one when an app opened. A
toggle's thumb ghosted across, rows showed twice, the slices' edges showed, and getting even that
far took a fight with AppKit, which takes back layers added to a view's own and runs a completion
block set up mid-frame at once. A promise about cost means no cost at rest and nothing dropped
while moving, not no frames: draw the in-between frames, and measure what they cost.

**Every load and rate line was drawn a reading late.** A stepped line holds each point until
the next, but a CPU, disk or network reading is a total over the time since the one before: the
line showed each second's load over the following second, and the newest reading, held until
nothing, had no width at all. So the CPU page's figure read 7.38% while its line ended in a flat
14% that fell straight down to the dot. `series_steps` now moves each such reading back to where
its stretch began (`held_over`) and keeps the latest at its own moment. Before drawing a reading
as a step, ask whether it is a level at its moment or a total over the stretch before it.

**A pointer driven from inside `post` moved nothing.** A harness timing the dissolves stepped a
fake pointer down the Apps list from a `post` job; `mouse` reaches the app through `with`, which
gives up quietly while the app is already borrowed, so no row lit, nothing was painted, and the
run measured an idle window. Call into the app's entry points from a bare `dispatch_after`, and
check a measurement's paint count before believing its processor time.

**The headline figure stood in from the text under it.** Every hardware page's 48-point figure
began its line at the margin like the caption below, but a glyph's left side bearing grows with
its size: the figure's ink started 3.5 points in, the caption's 1, so the big number looked
indented. The guides drew one line for both, since they mark where a line starts, not its ink.
Large type set over smaller text lines up by its ink (`text_in_inked`, `ink_inset`), measured
from the picture's pixels.

**A page was given every figure the gauge had, and they contradicted each other.** Asked for
"precise data", the Battery page grew 35 rows: three health percentages (98%, 97.44% and 99.87%),
an unrounded charge (52.01%) under a big 53%, two times to full 74 minutes apart, 79.3 Wh stored in
a 71 Wh battery (charge times the voltage while charging), the charger's undocumented codes as hex,
and "today's" range from a gauge whose day isn't midnight to midnight. Precise means every figure
shown is right and means one thing; a reading earns a row only if a person can act on it, it
agrees with what the page already says, and its unit and meaning are known, not guessed.

**A table's figure ran into its column's name.** `table_head_with` drew the figure after a
table's name at its full width, so the Battery page's "On battery 06:44 to 22:15 87% in 15h 31m"
printed over "Of charge". A table's name and figure now come first, and a column name they would
reach is left out. Text drawn after other text needs the room it may take, not just a start.

**A headline read higher than the peak of the same moment.** `rate_parts` made the total the sum
of its two rounded parts so they would add up, so the Disk page read 182.2 + 57.5 = 239.7 MB/s
beside a Peak of 239.6, and Network 24 + 18 = 42 KB/s beside 41. A total is the sum rounded,
written as `rate` would write it; the parts are rounded to fit it, the step left over going to
the part with the larger remainder.

**The Developer page said "0 agents, 0 servers" while three ran.** Its readings are taken only
while it or Apps is open, and until the first one came in the page read an empty default as
"nothing running". A reading a page waits for is an `Option` (`Snapshot::developer`): None until
it is read, and dropped when no longer asked for, so the page says it is reading and never shows
what ran when it was last open.

**A page grew readings that told the person nothing.** Asked for far more data, the CPU page
gave every core "asleep" or "idle" on its row and a thread count beside Peak and Load. A
cluster's cores sleep as one, so the rows repeated their heads; the thread count said nothing about whether the
Mac was struggling and asked for nothing to be done; the tooltips gave a second busy figure from a
source the page had just ruled out. More data is more of what the person can act on or learn
from: a value a group shares goes on the group once, and a figure earns its place by answering a
question someone looking at the page has. The Sensors page made the same mistake the same way:
asked for "100x" the data, it listed all 170 sensors with a range each, most named only by an SMC
key, plus a table saying "Nominal" twice. Reading every sensor right is what makes the figures
shown right; showing every sensor is not.

**The window's frame was drawn where snapshots can't see it.** The first rounded panel round
the page left the gray to the window's background colour and its edge to a layer's
`borderColor`; on screen both showed, but `cacheDisplayInRect`, which snapshot mode saves the
window with, draws views, not the window's background or a layer's border, so `window.png`
showed a white gap and no edge at all. Anything a snapshot is meant to check is drawn by a view
(here two `NSBox`es, `MainWindow::paint_frame`), and a layer is left only what draws nothing of
its own, such as clipping to the panel's corners.

**A snapshot was taken from a binary older than the code.** `Scripts/check.sh` runs Clippy and
the tests, which never rebuild `target/debug/velm`, so a snapshot after it showed a GPU page with
no clock or power that the current code fills in. Run `cargo build -p velm` before any snapshot.

## Tools on this Mac

**`pkill -f 'cat' -U 501 -x` quit every app in /Applications.** BSD `pkill` stops reading options
at the first pattern, so `-U 501 -x` became more patterns, and `-f` matched "cat" inside
"/Applications". Record `$!` and kill that PID; never kill by name or pattern.

