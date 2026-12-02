---
name: velm-perf
description: Make Velm faster or lighter by measuring first. Use when asked to speed Velm up, cut its processor or memory use, or check whether a change made it slower.
---

# Making Velm lighter

Every step is measured; nothing is changed on a guess, and no figure is claimed that wasn't measured.
Never load the Mac to test (no CPU burners, no many copies), and stop only processes you started,
by their PID.

1. **Baseline.** Build the current tree and keep the binary aside (`cp target/release/velm <scratch>/velm-before`),
   or build an older commit in a scratch `git worktree` with its own `CARGO_TARGET_DIR`.
2. **Find the cost.**
   - Readings: `cargo run --release -p velm-core --example bench`. A reading whose time is far above its
     processor time is waiting on the kernel or a sensor; one whose processor time is high is work.
   - Pages: `VELM_PERF=1 target/release/velm --tab <page>` prints each surface's measuring and painting
     passes every ten seconds, the startup stages, and the pixel buffers each surface holds.
   - Where inside: `cargo build --profile perf`, run `target/perf/velm --tab <page> & pid=$!`, then
     `sample $pid 30 -file <scratch>/out.txt` and `kill $pid`. For a reading, a small example that loops
     it is easier to profile than the app.
   - Memory: `footprint <pid>`, and `MallocStackLogging=lite` with `malloc_history <pid> -allBySize`.
3. **Change one thing**, the largest cost first. Prefer asking the system for less (only what the page
   on show needs, less often while hidden, cached until it changes) over doing the same work faster.
   Keep what a person sees identical: check it with `--snapshot` (see AGENTS.md).
4. **Measure again** with the same tool, at the app's own pace (a second apart, not a tight loop), and
   compare whole builds with `Scripts/perf.sh <scratch>/velm-before target/release/velm`. Expect noise of
   a few hundredths of a percent; run long enough to see past it.
5. **Write it down.** The commit message gives the before and after. A surprise goes into
   `Docs/PITFALLS.md`, a rule others might undo into `Docs/DECISIONS.md`, and new figures into the
   Measuring section of `Docs/DETAILS.md`. Then `Scripts/check.sh` and a version bump.
