//! Pieces several pages share: how heavy a load is, app icons, the busiest-apps list, and the
//! rows, heads and breakdowns their tables are made of.

use crate::app::App;
use crate::store::{AppMetric, ChartRange};
use crate::ui::ctx::{action, id, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{self, line_height, Align, Truncate};
use crate::ui::chart::load_color;
use crate::ui::theme::{ds, icon, metrics, size, subject, Color, Hue, Typo};
use crate::ui::widgets::{self, list_row, name_and_aside, quiet_row, rule, segments_at_right, sort_head, sort_head_right, Block};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSImage, NSWorkspace};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;
use std::collections::HashMap;
use velm_core::link::PageId as Page;
use velm_core::models::{AppGroup, Snapshot};

// MARK: Load

pub fn cpu_capacity(s: &Snapshot) -> f64 {
    s.cpu.core_count() as f64 * 100.0
}

/// Puts `item` in the set, or takes it out when it is there: what a click on something that
/// opens and closes does.
pub fn flip<T: Eq + std::hash::Hash>(set: &mut std::collections::HashSet<T>, item: T) {
    if !set.remove(&item) {
        set.insert(item);
    }
}

/// A share of the Mac, always with two decimals.
pub fn percent_text(share: f64) -> String {
    format!("{:.2}%", if share.is_finite() { share.max(0.0) } else { 0.0 })
}

/// Too small to show, or not known.
pub fn is_idle(share: f64) -> bool {
    share.is_nan() || share < 0.005
}

/// What a full meter of an app's figure stands for.
#[derive(Clone, Copy)]
enum Scale {
    /// A share of something the Mac has (its cores, its memory), shown as a load: amber, then
    /// red, past the load thresholds.
    Share(fn(&Snapshot) -> f64),
    /// A rate against the busiest app's, and at least this much: only some of the traffic can be
    /// put down to an app, so the meters compare the apps with one another, in their hue.
    Busiest(f64),
}

/// Everything a list needs to know of a figure, one arm a figure, with no catch-all: a new one
/// says here what its meter measures against and what hue it takes, and borrows no other's.
fn spec(metric: AppMetric) -> (Hue, Scale) {
    match metric {
        AppMetric::Cpu => (subject::CPU, Scale::Share(cpu_capacity)),
        AppMetric::Gpu => (subject::GPU, Scale::Share(|_| 100.0)),
        AppMetric::Memory => (subject::MEMORY, Scale::Share(|s| s.memory.total.max(1) as f64)),
        AppMetric::Power => (subject::POWER, Scale::Busiest(0.5)),
        AppMetric::Disk => (subject::DISK, Scale::Busiest(64.0 * 1024.0)),
        AppMetric::Network => (subject::NETWORK, Scale::Busiest(16.0 * 1024.0)),
    }
}

/// What a full meter of an app's figure stands for, in this snapshot.
pub fn full(column: AppMetric, s: &Snapshot) -> f64 {
    match spec(column).1 {
        Scale::Share(whole) => whole(s),
        Scale::Busiest(least) => s.processes.apps.iter().map(|a| column.value(a)).fold(0.0, f64::max).max(least),
    }
}

/// The hue an app's figure is drawn in: its subject's.
pub fn hue(metric: AppMetric) -> Hue {
    spec(metric).0
}

/// One of an app's figures as a list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub text: String,
    pub fraction: f64,
    pub active: bool,
    pub color: Color,
}

impl Figure {
    /// A share of a whole (`fraction`, 0 to 1) as a load: quiet when it reads as nothing, else lit
    /// to its share in `normal`'s hue, turning amber then red past the load thresholds.
    pub fn load(text: String, fraction: f64, normal: Color) -> Figure {
        let idle = is_idle(fraction * 100.0);
        Figure { text, fraction: if idle { 0.0 } else { fraction }, active: !idle, color: load_color(normal, fraction) }
    }

    /// A reading with a meter in one colour: lit to `fraction` of the whole, at least a tick and
    /// at most the whole, while `active`; dark otherwise.
    pub fn steady(text: String, fraction: f64, active: bool, color: Color) -> Figure {
        Figure { text, fraction: if active { fraction.clamp(0.01, 1.0) } else { 0.0 }, active, color }
    }
}

pub fn figure(app: &AppGroup, column: AppMetric, s: &Snapshot) -> Figure {
    let fraction = (column.value(app) / full(column, s)).min(1.0);
    let share = fraction * 100.0;
    if matches!(spec(column).1, Scale::Busiest(_)) {
        // One app doing all of the traffic is no cause for alarm: a rate's meter keeps its hue.
        let active = column.value(app) >= column.floor();
        return Figure { text: column.text(app), fraction: if active { fraction } else { 0.0 }, active, color: hue(column).main };
    }
    Figure::load(percent_text(share), fraction, hue(column).main)
}

/// Two apps in the order of their names, ignoring case, then of their ids: without making a
/// lowercase copy of each name, as a sort compares the same rows many times.
pub fn by_name(a: &AppGroup, b: &AppGroup) -> std::cmp::Ordering {
    fn lower(s: &str) -> impl Iterator<Item = char> + '_ {
        s.chars().flat_map(char::to_lowercase)
    }
    lower(&a.name).cmp(lower(&b.name)).then_with(|| a.id.cmp(&b.id))
}

/// The figure a list sorts by, rounded to what it shows: rows that read the same are a tie.
/// `scale` is the column's `full`, found once for the whole list.
pub fn rank(app: &AppGroup, column: AppMetric, scale: f64) -> f64 {
    (column.value(app) / scale * 10_000.0).round()
}

/// A tooltip that repeats a name only when the name is cut short where it is drawn: one that
/// says what the row already says in full is noise. Call right after the row's `hit`.
pub fn tip_if_cut(ui: &mut Ui, text: &str, typo: Typo, room: f64) {
    if ui.p.text_width(text, typo) > room {
        ui.tip(text);
    }
}

pub const COLUMNS: [AppMetric; 3] = [AppMetric::Cpu, AppMetric::Gpu, AppMetric::Memory];
pub const TICKS: usize = 16;
/// A tick's height: the capitals of the `label-14` figure beside it, so a row's meter and figure
/// share one top and one baseline.
pub const TICK_H: f64 = 10.0;
pub const METER_W: f64 = TICKS as f64 * 2.0 + (TICKS - 1) as f64 * 2.0;
/// Room for a figure: a share ("100.00%") or a rate ("816 KB/s") at `label-14`.
pub const VALUE_W: f64 = 68.0;
pub const METER_GAP: f64 = size::GAP_QUARTER;
pub const COLUMN_W: f64 = METER_W + METER_GAP + VALUE_W;
pub const COLUMN_GAP: f64 = size::GAP;

pub fn column_title(c: AppMetric) -> &'static str {
    if c == AppMetric::Memory { "Memory" } else { c.label() }
}

/// The colour of a meter's unlit ticks: the gray alpha Geist leaves a meter's empty track in, so
/// it sits as quietly on either theme.
pub const TRACK: Color = ds::GRAY_ALPHA_400;

/// A meter of discrete ticks: as many lit as the share they stand for.
pub fn tick_meter(ui: &Ui, fraction: f64, color: Color, x: f64, cy: f64, alpha: f64) {
    let lit = if fraction <= 0.0 { 0 } else { (fraction.min(1.0) * TICKS as f64).ceil() as usize }.min(TICKS);
    let tick = |i: usize| Rect::new(x + i as f64 * 4.0, cy - TICK_H / 2.0, 2.0, TICK_H);
    let _whole = crate::ui::guides::note_whole(Rect::new(x, cy - TICK_H / 2.0, METER_W, TICK_H), "meter");
    ui.p.fill_rounds((0..lit).map(tick), 1.0, color.alpha(alpha));
    ui.p.fill_rounds((lit..TICKS).map(tick), 1.0, TRACK.alpha(alpha));
}

/// A figure's column: its share, then its tick meter. The share is right-aligned against the
/// meter, so a short figure sits a fixed gap from its own meter and the room it doesn't use falls
/// at the column's left, not between the two. An idle figure is gray 700, Geist's step for what
/// has nothing to show, beside a dimmed meter.
pub fn figure_cell(ui: &Ui, f: &Figure, x: f64, cy: f64, typo: Typo) {
    let h = line_height(typo);
    ui.p.text_in(&f.text, typo, if f.active { ds::GRAY_1000 } else { ds::GRAY_700 }, Rect::new(x, cy - h / 2.0, VALUE_W, h), Align::Right, Truncate::Tail);
    tick_meter(ui, f.fraction, f.color, x + VALUE_W + METER_GAP, cy, if f.active { 1.0 } else { 0.35 });
}

/// Two trails added reading by reading, for a line of a total such as both directions of traffic.
pub fn sum(a: Vec<f64>, b: Vec<f64>) -> Vec<f64> {
    a.iter().zip(b.iter()).map(|(x, y)| x + y).collect()
}

// MARK: Icons

thread_local! {
    /// Each app's icon at each size it is drawn, as one small bitmap.
    static ICONS: RefCell<HashMap<(String, u64), Option<Retained<NSImage>>>> = RefCell::new(HashMap::new());
}

/// The bundle's own icon, or None when it has none and Finder would show a blank placeholder.
pub fn bundle_icon(path: &str, points: f64) -> Option<Retained<NSImage>> {
    let key = (path.to_string(), points.to_bits());
    if let Some(i) = ICONS.with(|c| c.borrow().get(&key).cloned()) {
        return i;
    }
    let info = velm_core::cf::read_plist_dict(&format!("{path}/Contents/Info.plist"));
    let has = info.is_some_and(|i| i.contains_key("CFBundleIconFile") || i.contains_key("CFBundleIconName") || i.contains_key("CFBundleIcons"));
    // The workspace's icon, which is what Finder shows (an asset catalog's, a custom one), kept
    // as one bitmap at the size it is drawn rather than every size it holds, up to 1024 pixels.
    let image = has.then(|| {
        let full = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path));
        small_icon(&full, points).unwrap_or(full)
    });
    ICONS.with(|c| c.borrow_mut().insert(key, image.clone()));
    image
}

/// An icon as one bitmap of `points` at Retina resolution: the rendition the icon itself would
/// pick at that size, which for a small size is often simpler artwork than the large one.
fn small_icon(full: &NSImage, points: f64) -> Option<Retained<NSImage>> {
    use objc2_app_kit::NSAffineTransformNSAppKitAdditions;
    let pixels = (points * 2.0).round().max(1.0) as isize;
    let rep = crate::ui::paint::bitmap(pixels, pixels, None, |ctx| {
        ctx.setImageInterpolation(objc2_app_kit::NSImageInterpolation::High);
        // Drawn as a Retina screen would: points scaled to pixels, so the icon picks its 2x rendition.
        let transform = objc2_foundation::NSAffineTransform::transform();
        transform.scaleBy(2.0);
        transform.concat();
        let r = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(points, points));
        full.drawInRect_fromRect_operation_fraction(r, NSRect::ZERO, objc2_app_kit::NSCompositingOperation::Copy, 1.0);
    })?;
    rep.setSize(NSSize::new(points, points));
    let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(points, points));
    image.addRepresentation(&rep);
    Some(image)
}

/// An app's icon; background services and icon-less helpers get a quiet glyph instead, drawn as
/// an icon of the same size so its box is a bundle icon's box (`placeholder_icon`).
pub fn app_icon(ui: &Ui, bundle: Option<&str>, x: f64, cy: f64, size: f64) {
    if let Some(img) = bundle.and_then(|b| bundle_icon(b, size)).or_else(|| placeholder_icon(size)) {
        ui.p.image(&img, Rect::new(x, cy - size / 2.0, size, size), 1.0);
    }
}

thread_local! {
    /// The glyph for an app without an icon, at each size and in each theme it is drawn in.
    static PLACEHOLDERS: RefCell<HashMap<(u64, bool), Option<Retained<NSImage>>>> = RefCell::new(HashMap::new());
}

/// The quiet glyph standing in for an app's icon, as one bitmap `points` across at Retina
/// resolution: a tile as big as the one inside a bundle's icon (824 of its 1,024 points, rounded
/// as the tile is) with the glyph as tall as the meters beside it, and the same clear margin
/// around it, so it lines up with real icons as one of them would.
fn placeholder_icon(points: f64) -> Option<Retained<NSImage>> {
    let key = (points.to_bits(), crate::ui::theme::is_dark());
    if let Some(i) = PLACEHOLDERS.with(|c| c.borrow().get(&key).cloned()) {
        return i;
    }
    let size = NSSize::new(points, points);
    let pixels = (points * 2.0).round().max(1.0) as isize;
    let image = crate::ui::paint::bitmap(pixels, pixels, Some(size), |_| {
        let p = crate::ui::paint::Painter::new(false);
        let s = (points * 0.8).round();
        let r = Rect::new((points - s) / 2.0, (points - s) / 2.0, s, s);
        let radius = (s * 0.225).round();
        p.fill_round(r, radius, ds::GRAY_100);
        p.stroke_round(r, radius, ds::GRAY_400, 1.0);
        p.symbol("gearshape.fill", points / 2.0, ds::GRAY_900, Point::new(r.mid_x(), r.mid_y()));
    })
    .map(|rep| {
        let image = NSImage::initWithSize(NSImage::alloc(), size);
        image.addRepresentation(&rep);
        image
    });
    PLACEHOLDERS.with(|c| c.borrow_mut().insert(key, image.clone()));
    image
}

// MARK: Top apps

/// The apps using the most of one thing, busiest first. While the pointer is over the list
/// (`area`), the order holds still so a row does not move out from under it. `by_share` ranks
/// by the share of the Mac as a `figure` shows it, and leaves out apps that show as idle.
pub fn pick_top<'a>(app: &'a App, ui: &mut Ui, key: &str, metric: AppMetric, count: usize, area: Rect, by_share: bool) -> Vec<&'a AppGroup> {
    let all = &app.store.snapshot.processes.apps;
    let hovering = ui.hovered(area);
    let k = id(key);
    let held = if hovering { ui.state.held_order.get(&k).cloned() } else { None };
    let mut shown: Vec<&AppGroup> = Vec::new();
    if let Some(order) = &held {
        shown = order.iter().filter_map(|i| all.iter().find(|a| &a.id == i)).collect();
    }
    if shown.is_empty() && by_share {
        // Rounded to what the rows show, so rows that read the same tie and fall back to name.
        // The scale is found once: for some figures it is the busiest app, a pass over them all.
        let scale = full(metric, &app.store.snapshot);
        let mut ranked: Vec<(&AppGroup, f64)> = all.iter().map(|a| (a, rank(a, metric, scale))).filter(|(_, r)| *r > 0.0).collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| by_name(a.0, b.0)));
        shown = ranked.into_iter().take(count).map(|r| r.0).collect();
    } else if shown.is_empty() {
        let mut list: Vec<(&AppGroup, f64, String)> =
            all.iter().map(|a| (a, metric.value(a), metric.text(a))).filter(|(_, v, _)| *v >= metric.floor()).collect();
        list.sort_by(|a, b| {
            if a.2 != b.2 {
                return b.1.total_cmp(&a.1);
            }
            by_name(a.0, b.0)
        });
        shown = list.into_iter().take(count).map(|l| l.0).collect();
    }
    if !ui.dry() {
        if hovering {
            ui.state.held_order.insert(k, shown.iter().map(|a| a.id.clone()).collect());
        } else {
            ui.state.held_order.remove(&k);
        }
    }
    shown
}

/// What a list says when no app is using any of this.
pub fn empty_text(app: &App, metric: AppMetric) -> String {
    let store = &app.store;
    if !store.has_data {
        return "Waiting for the first reading".into();
    }
    if metric == AppMetric::Network && !store.app_traffic.ready() {
        // Per-app traffic is a difference between polls, and needs a few before it is trusted.
        let (so_far, needed) = store.app_traffic.progress();
        return format!("Measuring each app's traffic ({so_far} of {needed} readings)");
    }
    metric.empty_text().into()
}

/// The apps using the most of one thing, as the Apps page lists them: icon, name, and the
/// figure as a tick meter with its share of the Mac. A row opens the app on the Apps page.
pub fn app_list(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, count: usize, x: f64, y: f64, w: f64) -> f64 {
    let shown = pick_top(app, ui, key, metric, count, Rect::new(x - 8.0, y, w + 16.0, count as f64 * metrics::LIST_PITCH), true);
    if shown.is_empty() {
        return quiet_row(ui, &empty_text(app, metric), x, y, w);
    }
    let s = &app.store.snapshot;
    rows(ui, shown, y, |ui, a, cy| app_row(app, ui, key, &a.id, a.bundle_path.as_deref(), &a.name, &[figure(a, metric, s)], None, x, cy, w))
}

/// An app's row on the app lists' grid: its icon, its name, and its figures as tick meters in
/// the figure columns. While the app runs, clicking the row opens it on the Apps page. `tip`
/// says more on hover; without one, the name does when it is cut short.
pub fn app_row(app: &App, ui: &mut Ui, key: &str, app_id: &str, bundle: Option<&str>, name: &str, figures: &[Figure], tip: Option<&str>, x: f64, y: f64, w: f64) {
    let aid = app_id.to_string();
    let click = app.store.app(app_id).is_some().then(|| action(move |app: &mut App| app.store.reveal_app(&aid)));
    let cells = figures.iter().cloned().map(Cell::Figure).collect();
    table_row(ui, Row { key: format!("{key}.{app_id}"), lead: Lead::App(bundle), name, cells, tip: tip.map(str::to_owned), click, ..Default::default() }, x, y, w);
}

// MARK: Rows

/// What leads a table row, before its name.
#[derive(Clone, Copy, Debug)]
pub enum Lead<'a> {
    /// An app's icon, from its bundle; a quiet glyph when it has none.
    App(Option<&'a str>),
    /// A symbol for what the row is.
    Symbol(&'a str),
    /// Nothing: the name starts at the row's edge. A breakdown's rows, and readings of a
    /// condition, need no mark before their names; each row's meter, lit in its part's colour or
    /// its state's, is already its key.
    Bare,
}

impl Lead<'_> {
    /// The box an icon or symbol is centred in at a row's leading edge: an app icon's 20 points,
    /// so a table mixing icons and symbols keeps one edge for its names.
    pub const BOX: f64 = 20.0;

    /// How far in from the row's edge its name starts: past the box, or at the edge when nothing
    /// leads it, in line with the table's heading.
    pub fn name_inset(&self) -> f64 {
        match self {
            Lead::Bare => 0.0,
            _ => Self::BOX + 10.0,
        }
    }

    /// Draws the lead in its box at the row's edge, centred on `mid`.
    pub fn draw(&self, ui: &Ui, x: f64, mid: f64) {
        let centre = Point::new(x + Self::BOX / 2.0, mid);
        match *self {
            Lead::App(bundle) => app_icon(ui, bundle, x, mid, Self::BOX),
            Lead::Symbol(s) => ui.p.symbol(s, icon::SIZE, ds::GRAY_900, centre),
            Lead::Bare => {}
        }
    }
}

/// A column at a row's trailing edge.
#[derive(Clone, Debug)]
pub enum Cell {
    /// A figure column: its tick meter, then the figure.
    Figure(Figure),
    /// Words or a figure on their own, right-aligned in a column this wide.
    Text(String, Color, f64),
}

impl Cell {
    pub fn width(&self) -> f64 {
        match self {
            Cell::Figure(_) => COLUMN_W,
            Cell::Text(_, _, w) => *w,
        }
    }
}

/// The room cells take, `gap` between each.
pub fn cells_width(cells: &[Cell], gap: f64) -> f64 {
    cells.iter().map(Cell::width).sum::<f64>() + gap * cells.len().saturating_sub(1) as f64
}

/// Where `n` figure columns begin, ending at the right edge of `x + w`.
pub fn figures_x(x: f64, w: f64, n: usize) -> f64 {
    x + w - (n as f64 * COLUMN_W + n.saturating_sub(1) as f64 * COLUMN_GAP)
}

/// Cells left to right from `x`, `gap` apart, in a row `h` tall at `y`, their figures in `typo`.
pub fn draw_cells(ui: &Ui, cells: &[Cell], x: f64, y: f64, h: f64, gap: f64, typo: Typo) {
    let mut cx = x;
    for c in cells {
        match c {
            Cell::Figure(f) => figure_cell(ui, f, cx, y + h / 2.0, typo),
            Cell::Text(text, _, _) if text.is_empty() => {}
            Cell::Text(text, ink, w) => {
                ui.p.text_in(text, typo, *ink, Rect::new(cx, y, *w, h), Align::Right, Truncate::Tail);
            }
        }
        cx += c.width() + gap;
    }
}

/// What something running costs, as two cells: its share of the whole processor, then its memory.
pub fn usage_cells(cpu_share: f64, memory: u64, ink: Color) -> Vec<Cell> {
    vec![Cell::Text(percent_text(cpu_share * 100.0), ink, USAGE_CPU_W), Cell::Text(velm_core::format::bytes(memory), ink, USAGE_MEMORY_W)]
}

const USAGE_CPU_W: f64 = 56.0;
/// The width of `usage_cells`' memory figure, the last of them.
pub const USAGE_MEMORY_W: f64 = 80.0;
/// The width of `usage_cells`, side by side.
pub const USAGE_W: f64 = USAGE_CPU_W + USAGE_MEMORY_W;

/// One row of a page's table: what leads it, its name and something quieter after it, and its
/// cells at the trailing edge, `trailing` in from it to leave room for controls the row's page
/// draws itself.
pub struct Row<'a> {
    pub key: String,
    pub lead: Lead<'a>,
    pub name: &'a str,
    pub name_ink: Color,
    pub aside: String,
    pub aside_ink: Color,
    pub cells: Vec<Cell>,
    pub gap: f64,
    pub trailing: f64,
    pub tip: Option<String>,
    pub click: Option<Action>,
    pub menu: Option<Action>,
}

impl Default for Row<'_> {
    fn default() -> Self {
        Row {
            key: String::new(),
            lead: Lead::App(None),
            name: "",
            name_ink: ds::GRAY_1000,
            aside: String::new(),
            aside_ink: ds::GRAY_900,
            cells: Vec::new(),
            gap: COLUMN_GAP,
            trailing: 0.0,
            tip: None,
            click: None,
            menu: None,
        }
    }
}

/// Draws a table row (see `Row`), `LIST_ROW` tall: it tints under the pointer when it does
/// something. On hover the name and aside say themselves in full when cut short, then the tip,
/// which says only what the row doesn't. Returns where its cells begin.
pub fn table_row(ui: &mut Ui, row: Row, x: f64, y: f64, w: f64) -> f64 {
    let rh = metrics::LIST_ROW;
    let mid = y + rh / 2.0;
    list_row(ui, &row.key, x, y, w, row.click);
    let name_x = x + row.lead.name_inset();
    let right = x + w - row.trailing;
    let cells_x = right - cells_width(&row.cells, row.gap);
    // A leading words cell is right-aligned in its column: the name and the aside may run on
    // until its words begin, not only to the column's edge.
    let slack = match row.cells.first() {
        Some(Cell::Text(text, _, cw)) => (cw - ui.p.text_width(text, Typo::LABEL_14)).max(0.0),
        _ => 0.0,
    };
    let room = if row.cells.is_empty() && row.trailing == 0.0 { right - name_x } else { cells_x + slack - name_x - COLUMN_GAP };
    let cut = widgets::cut_from_row(ui, row.name, &row.aside, room);
    match (cut, row.tip.filter(|t| !t.is_empty())) {
        (Some(c), Some(t)) => ui.tip(&format!("{c}\n{t}")),
        (Some(t), None) | (None, Some(t)) => ui.tip(&t),
        (None, None) => {}
    }
    if let Some(m) = row.menu {
        ui.menu(m);
    }
    row.lead.draw(ui, x, mid);
    name_and_aside(ui, row.name, row.name_ink, &row.aside, row.aside_ink, name_x, y, room);
    draw_cells(ui, &row.cells, cells_x, y, rh, row.gap, Typo::LABEL_14);
    cells_x
}

/// The head of a table of apps by their figures: "Name" over the names (at `name_x`), and each
/// figure's name over its column, sorting the table by it when clicked. With `name`, the names
/// sort it too: whether they do now, and how to make them. Returns `TABLE_HEAD_H`.
pub fn metric_heads(ui: &mut Ui, key: &str, name_x: f64, name: Option<(bool, Action)>, sorted: Option<AppMetric>, pick: impl Fn(AppMetric) -> Action, x: f64, y: f64, w: f64) -> f64 {
    let cols_x = figures_x(x, w, COLUMNS.len());
    match name {
        Some((by_name, click)) => {
            sort_head(ui, &format!("{key}.name"), "Name", by_name, true, name_x, y, click);
        }
        None => {
            ui.p.text_in("Name", Typo::LABEL_13, ds::GRAY_900, Rect::new(name_x, y, (cols_x - COLUMN_GAP - name_x).max(0.0), HEAD_ROW), Align::Left, Truncate::Tail);
        }
    }
    for (i, c) in COLUMNS.iter().enumerate() {
        // Ending where the column's meter ends, its one straight edge.
        sort_head_right(ui, &format!("{key}.{i}"), column_title(*c), sorted == Some(*c), false, cols_x + i as f64 * (COLUMN_W + COLUMN_GAP) + COLUMN_W, y, pick(*c));
    }
    rule(ui, x, y + 20.0 + 6.0, w);
    TABLE_HEAD_H
}

// MARK: Breakdowns

/// One row of a breakdown: what it is, how much, what that means on hover, and its share as a
/// figure column shows it, the meter lit in the part's colour as the row's key.
pub struct Kind {
    pub name: String,
    pub amount: String,
    pub tip: String,
    pub figure: Figure,
}

impl Kind {
    pub fn new(name: impl Into<String>, amount: impl Into<String>, tip: impl Into<String>, figure: Figure) -> Kind {
        Kind { name: name.into(), amount: amount.into(), tip: tip.into(), figure }
    }

    /// A kind that is a share of a whole: its figure the share, lit in the kind's colour.
    pub fn share(name: &str, amount: String, tip: impl Into<String>, color: Color, part: f64, whole: f64) -> Kind {
        let fraction = (part / whole).min(1.0);
        Kind::new(name, amount, tip, Figure { text: percent_text(fraction * 100.0), fraction, active: part > 0.0, color })
    }
}

/// A breakdown as a table: its head, then each kind as a row, or `empty`
/// quietly when there are none. Given `whole`, the parts follow as one long tick meter in a row
/// of their own (see `tick_strip`). Returns the height.
pub fn kind_table(ui: &mut Ui, key: &str, title: &str, right: Option<&str>, empty: &str, kinds: &[Kind], whole: Option<&[(f64, Color)]>, x: f64, y: f64, w: f64) -> f64 {
    let head = table_head(ui, title, right, x, y, w);
    head + if kinds.is_empty() && !empty.is_empty() { quiet_row(ui, empty, x, y + head, w) } else { kind_rows(ui, key, kinds, whole, x, y + head, w) }
}

/// `kind_table` without its head.
pub fn kind_rows(ui: &mut Ui, key: &str, kinds: &[Kind], whole: Option<&[(f64, Color)]>, x: f64, y: f64, w: f64) -> f64 {
    // Each kind: its dot (hollow when it has none), the name, the amount, then its share.
    let mut h = rows(ui, kinds, y, |ui, k, ry| {
        let cells = vec![Cell::Text(k.amount.clone(), ds::GRAY_900, 110.0), Cell::Figure(k.figure.clone())];
        table_row(ui, Row { key: format!("{key}.{}", k.name), lead: Lead::Bare, name: &k.name, cells, tip: Some(k.tip.clone()), ..Default::default() }, x, ry, w);
    });
    if let Some(parts) = whole {
        // Level with the next row of the app list beside it.
        let top = y + h + if kinds.is_empty() { 0.0 } else { metrics::LIST_PITCH - metrics::LIST_ROW };
        tick_strip(ui, parts, x, top + metrics::LIST_ROW / 2.0, w);
        h = top + metrics::LIST_ROW - y;
    }
    h
}

/// A whole as one long tick meter across a column, centred on `mid`: each tick in the colour
/// of the part it falls in, in order, and what the parts leave over unlit.
pub fn tick_strip(ui: &Ui, parts: &[(f64, Color)], x: f64, mid: f64, w: f64) {
    if ui.dry() {
        return;
    }
    let _whole = crate::ui::guides::note_whole(Rect::new(x, mid - TICK_H / 2.0, w, TICK_H), "strip");
    // Flush with the column at both ends, the ticks about four points apart, each on a whole
    // device pixel so none of them blurs.
    let n = ((w + 2.0) / 4.0).round().max(2.0) as usize;
    let step = (w - 2.0) / (n - 1) as f64;
    let ends: Vec<f64> = parts
        .iter()
        .scan(0.0, |acc, p| {
            *acc += p.0;
            Some(*acc)
        })
        .collect();
    for i in 0..n {
        let at = (i as f64 + 0.5) / n as f64;
        let color = ends.iter().position(|e| at < *e).map_or(TRACK, |k| parts[k].1);
        ui.p.fill_round(Rect::new(x + (i as f64 * step * 2.0).round() / 2.0, mid - TICK_H / 2.0, 2.0, TICK_H), 1.0, color);
    }
}

// MARK: Tables

/// The height of a `table_head`.
/// Its names' middle then sits `LIST_PITCH` above the first row's, on the rows' own grid, so a
/// head lines up with the rows of a list beside it.
pub const TABLE_HEAD_H: f64 = HEAD_ROW + 6.0 + 1.0 + 5.0;

/// How many rows run about as long as `h`, so a list beside a column ends level with it.
pub fn rows_level_with(h: f64) -> usize {
    ((h + metrics::LIST_PITCH - metrics::LIST_ROW) / metrics::LIST_PITCH).round().max(0.0) as usize
}

/// A table's head, as the Apps page and the Overview draw it: quiet column names over a
/// hairline. `right` names the figure column of an `app_list`. Returns `TABLE_HEAD_H`.
pub fn table_head(ui: &Ui, left: &str, right: Option<&str>, x: f64, y: f64, w: f64) -> f64 {
    let h = HEAD_ROW;
    let typo = Typo::LABEL_13;
    let left_w = if right.is_some() { w - COLUMN_W - COLUMN_GAP } else { w };
    ui.p.text_in(left, typo, ds::GRAY_900, Rect::new(x, y, left_w.max(0.0), h), Align::Left, Truncate::Tail);
    if let Some(r) = right {
        // Ending where the figure column's meter ends, as the Apps page's heads do.
        ui.p.text_in(r, typo, ds::GRAY_900, Rect::new(x + w - COLUMN_W, y, COLUMN_W, h), Align::Right, Truncate::Tail);
    }
    rule(ui, x, y + h + 6.0, w);
    TABLE_HEAD_H
}

/// The row a table's column names are centred in, at the top of a `table_head`.
pub const HEAD_ROW: f64 = 20.0;

/// `table_head` with a figure quietly after the table's name, as the CPU page heads each kind
/// of core with its average. Returns the height, and the width of the name and figure.
pub fn table_head_with(ui: &Ui, name: &str, after: &str, right: Option<&str>, x: f64, y: f64, w: f64) -> (f64, f64) {
    let typo = Typo::LABEL_13;
    let nw = ui.p.text_width(name, typo);
    let full = ui.p.text_width(after, typo);
    let right = right.filter(|_| column_name_fits(nw, full, w));
    // The same size as the name, so centred in the head's row it shares the name's baseline.
    let aw = ui.p.text_in(after, typo, ds::GRAY_1000, Rect::new(x + nw + 8.0, y, full.min((w - nw - 8.0).max(0.0)), HEAD_ROW), Align::Left, Truncate::Tail);
    (table_head(ui, name, right, x, y, w), nw + 8.0 + aw)
}

/// Whether a figure column's name fits in a head beside the table's name (`name_w` wide) and the
/// figure after it (`after_w`). The name and its figure come first: a column name they would run
/// into is left out, as the rows' meters say what the column is.
pub fn column_name_fits(name_w: f64, after_w: f64, w: f64) -> bool {
    name_w + 8.0 + after_w <= w - COLUMN_W - COLUMN_GAP
}

/// A table's rows, one per item, `LIST_ROW` tall and `LIST_PITCH` apart; `row` draws one at
/// its y. Returns their height: none for no items.
pub fn rows<T>(ui: &mut Ui, items: impl IntoIterator<Item = T>, y: f64, mut row: impl FnMut(&mut Ui, T, f64)) -> f64 {
    let mut cy = y;
    for item in items {
        row(ui, item, cy);
        cy += metrics::LIST_PITCH;
    }
    if cy > y { cy - y - (metrics::LIST_PITCH - metrics::LIST_ROW) } else { 0.0 }
}

/// A whole table: its head, then a row per item (see `rows`), or `empty` quietly in their
/// place when there are none. Returns the height.
pub fn table<T>(ui: &mut Ui, title: &str, right: Option<&str>, empty: &str, items: impl IntoIterator<Item = T>, x: f64, y: f64, w: f64, row: impl FnMut(&mut Ui, T, f64)) -> f64 {
    let head = table_head(ui, title, right, x, y, w);
    let body = rows(ui, items, y + head, row);
    head + if body > 0.0 || empty.is_empty() { body } else { quiet_row(ui, empty, x, y + head, w) }
}

/// Blocks one under another, `SECTION_GAP` apart, an empty one leaving no gap. They are never
/// pushed down to the grid of a list beside them: the empty band that leaves reads as a
/// mistake, rows a little off the next column's don't. Returns the height.
pub fn table_stack(ui: &mut Ui, x: f64, y: f64, w: f64, blocks: &[Block]) -> f64 {
    let mut cy = y;
    for block in blocks {
        let top = if cy > y { cy + metrics::SECTION_GAP } else { cy };
        let h = block(ui, x, top, w);
        if h > 0.0 {
            cy = top + h;
        }
    }
    cy - y
}

/// Facts as a table on the app list's grid: each name quiet on the left, its value on the right.
pub fn fact_rows(ui: &mut Ui, title: &str, facts: &[(String, String)], x: f64, y: f64, w: f64) -> f64 {
    table(ui, title, None, "", facts, x, y, w, |ui, (name, value), cy| fact_row(ui, name, value, x, cy, w))
}

/// One fact of a `fact_table`: its name, its value, and on hover where the value comes from.
pub struct Fact {
    pub name: String,
    pub value: String,
    pub tip: String,
}

impl Fact {
    pub fn new(name: impl Into<String>, value: impl Into<String>, tip: impl Into<String>) -> Fact {
        Fact { name: name.into(), value: value.into(), tip: tip.into() }
    }
}

/// A menu entry that shows `path` in Finder.
pub fn reveal_entry(label: &str, path: &str) -> (String, Option<Action>) {
    let path = path.to_string();
    (label.into(), Some(action(move |_| crate::app::reveal_in_finder(&path))))
}

/// `fact_rows` whose rows each say on hover where their value comes from. Nothing, for no facts.
pub fn fact_table(ui: &mut Ui, key: &str, title: &str, facts: &[Fact], x: f64, y: f64, w: f64) -> f64 {
    if facts.is_empty() {
        return 0.0;
    }
    table(ui, title, None, "", facts, x, y, w, |ui, f, cy| {
        fact_row(ui, &f.name, &f.value, x, cy, w);
        if !f.tip.is_empty() {
            ui.hit(id(&format!("{key}.{}", f.name)), Rect::new(x, cy, w, metrics::LIST_ROW), None);
            ui.tip(&f.tip);
        }
    })
}

/// The tables under a page's top: `first` when there is one, then each section's facts under its
/// title (a section is its key, title and facts), flowing into two columns where they fit. A
/// section without facts is left out. Returns their height with the gap above, or 0 for none.
pub fn tables_below(ui: &mut Ui, x: f64, y: f64, w: f64, first: Option<Block>, sections: &[(&str, &str, Vec<Fact>)]) -> f64 {
    let tables: Vec<_> = sections.iter().map(|(key, title, facts)| move |ui: &mut Ui, x, y, w| fact_table(ui, key, title, facts, x, y, w)).collect();
    let blocks = first.into_iter().chain(tables.iter().map(|t| t as Block));
    let h = widgets::flow_columns(ui, x, y + metrics::SECTION_GAP, w, metrics::MIN_COLUMN, f64::INFINITY, blocks);
    if h > 0.0 { metrics::SECTION_GAP + h } else { 0.0 }
}

/// A fact's row: its name quiet on the left, its value on the right.
fn fact_row(ui: &mut Ui, name: &str, value: &str, x: f64, cy: f64, w: f64) {
    let rh = metrics::LIST_ROW;
    let nw = ui.p.text_width(name, Typo::LABEL_14).min(w * 0.4);
    ui.p.text_in(name, Typo::LABEL_14, ds::GRAY_900, Rect::new(x, cy, nw, rh), Align::Left, Truncate::Tail);
    let vx = x + nw + 16.0;
    ui.p.text_in(value, Typo::LABEL_14, ds::GRAY_1000, Rect::new(vx, cy, x + w - vx, rh), Align::Right, Truncate::Middle);
}

/// A supporting figure for the headline row: its name (`label-14`, secondary) over the figure
/// (`heading-24`), right-aligned to `x_right`, the figure standing on `baseline` and the name on
/// its own baseline the two lines' pitch above. Returns its width.
pub fn side_stat(ui: &mut Ui, label: &str, value: &str, tip: Option<&str>, x_right: f64, baseline: f64) -> f64 {
    let w = ui.p.text_width(label, STAT_LABEL).max(ui.p.text_width(value, STAT_VALUE));
    // As two lines stack: the name's line, a unit's gap, the figure's line.
    let pitch = line_height(STAT_LABEL) + size::UNIT + paint::baseline(STAT_VALUE) - paint::baseline(STAT_LABEL);
    let label_baseline = baseline - pitch;
    let column = Rect::new(x_right - w, label_baseline, w, 0.0);
    ui.p.text_at_baseline(label, STAT_LABEL, ds::GRAY_900, column, label_baseline, Align::Right, Truncate::Tail);
    ui.p.text_at_baseline(value, STAT_VALUE, ds::GRAY_1000, column, baseline, Align::Right, Truncate::Tail);
    if let Some(t) = tip {
        let top = label_baseline - paint::baseline(STAT_LABEL);
        let bottom = baseline - paint::baseline(STAT_VALUE) + line_height(STAT_VALUE);
        ui.hit(id(&format!("stat.{label}")), Rect::new(x_right - w, top, w, bottom - top), None);
        ui.tip(t);
    }
    w
}

/// A supporting figure's name and value: the same pair as an Overview tile's.
const STAT_LABEL: Typo = Typo::LABEL_14;
const STAT_VALUE: Typo = Typo::HEADING_24;

/// The range choices, as the same Geist switch Settings uses for a choice, ending at `x_right`.
/// Returns its width.
pub fn range_tabs(ui: &mut Ui, page: Page, ranges: &[ChartRange], x_right: f64, y: f64, current: ChartRange) -> f64 {
    let labels: Vec<String> = ranges.iter().map(|r| r.raw().to_string()).collect();
    let selected = ranges.iter().position(|r| *r == current).unwrap_or(0);
    let ranges = ranges.to_vec();
    segments_at_right(ui, &format!("tabs.{}", page.raw()), x_right, y + size::SMALL / 2.0, &labels, selected, move |i| {
        let range = ranges[i];
        action(move |app: &mut App| {
            app.store.ranges.insert(page, range);
        })
    })
}
