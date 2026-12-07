# Loop

A system monitor for Apple silicon Macs, in Rust on native AppKit: a menu bar item that opens
into a window. `crates/loop-core` reads the Mac (no UI); `crates/loop` is the app.

- Components: `crates/loop/src/kit/`, one file per family; low-level controls in `ui/widgets.rs`.
- Pages: `crates/loop/src/pages/<name>/`, each laying out kit components and declaring its `PAGE`
  (`pages/page.rs`). A new page is its folder, a line in `pages::ALL` and its `PageId` in `crates/loop-core/src/link.rs`.

- Done means `Scripts/check.sh` passes; its header lists what it enforces.
- Look at a visible change: `Scripts/snapshot.sh <folder> --only <page>`; states a Mac can't show on
  demand come from the page's `fake.rs`, by `--<page>-case <name>`.
- Never load the Mac to test (no CPU burners, no many copies); stop only processes you started, by PID.
- Ask before replacing `/Applications/Loop.app` or pushing.
- UI text: no taglines, helper text or secondary labels. If a screen needs one to make sense, fix the layout instead.
- Choose what improves the user's, the developer's and the agent's experience together, without breaking anything.
