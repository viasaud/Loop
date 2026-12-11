//! Development aid, debug builds only: `palm --snapshot <folder> [--size 920x780]
//! [--only overview,cpu] [--wait 10] [--range 1m] [--mouse 600,300]
//! [--<page>-case <name>, one of the made-up states that page offers] [--guides] [--scroll 900]`
//! saves every page (or the ones named) as a PNG, at that window size, once it has been measuring
//! for that many seconds; with the pages' charts over that range, and the pointer resting at that point of the page. The menu bar item and the whole
//! window (also under a sample menu and tooltip) are saved too, then Palm quits. With `--guides`,
//! each picture carries a red line at every element's edge, and its list is saved beside it (see
//! `ui::guides`). With `--scroll`, the whole window is saved scrolled that far down its page, the
//! page drawn in tiles as it is on screen (`app::tiles`).

use super::delegate::arg;
use super::{dispatch_after, post, with, App};
use crate::store::{ChartRange, Peek, PeekTarget};
use crate::ui::canvas::{CanvasView, Surface};
use crate::ui::geom::Point;
use objc2::rc::Retained;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSView};
use objc2_foundation::{NSDictionary, NSSize};
use std::cell::{Cell, RefCell};
use palm_core::link::PageId as Page;

thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static MOUSE: Cell<Option<Point>> = const { Cell::new(None) };
    /// How far down the page the whole window is saved, and whether it is being saved so now.
    static SCROLL: Cell<Option<f64>> = const { Cell::new(None) };
    static TILED: Cell<bool> = const { Cell::new(false) };
    /// Pages waiting to be saved, with the app free: drawing calls back into it.
    static PENDING: RefCell<Vec<(Retained<CanvasView>, Retained<NSBitmapImageRep>, String)>> = const { RefCell::new(Vec::new()) };
}

/// Whether this launch is saving snapshots: the page canvas then keeps the window's full height.
pub(super) fn active() -> bool {
    ACTIVE.with(Cell::get)
}

/// Whether a snapshot is saving the page as it is on screen, in tiles (`--scroll`).
pub(super) fn tiled() -> bool {
    TILED.with(Cell::get)
}

/// Sets up the snapshots `args` ask for, if any. Debug builds only.
pub(super) fn start(app: &mut App, args: &[String]) {
    if !cfg!(debug_assertions) {
        return;
    }
    let Some(dir) = arg(args, "--snapshot").map(str::to_owned) else { return };
    app.store.refresh_sleep_log(true);
    app.store.background.refresh(true);
    let size = arg(args, "--size")
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?))
        })
        .unwrap_or((crate::app::WINDOW_W, crate::app::WINDOW_H));
    let only: Option<Vec<Page>> = arg(args, "--only").map(|s| s.split(',').filter_map(Page::parse).collect());
    let wait = arg(args, "--wait").and_then(|s| s.parse::<f64>().ok()).unwrap_or(10.0);
    if let Some(r) = arg(args, "--range").and_then(ChartRange::parse) {
        for p in Page::ALL {
            app.store.ranges.insert(p, r);
        }
    }
    let mouse = arg(args, "--mouse").and_then(|s| {
        let (x, y) = s.split_once(',')?;
        Some(Point::new(x.parse().ok()?, y.parse().ok()?))
    });
    MOUSE.with(|m| m.set(mouse));
    SCROLL.with(|s| s.set(arg(args, "--scroll").and_then(|s| s.parse::<f64>().ok())));
    ACTIVE.with(|s| s.set(true));
    // Read as if the window were open from the start, even with `--hidden`: a page's own
    // readings (agents, each app's traffic, every sensor) are taken only while it is on show.
    app.store.set_window_visible(true);
    if args.iter().any(|a| a == "--guides") {
        crate::ui::guides::enable();
    }
    // A page's made-up states, for what a Mac doesn't show on demand.
    for page in crate::pages::ALL {
        if let Some(case) = arg(args, &format!("--{}-case", page.id.raw())) {
            crate::pages::cases::enable(page.id, case);
        }
    }
    // The window opened, and each page drawn, now and again shortly before saving, so what its
    // pages read in the background (the Power page's apps and sleep blockers) is in by the
    // time it is saved. A launch with `--hidden` has no window to draw in until then, and some
    // of it can only start once the readings it sums are in.
    for at in [2.0, (wait - 3.0).max(2.5)] {
        let only = only.clone();
        dispatch_after(at, move || {
            post(move |app| {
                app.open_for_snapshot(size);
                for p in pages(app, only.as_deref()) {
                    app.store.go(p);
                    app.refresh_now();
                }
            });
        });
    }
    dispatch_after(wait, move || post(move |app| app.write_snapshots(&dir, size, only.as_deref())));
}

/// The pages to save: every one this Mac has, or those of them named.
fn pages(app: &App, only: Option<&[Page]>) -> Vec<Page> {
    Page::ALL.into_iter().filter(|p| app.store.is_available(*p) && only.is_none_or(|o| o.contains(p))).collect()
}

impl App {
    fn write_snapshots(&mut self, dir: &str, size: (f64, f64), only: Option<&[Page]>) {
        std::fs::create_dir_all(dir).ok();
        // The menu bar item, at its real size, for both menu bar shades: as it is, then tinted by
        // a warning, an error and Keep Awake (only drawn, never held).
        use palm_core::insights::Severity;
        let real = self.store.health.severity;
        let awake = crate::toggles::awake::is_on();
        for (state, severity, keep_awake) in [("", real, awake), ("-warning", Severity::Warning, false), ("-error", Severity::Critical, false), ("-awake", Severity::Good, true)] {
            self.store.health.severity = severity;
            for (shade, dark) in [("dark", true), ("light", false)] {
                let img = crate::status::image(&crate::status::look(&self.store, crate::status::Bar { dark, awake: keep_awake }));
                if let Some(rep) = img.TIFFRepresentation().and_then(|tiff| NSBitmapImageRep::imageRepWithData(&tiff)) {
                    write_png(&rep, &format!("{dir}/status-{shade}{state}.png"));
                }
            }
        }
        self.store.health.severity = real;
        self.open_for_snapshot(size);
        for p in pages(self, only) {
            self.store.go(p);
            self.refresh_now();
            let Some(page) = self.window.as_ref().map(|w| w.page.clone()) else { continue };
            if let Some(rep) = page.bitmapImageRepForCachingDisplayInRect(page.bounds()) {
                // Drawing calls back into the app, so it happens with the app free.
                let path = format!("{dir}/{}.png", p.raw());
                PENDING.with(|s| s.borrow_mut().push((page, rep, path)));
            }
        }
        let window_path = format!("{dir}/window.png");
        dispatch2::DispatchQueue::main().exec_async(move || {
            let jobs = PENDING.with(|s| std::mem::take(&mut *s.borrow_mut()));
            for (page, rep, path) in jobs {
                let name = path.rsplit('/').next().unwrap_or("").trim_end_matches(".png");
                if let Some(p) = Page::parse(name) {
                    with(|app| app.lay_out_for_snapshot(p));
                }
                // The view paints its own layer, and caching reads the layer: it is painted for
                // this page first, or the picture would be the page last on screen.
                page.setNeedsDisplay(true);
                page.displayIfNeeded();
                let rep = page.bitmapImageRepForCachingDisplayInRect(page.bounds()).unwrap_or(rep);
                page.cacheDisplayInRect_toBitmapImageRep(page.bounds(), &rep);
                write_png(&rep, &path);
                if let Some(report) = crate::ui::guides::report("page") {
                    std::fs::write(path.replace(".png", ".guides.txt"), report).ok();
                }
                if let Some(tips) = crate::ui::guides::report_tips("page") {
                    std::fs::write(path.replace(".png", ".tips.txt"), tips).ok();
                }
            }
            // The notch's panel, open, on a made-up notch.
            if let Some(view) = with(super::notch::snapshot_view).flatten() {
                save_view(&view, &window_path.replace("window.png", "notch.png"));
            }
            // The same panel as the list of apps to quit.
            if let Some(view) = with(super::notch::snapshot_quit_view).flatten() {
                save_view(&view, &window_path.replace("window.png", "notch-quit.png"));
            }
            with(super::notch::snapshot_done);
            save_notch_cases(&window_path);
            // The same panel as each peek there can be, one picture each.
            for (name, peek) in peek_samples() {
                if let Some(view) = with(|app| super::notch::snapshot_peek_view(app, peek)).flatten() {
                    save_view(&view, &window_path.replace("window.png", &format!("notch-peek-{name}.png")));
                }
            }
            with(super::notch::snapshot_done);
            // The whole window too, sidebar and all, on the last page saved, scrolled if asked.
            if let Some(y) = SCROLL.with(Cell::get) {
                TILED.with(|t| t.set(true));
                with(|app| app.scroll_for_snapshot(y));
            }
            let content = with(|app| app.window.as_ref().and_then(|w| w.window.contentView())).flatten();
            if let Some(view) = content {
                save_window(&view, &window_path);
            }
            // The window menu's ring and preview, on made-up desktops.
            if let Some(rep) = crate::windows::sample() {
                write_png(&rep, &window_path.replace("window.png", "window-menu.png"));
            }
            std::process::exit(0);
        });
    }

    /// Shows the window at the size the pictures are saved at.
    fn open_for_snapshot(&mut self, size: (f64, f64)) {
        self.show_window();
        if let Some(w) = &self.window {
            w.window.setContentSize(NSSize::new(size.0, size.1));
        }
    }

    /// Lays the page out as on screen, scrolled `y` down, in tiles.
    fn scroll_for_snapshot(&mut self, y: f64) {
        self.layout();
        if let Some(w) = &self.window {
            w.scroll_to(y);
        }
        self.place_tiles();
    }

    /// Opens a page to be saved, with the pointer where it was asked to rest, if anywhere.
    fn lay_out_for_snapshot(&mut self, p: Page) {
        // The pointer may happen to rest over the window: a snapshot shows no hover, unless one
        // was asked for.
        for state in self.surfaces.values_mut() {
            state.mouse = None;
            state.top = None;
        }
        if let Some(m) = MOUSE.with(Cell::get) && let Some(state) = self.surfaces.get_mut(&Surface::Page) {
            state.mouse = Some(m);
        }
        self.store.go(p);
        self.last_page = Some(p);
        self.layout();
    }
}

/// Every peek the notch can show, by name: each alert at the severities it has, worded by
/// `store::peek` as the real ones are, from made-up readings, and the charger's three wordings.
fn peek_samples() -> Vec<(&'static str, Peek)> {
    use crate::store::peek::{self, Gist};
    use palm_core::insights::Severity::{self, Critical, Good, Serious, Warning};
    const GB: u64 = 1_000_000_000;
    const SAFARI: Option<&str> = Some("/Applications/Safari.app");
    let now = palm_core::sys::now();
    let alert = |name: &'static str, symbol: &str, gist: Gist, severity: Severity| (name, Peek::new(symbol, gist, severity, PeekTarget::Alert(name.into(), None), now));
    let charger = |name: &'static str, (symbol, gist): (&str, Gist)| (name, Peek::new(symbol, gist, Good, PeekTarget::Power, now));
    vec![
        alert("memory-high", "memorychip", peek::memory_pressure(0.84, Warning), Warning),
        alert("memory-critical", "memorychip.fill", peek::memory_pressure(0.96, Critical), Critical),
        alert("cpu-warning", "cpu", peek::app_cpu("Safari", SAFARI, 0.14), Warning),
        alert("cpu-serious", "cpu", peek::app_cpu("Safari", SAFARI, 0.58), Serious),
        alert("growth", "chart.line.uptrend.xyaxis", peek::app_growth("Safari", SAFARI, 1_288_490_189), Warning),
        alert("saturated", "gauge.with.dots.needle.100percent", peek::cpu_saturated(0.94), Warning),
        alert("hot", "thermometer.high", peek::hot(97.0, false), Warning),
        alert("thermal-serious", "thermometer.high", peek::hot(104.0, false), Serious),
        alert("thermal-critical", "thermometer.high", peek::hot(112.0, false), Critical),
        alert("disk-warning", "internaldrive", peek::disk_low(48 * GB, 533 * GB), Warning),
        alert("disk-serious", "internaldrive", peek::disk_low(12 * GB, 400 * GB), Serious),
        charger("charger-time", peek::charger(45, true, Some(70))),
        charger("charger-charging", peek::charger(45, true, None)),
        charger("charger-plugged", peek::charger(100, false, None)),
    ]
}

/// The notch as the calendar of this month and the twelve after (their titles and Hijri month
/// starts differ), and fed the worst data it can be: extreme readings, many long-named apps, none,
/// and the peeks with the longest words. Saved beside `window_path`.
fn save_notch_cases(window_path: &str) {
    use super::notch::Worst;
    let save = |name: &str, view: Option<Retained<CanvasView>>| {
        if let Some(view) = view {
            save_view(&view, &window_path.replace("window.png", &format!("{name}.png")));
        }
    };
    for offset in 0..=12 {
        let name = if offset == 0 { "notch-calendar".to_owned() } else { format!("notch-calendar-{offset}") };
        save(&name, with(|app| super::notch::snapshot_calendar_view(app, offset)).flatten());
    }
    with(super::notch::snapshot_done);
    for (name, case) in [("notch-worst", Worst::Readings), ("notch-worst-low", Worst::ReadingsLow), ("notch-quit-worst", Worst::Quit), ("notch-quit-empty", Worst::QuitEmpty)] {
        save(name, with(|app| super::notch::snapshot_worst_view(app, case)).flatten());
        with(super::notch::snapshot_done);
    }
    for (name, peek) in worst_peek_samples() {
        save(&format!("notch-peek-worst-{name}"), with(|app| super::notch::snapshot_peek_view(app, peek)).flatten());
    }
    with(super::notch::snapshot_done);
}

/// The peeks with the longest words and figures there can be.
fn worst_peek_samples() -> Vec<(&'static str, Peek)> {
    use crate::store::peek;
    use palm_core::insights::Severity::{Serious, Warning};
    let now = palm_core::sys::now();
    let code = Some("/Applications/Safari.app");
    let name = "Microsoft Visual Studio Code - Insiders";
    vec![
        ("cpu", Peek::new("cpu", peek::app_cpu(name, code, 0.999), Serious, PeekTarget::Alert("cpu".into(), None), now)),
        ("growth", Peek::new("chart.line.uptrend.xyaxis", peek::app_growth(name, code, 13_250_000_000), Warning, PeekTarget::Alert("growth".into(), None), now)),
    ]
}

/// A menu with a divider, a disabled item and the keyboard on one item, and a tooltip.
fn overlay_samples() -> Vec<(&'static str, Box<dyn Fn() -> super::overlay::Overlay>)> {
    use super::overlay::{MenuEntry, Overlay};
    use crate::ui::ctx::action;
    use crate::ui::geom::Rect;
    let entry = |title: &str, enabled: bool| MenuEntry { title: title.into(), action: enabled.then(|| action(|_| {})), checked: false };
    vec![
        (
            "menu",
            Box::new(move || Overlay::Menu {
                entries: vec![entry("Quit", true), entry("Force Quit", true), entry("", false), entry("Suspend", false), entry("", false), entry("Show in Finder", true), entry("Copy Name", true)],
                at: Point::new(420.0, 160.0),
                keyed: Some(1),
                min_w: 0.0,
                anchor: None,
            }),
        ),
        ("tooltip", Box::new(|| Overlay::Tip { text: "Bytes read from all disks".into(), anchor: Rect::new(560.0, 220.0, 120.0, 36.0), region: 0 })),
    ]
}

/// The whole window as a picture, then again under each menu and tooltip Palm draws.
fn save_window(view: &NSView, window_path: &str) {
    view.displayIfNeeded();
    if let Some(rep) = view.bitmapImageRepForCachingDisplayInRect(view.bounds()) {
        view.cacheDisplayInRect_toBitmapImageRep(view.bounds(), &rep);
        write_png(&rep, window_path);
    }
    if let Some(report) = crate::ui::guides::report("sidebar") {
        std::fs::write(window_path.replace("window.png", "sidebar.guides.txt"), report).ok();
    }
    if let Some(tips) = crate::ui::guides::report_tips("sidebar") {
        std::fs::write(window_path.replace("window.png", "sidebar.tips.txt"), tips).ok();
    }
    // The window again under a menu, and under a tooltip, as Palm draws them.
    for (name, open) in overlay_samples() {
        with(|app| {
            app.overlay = open();
            app.place_overlay();
        });
        view.setNeedsDisplay(true);
        view.displayIfNeeded();
        if let Some(rep) = view.bitmapImageRepForCachingDisplayInRect(view.bounds()) {
            view.cacheDisplayInRect_toBitmapImageRep(view.bounds(), &rep);
            write_png(&rep, &window_path.replace("window.png", &format!("{name}.png")));
        }
    }
}

/// A view drawn as it is, saved as a PNG.
fn save_view(view: &NSView, path: &str) {
    view.displayIfNeeded();
    if let Some(rep) = view.bitmapImageRepForCachingDisplayInRect(view.bounds()) {
        view.cacheDisplayInRect_toBitmapImageRep(view.bounds(), &rep);
        write_png(&rep, path);
    }
}

fn write_png(rep: &NSBitmapImageRep, path: &str) {
    if let Some(data) = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) } {
        std::fs::write(path, data.to_vec()).ok();
    }
}
