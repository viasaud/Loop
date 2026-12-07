# Velm

A system monitor for Apple silicon Macs, in Rust on native AppKit: a menu bar item that opens
into a window. `crates/velm-core` reads the Mac (no UI); `crates/velm` is the app.

- Done means `Scripts/check.sh` passes; its header lists what it enforces.
- Look at a visible change: `Scripts/snapshot.sh <folder> --only <page>`.
- Never load the Mac to test (no CPU burners, no many copies); stop only processes you started, by PID.
- Ask before replacing `/Applications/Velm.app` or pushing.
- UI text: no taglines, helper text or secondary labels. If a screen needs one to make sense, fix the layout instead.
- Choose what improves the user's, the developer's and the agent's experience together, without breaking anything.
