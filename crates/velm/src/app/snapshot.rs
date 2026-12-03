//! Development aid, debug builds only: `velm --snapshot <folder> [--size 1180x900]
//! [--only overview,cpu] [--wait 10] [--range 1m] [--mouse 600,300] [--theme light]
//! [--font kinky,condensed,300,italic,ligatures,cv01] [--gallery] [--guides]`
//! saves every page (or the ones named) as a PNG, at that window size, once it has been measuring
//! for that many seconds; with the pages' charts over that range, in that Geist theme and style
//! of OpenMono, and the pointer resting at that point of the page. The menu bar item and the whole
//! window (also under a sample menu and tooltip) are saved too, then Velm quits. With `--guides`,
//! each picture carries a red line at every element's edge, and its list is saved beside it (see
//! `ui::guides`).

use super::delegate::arg;
use super::{dispatch_after, post, with, App};
use crate::store::ChartRange;
use crate::ui::canvas::{CanvasView, Surface};
use crate::ui::geom::Point;
use objc2::rc::Retained;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
use objc2_foundation::{NSDictionary, NSSize};
use std::cell::{Cell, RefCell};
use velm_core::link::PageId as Page;

thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static MOUSE: Cell<Option<Point>> = const { Cell::new(None) };
    /// Pages waiting to be saved, with the app free: drawing calls back into it.
    static PENDING: RefCell<Vec<(Retained<CanvasView>, Retained<NSBitmapImageRep>, String)>> = const { RefCell::new(Vec::new()) };
}

/// Whether this launch is saving snapshots: the page canvas then keeps the window's full height.
pub(super) fn active() -> bool {
    ACTIVE.with(Cell::get)
}

/// `--font kinky,condensed,300,italic,ligatures,cv01`: a family, a width, the weight of ordinary
/// text, `italic`, `ligatures` and alternate letters by tag, each optional and in any order.
fn font_arg(style: &mut crate::ui::font::Style, spec: &str) {
    use crate::ui::font::{Family, Width, ALTERNATES, WEIGHTS};
    for part in spec.split(',') {
        if let Some(family) = Family::parse(part) {
            style.family = family;
        } else if let Some(w) = Width::parse(part) {
            style.width = w;
        } else if let Some(w) = WEIGHTS.iter().find(|w| w.0.to_string() == part) {
            style.weight = w.0;
        } else if let Some(i) = ALTERNATES.iter().position(|a| a.0 == part) {
            style.alternates[i] = true;
        } else if part == "italic" {
            style.italic = true;
        } else if part == "ligatures" {
            style.ligatures = true;
        }
    }
}

/// Sets up the snapshots `args` ask for, if any. Debug builds only.
pub(super) fn start(app: &mut App, args: &[String]) {
    if !cfg!(debug_assertions) {
        return;
    }
    let Some(dir) = arg(args, "--snapshot").map(str::to_owned) else { return };
    app.store.refresh_sleep_log(true);
    app.store.refresh_background_items(true);
    crate::pages::mole::refresh(app);
    let size = arg(args, "--size")
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?))
        })
        .unwrap_or((1180.0, 900.0));
    let only: Option<Vec<Page>> = arg(args, "--only").map(|s| s.split(',').filter_map(Page::parse).collect());
    let wait = arg(args, "--wait").and_then(|s| s.parse::<f64>().ok()).unwrap_or(10.0);
    // `--theme light|dark` and `--font` (`font_arg`) draw light or dark, in that style of
    // OpenMono, for this run only; nothing is saved.
    if let Some(t) = arg(args, "--theme") {
        app.store.settings.theme = if t == "light" { crate::settings::ThemeChoice::Light } else { crate::settings::ThemeChoice::Dark };
    }
    if let Some(f) = arg(args, "--font") {
        font_arg(&mut app.store.settings.font, f);
    }
    app.apply_appearance();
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
    ACTIVE.with(|s| s.set(true));
    // Read as if the window were open from the start, even with `--hidden`: a page's own
    // readings (agents, each app's traffic, every sensor) are taken only while it is on show.
    app.store.set_window_visible(true);
    if args.iter().any(|a| a == "--guides") {
        crate::ui::guides::enable();
    }
    if args.iter().any(|a| a == "--gallery") {
        crate::pages::gallery::enable();
    }
    // The window opened, and each page drawn, now and again shortly before saving, so what its
    // pages read in the background (the Battery page's apps and sleep blockers) is in by the
    // time it is saved. A launch with `--hidden` has no window to draw in until then, and some
    // of it can only start once the readings it sums are in.
    for at in [2.0, (wait - 3.0).max(2.5)] {
        let only = only.clone();
        dispatch_after(at, move || {
            post(move |app| {
                app.open_for_snapshot(size);
                for p in pages(app, only.as_deref()) {
                    app.store.go(p);
                    app.refresh();
                }
            })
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
        let _ = std::fs::create_dir_all(dir);
        // The menu bar item, at its real size, for both menu bar shades.
        for (name, dark) in [("status-dark", true), ("status-light", false)] {
            let img = crate::status::image(&crate::status::look(&self.store, dark));
            if let Some(rep) = img.TIFFRepresentation().and_then(|tiff| NSBitmapImageRep::imageRepWithData(&tiff)) {
                write_png(&rep, &format!("{dir}/{name}.png"));
            }
        }
        self.open_for_snapshot(size);
        for p in pages(self, only) {
            self.store.go(p);
            self.refresh();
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
                    let _ = std::fs::write(path.replace(".png", ".guides.txt"), report);
                }
                if let Some(tips) = crate::ui::guides::report_tips("page") {
                    let _ = std::fs::write(path.replace(".png", ".tips.txt"), tips);
                }
            }
            // The whole window too, sidebar and all, on the last page saved.
            let content = with(|app| app.window.as_ref().and_then(|w| w.window.contentView())).flatten();
            if let Some(view) = content {
                view.displayIfNeeded();
                if let Some(rep) = view.bitmapImageRepForCachingDisplayInRect(view.bounds()) {
                    view.cacheDisplayInRect_toBitmapImageRep(view.bounds(), &rep);
                    write_png(&rep, &window_path);
                }
                if let Some(report) = crate::ui::guides::report("sidebar") {
                    let _ = std::fs::write(window_path.replace("window.png", "sidebar.guides.txt"), report);
                }
                if let Some(tips) = crate::ui::guides::report_tips("sidebar") {
                    let _ = std::fs::write(window_path.replace("window.png", "sidebar.tips.txt"), tips);
                }
                // The window again under a menu, and under a tooltip, as Velm draws them.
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
            }),
        ),
        ("tooltip", Box::new(|| Overlay::Tip { text: "Bytes read from all disks".into(), anchor: Rect::new(560.0, 220.0, 120.0, 36.0), region: 0 })),
    ]
}

fn write_png(rep: &NSBitmapImageRep, path: &str) {
    if let Some(data) = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) } {
        let _ = std::fs::write(path, data.to_vec());
    }
}
