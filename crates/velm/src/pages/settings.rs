//! Settings: plain rows in two columns, laid out like Specs, read top to bottom. Every setting
//! is a form row (`ROW`); a block among them (the font's preview, the app icons, a grid of
//! checkboxes) keeps the space a row keeps round its control, so the rows run at one rhythm.
use crate::app::App;
use crate::settings::{MenuBarReading, Settings, ThemeChoice, ALERT_KINDS};
use crate::ui::ctx::{action, id, Action, Ui};
use crate::ui::geom::Rect;
use crate::ui::paint::{baseline, centred_baseline, line_height, Align, Truncate};
use crate::ui::theme::{ds, material, metrics, size, Color, Typo};
use crate::ui::widgets::{allow_link, button, button_width, card, checkbox, checkbox_width, fit_text, flow_columns, form_row as row, FORM_ROW as ROW, heading, page_title, rule, segments_at_right, select_at_right, toggle_at_right};
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use velm_core::format as fmt;

#[derive(Default)]
pub struct SettingsState {
    pub login_note: Option<String>,
}

thread_local! {
    /// The login item's status and when it was asked for.
    static LOGIN: std::cell::Cell<Option<(SMAppServiceStatus, f64)>> = const { std::cell::Cell::new(None) };
}

/// The login item's status. Asking is a round trip to a system service, milliseconds each time,
/// so the answer is kept for a few seconds instead of asked on every pass.
fn login_status() -> SMAppServiceStatus {
    let now = velm_core::sys::now();
    if let Some((s, at)) = LOGIN.with(|l| l.get()) && now - at < 5.0 {
        return s;
    }
    let s = unsafe { SMAppService::mainAppService().status() };
    LOGIN.with(|l| l.set(Some((s, now))));
    s
}

fn login_enabled() -> bool {
    let s = login_status();
    s == SMAppServiceStatus::Enabled || s == SMAppServiceStatus::RequiresApproval
}

fn login_needs_approval() -> bool {
    login_status() == SMAppServiceStatus::RequiresApproval
}

fn open_login_settings() {
    unsafe { SMAppService::openSystemSettingsLoginItems() };
}

/// Turns the login item on or off. Returns what went wrong, in plain words, if macOS refuses.
fn set_login(enabled: bool) -> Option<String> {
    let service = unsafe { SMAppService::mainAppService() };
    let result = unsafe { if enabled { service.registerAndReturnError() } else { service.unregisterAndReturnError() } };
    LOGIN.with(|l| l.set(None));
    result.err().map(|_| "macOS didn't allow that. Move Velm to the Applications folder and try again.".to_string())
}

/// A section of the settings: its heading (`heading-16`) over a divider, its rows straight
/// under it. Nothing is pushed down to line up with the column beside it: an empty band reads
/// as a mistake, a row a little off the next column's doesn't. Returns its height.
fn section(ui: &mut Ui, title: &str, x: f64, y: f64, w: f64) -> f64 {
    let h = heading(ui, title, None, x, y) + size::GAP_QUARTER;
    rule(ui, x, y + h, w);
    h + 1.0 + size::UNIT
}

/// A block among rows that isn't one: the space a row keeps round its control above and under
/// it, so it sits in the rows' rhythm. `draw` draws it at a y and returns its height.
fn among_rows(ui: &mut Ui, y: f64, draw: impl FnOnce(&mut Ui, f64) -> f64) -> f64 {
    let pad = (ROW - size::SMALL) / 2.0;
    pad + draw(ui, y + pad) + pad
}

/// Checkboxes in columns, each as wide as its widest label, a line of them to a row of the grid:
/// as few lines as fit across `w`, the boxes spread evenly over them (four in two lines go two
/// and two, never three and one), every line sharing the columns' edges. Returns the height.
fn checkbox_grid(ui: &mut Ui, key: &str, x: f64, y: f64, w: f64, labels: &[String], on: &[bool], enabled: bool, pick: impl Fn(usize) -> Action) -> f64 {
    let item: Vec<f64> = labels.iter().map(|l| checkbox_width(ui, l)).collect();
    let widths = |cols: usize| -> Vec<f64> { (0..cols).map(|c| item.iter().skip(c).step_by(cols).fold(0.0_f64, |a, b| a.max(*b))).collect() };
    let fits = |cols: usize| widths(cols).iter().sum::<f64>() + size::GAP * (cols - 1) as f64 <= w;
    let most = (1..=labels.len().max(1)).rev().find(|c| fits(*c)).unwrap_or(1);
    let cols = labels.len().max(1).div_ceil(labels.len().max(1).div_ceil(most));
    let mut starts = vec![x];
    for cw in widths(cols) {
        starts.push(starts[starts.len() - 1] + cw + size::GAP);
    }
    for (i, label) in labels.iter().enumerate() {
        let (line, col) = (i / cols, i % cols);
        let ly = y + line as f64 * ROW + (ROW - size::TINY) / 2.0;
        let checked = on.get(i).copied().unwrap_or(false);
        checkbox(ui, &format!("{key}.{i}"), starts[col], ly, label, checked, enabled, pick(i));
    }
    labels.len().div_ceil(cols) as f64 * ROW
}

/// A form row with a note: the name and control centred in the row as in any other, the note
/// stacked under the name at the full width (the control is above it), then the space a row
/// keeps under its control. Returns the height.
fn noted_row(ui: &mut Ui, title: &str, note: Option<(&str, Color)>, x: f64, y: f64, w: f64, control: impl FnOnce(&mut Ui, f64, f64)) -> f64 {
    let h = row(ui, title, None, x, y, w, control);
    let Some((text, ink)) = note else { return h };
    let name_top = centred_baseline(Rect::new(x, y, w, h), Typo::LABEL_14) - baseline(Typo::LABEL_14);
    let top = name_top + line_height(Typo::LABEL_14) + size::UNIT;
    let nh = ui.p.paragraph(text, Typo::COPY_13, ink, x, top, w, 0);
    top + nh + (ROW - size::SMALL) / 2.0 - y
}

fn strings(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|s| s.to_string()).collect()
}

/// A setting that is on or off; `flip` turns it the other way.
fn switch_row(ui: &mut Ui, title: &str, tip: Option<&str>, key: &str, on: bool, flip: fn(&mut Settings), x: f64, y: f64, w: f64) -> f64 {
    row(ui, title, tip, x, y, w, |ui, r, m| {
        toggle_at_right(ui, key, r, m, on, true, change(flip));
    })
}

/// A setting that is one of a few values, each under its label; `set` chooses one. Two or three
/// are a Geist switch, more a select, as Geist keeps the switch to three. A value that is none of
/// them shows as the one at `fallback`.
fn choice_row<T: PartialEq + Copy + 'static>(
    ui: &mut Ui,
    title: &str,
    tip: Option<&str>,
    key: &str,
    labels: &[&str],
    values: &[T],
    current: T,
    fallback: usize,
    set: fn(&mut Settings, T),
    x: f64,
    y: f64,
    w: f64,
) -> f64 {
    let selected = values.iter().position(|v| *v == current).unwrap_or(fallback);
    row(ui, title, tip, x, y, w, |ui, r, m| {
        let pick = |i: usize| {
            let v = values[i];
            change(move |s| set(s, v))
        };
        if labels.len() <= 3 {
            segments_at_right(ui, key, r, m, &strings(labels), selected, pick);
        } else {
            select_at_right(ui, key, r, m, &strings(labels), selected, pick);
        }
    })
}

/// The one step only System Settings can take, ending at `right`, left of a control.
fn allow(ui: &mut Ui, key: &str, right: f64, mid: f64, click: Action) {
    let label = "Allow in System Settings";
    let typo = Typo::LABEL_14.strong();
    let lw = ui.p.text_width(label, typo);
    // Its capitals centred on the row's middle, as the name and the control are.
    let top = centred_baseline(Rect::new(right - lw, mid - ROW / 2.0, lw, ROW), typo) - baseline(typo);
    allow_link(ui, key, label, right - lw, top, None, click);
}

fn change(f: impl Fn(&mut Settings) + 'static) -> Action {
    action(move |app: &mut App| {
        f(&mut app.store.settings);
        app.settings_changed();
    })
}

fn available(app: &App, r: MenuBarReading) -> bool {
    let s = &app.store.snapshot;
    match r {
        MenuBarReading::Gpu => s.gpu.available,
        MenuBarReading::Battery => s.battery.present,
        MenuBarReading::Power => s.battery.system_power.is_some(),
        MenuBarReading::Temperature => s.sensors.hottest().is_some(),
        _ => true,
    }
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let top = y + page_title(ui, "Settings", x, y, w);
    // Two columns when each has room, as Specs lays out.
    let sections: [fn(&App, &mut Ui, f64, f64, f64) -> f64; 6] = [general, font, app_icon, menu_bar, alerts, history];
    let blocks = sections.map(|section| move |ui: &mut Ui, x, y, w| section(app, ui, x, y, w));
    let mut cy = top + flow_columns(ui, x, top, w, 420.0, 620.0, blocks) + metrics::SECTION_GAP;
    let version = format!("Velm {}", velm_core::VERSION);
    ui.p.text(&version, Typo::LABEL_12, ds::GRAY_900, x, cy);
    cy += line_height(Typo::LABEL_12);
    cy - y
}

/// What Velm does at login and launch, how often it reads, and in what unit.
fn general(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    let mut cy = y;
    cy += section(ui, "General", x, cy, w);
    let note = app.page_state.settings.login_note.clone();
    let enabled = login_enabled();
    let approval = login_needs_approval();
    let login_note = note.as_deref().map(|n| (n, ds::RED_900));
    cy += noted_row(ui, "Open at login", login_note, x, cy, w, |ui, r, m| {
        let t = toggle_at_right(ui, "set.login", r, m, enabled, true, action(move |app: &mut App| {
            app.page_state.settings.login_note = set_login(!enabled);
            if login_needs_approval() && !enabled {
                open_login_settings();
            }
        }));
        if approval {
            allow(ui, "set.login.allow", t.x - 14.0, m, action(|_| open_login_settings()));
        }
    });
    cy += switch_row(ui, "Open the window on launch", None, "set.window", s.open_window_at_launch, |s| s.open_window_at_launch = !s.open_window_at_launch, x, cy, w);
    let themes = ThemeChoice::ALL.map(ThemeChoice::label);
    cy += choice_row(ui, "Theme", None, "set.theme", &themes, &ThemeChoice::ALL, s.theme, 0, |s, v| s.theme = v, x, cy, w);
    cy += choice_row(ui, "Start on", None, "set.start", &["Overview", "Last page"], &[false, true], s.open_last_page, 1, |s, v| s.open_last_page = v, x, cy, w);
    cy += switch_row(ui, "Hide the Dock icon when closed", None, "set.dock", s.hide_dock_icon, |s| s.hide_dock_icon = !s.hide_dock_icon, x, cy, w);
    let tip = Some("How often Velm takes a reading. Longer is lighter on the Mac");
    cy += choice_row(ui, "Update every", tip, "set.interval", &["1s", "2s", "3s", "5s"], &[1.0, 2.0, 3.0, 5.0], s.update_interval, 1, |s, v| s.update_interval = v, x, cy, w);
    if app.store.snapshot.battery.present {
        cy += switch_row(ui, "Slower on battery", Some("On battery power, a reading every 5 seconds at most"), "set.battery", s.slow_on_battery, |s| s.slow_on_battery = !s.slow_on_battery, x, cy, w);
    }
    cy += choice_row(ui, "Temperature", None, "set.unit", &["°C", "°F"], &[false, true], s.fahrenheit, 0, |s, v| s.fahrenheit = v, x, cy, w);
    cy += choice_row(ui, "Network speed", Some("Bits a second is how internet plans are sold"), "set.bits", &["MB/s", "Mbps"], &[false, true], s.network_bits, 0, |s, v| s.network_bits = v, x, cy, w);
    let keys: Vec<&str> = crate::hotkey::CHOICES.iter().map(|c| c.0).collect();
    let values: Vec<i64> = (0..keys.len() as i64).collect();
    cy += choice_row(ui, "Shortcut", Some("Brings the window forward from any app"), "set.hotkey", &keys, &values, s.hotkey, 0, |s, v| s.hotkey = v, x, cy, w);
    cy - y
}

/// Everything OpenMono offers, under a preview of the style chosen: the family, the width, the
/// weight of ordinary text (headings and emphasis keep their step above it), the slant, its code
/// ligatures and its alternate letters.
fn font(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    use crate::ui::font::{Family, Width, ALTERNATES, WEIGHTS};
    let f = app.store.settings.font;
    let mut cy = y;
    cy += section(ui, "Font", x, cy, w);
    cy += among_rows(ui, cy, |ui, cy| font_preview(ui, &f.name(), x, cy, w));
    let families = Family::ALL.map(Family::label);
    let tip = Some("Kinky gives eleven letters curves, tails and loops");
    cy += choice_row(ui, "Family", tip, "set.fontfamily", &families, &Family::ALL, f.family, 0, |s, v| s.font.family = v, x, cy, w);
    let widths = Width::ALL.map(Width::label);
    cy += choice_row(ui, "Width", None, "set.fontwidth", &widths, &Width::ALL, f.width, 0, |s, v| s.font.width = v, x, cy, w);
    let names = WEIGHTS.map(|w| w.2);
    let weights = WEIGHTS.map(|w| w.0);
    let tip = Some("Of ordinary text. Headings and emphasis stay that much heavier");
    cy += choice_row(ui, "Weight", tip, "set.fontweight", &names, &weights, f.weight, 3, |s, v| s.font.weight = v, x, cy, w);
    cy += switch_row(ui, "Italic", None, "set.fontitalic", f.italic, |s| s.font.italic = !s.font.italic, x, cy, w);
    let tip = Some("Joins -> != <= and the like into one shape each, as a code editor does");
    cy += switch_row(ui, "Ligatures", tip, "set.fontligatures", f.ligatures, |s| s.font.ligatures = !s.font.ligatures, x, cy, w);
    // Like the kinds of alert, the letters go under their name rather than beside it.
    let offered = f.family.has_alternates();
    let tip = if offered { "Shapes OpenMono offers in place of its own" } else { "Kinky draws these letters its own way" };
    cy += row(ui, "Letters", Some(tip), x, cy, w, |_, _, _| {});
    let labels: Vec<String> = ALTERNATES.iter().map(|a| a.1.to_string()).collect();
    cy += checkbox_grid(ui, "set.fontletters", x, cy, w, &labels, &f.alternates, offered, |i| change(move |s| s.font.alternates[i] = !s.font.alternates[i]));
    cy - y
}

/// The style chosen, set in itself: its name (`heading-24`, stepping down to fit), a sentence
/// (`copy-14`), and the letters and pairs the alternates and ligatures change (`label-14`), on
/// a surface, the lines under the name stacked on their baselines. Returns the height.
fn font_preview(ui: &mut Ui, name: &str, x: f64, y: f64, w: f64) -> f64 {
    card(ui, x, y, w, 0.0, |ui, x, y, w| {
        let mut cy = y;
        let nh = line_height(Typo::HEADING_24);
        fit_text(ui, name, Typo::HEADING_24, ds::GRAY_1000, Rect::new(x, cy, w, nh));
        cy += nh + size::GAP_QUARTER;
        for (text, typo, ink) in [(PANGRAM, Typo::COPY_14, ds::GRAY_1000), (CHANGED, Typo::LABEL_14, ds::GRAY_900)] {
            let lh = line_height(typo);
            ui.p.text_at_baseline(text, typo, ink, Rect::new(x, cy, w, lh), cy + baseline(typo), Align::Left, Truncate::Tail);
            cy += lh;
        }
        cy - y
    })
}

/// Every letter of the alphabet, in a line short enough for the narrowest column.
const PANGRAM: &str = "Sphinx of black quartz, judge my vow.";
/// What the alternate letters and the ligatures change, side by side.
const CHANGED: &str = "0 a f g   -> => != <= ===";

/// The icons Velm can show in the Dock, each as it looks there, the one chosen ringed.
fn app_icon(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    use crate::app_icon::{image, variant, DEFAULT, VARIANTS};
    let chosen = app.store.settings.app_icon.clone();
    let mut cy = y;
    cy += section(ui, "App icon", x, cy, w);
    // Each picture carries the margin round its tile that icons have (100 of its 824 points
    // each side); the ring is drawn on the picture's own edge, just clear of the tile. The
    // pictures and the name under them are one block among the rows (`among_rows`).
    let tile = TILE - TILE * 200.0 / 1024.0;
    cy += among_rows(ui, cy, |ui, top| {
        for (i, v) in VARIANTS.iter().enumerate() {
            let cell = Rect::new(x + i as f64 * TILE, top, TILE, TILE);
            let on = v.key == chosen;
            let key = v.key;
            let (hover, _) = ui.hit(id(&format!("set.icon.{key}")), cell, (!on).then(|| change(move |s| s.app_icon = key.to_string())));
            ui.tip(v.name);
            if on || hover {
                ui.p.stroke_round(cell, tile * 0.225 + (TILE - tile) / 2.0, if on { ds::GRAY_1000 } else { ds::GRAY_500 }, 2.0);
            }
            if let Some(img) = image(key) {
                ui.p.image(&img, cell, 1.0);
            }
        }
        // The name under them, stacked lines straight after.
        let name = variant(&chosen).map_or("", |v| v.name);
        let note = if chosen == DEFAULT {
            name.to_string()
        } else {
            let kept = variant(DEFAULT).map_or("", |v| v.name);
            format!("{name}, in the Dock while Velm is open. Finder keeps {kept}")
        };
        let nt = top + TILE + size::UNIT;
        nt + ui.p.paragraph(&note, Typo::COPY_13, ds::GRAY_900, x, nt, w, 0) - top
    });
    cy - y
}

/// An app icon's picture, margin and all, and the step from one to the next: the pictures touch,
/// their own margins keeping the tiles about ten points apart.
const TILE: f64 = 50.0;

/// The menu bar item as it looks now, in a strip of menu bar, and what it shows.
fn menu_bar(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    let mut cy = y;
    cy += section(ui, "Menu bar", x, cy, w);
    let strip = Rect::new(x, cy + (ROW - 32.0) / 2.0, w, 32.0);
    ui.p.fill_round(strip, material::BASE_RADIUS, ds::GRAY_100);
    // The menu bar as the window's theme shows it.
    let img = crate::status::image(&crate::status::look(&app.store, crate::ui::theme::is_dark()));
    let size = img.size();
    let ix = strip.x + (strip.w - size.width) / 2.0;
    ui.p.image(&img, Rect::new(ix, strip.y + (strip.h - size.height) / 2.0, size.width, size.height), 1.0);
    cy += ROW;
    if size.width > 240.0 {
        // A row of the grid of its own, centred like every row.
        let warn = "Wide enough that macOS may hide it beside a notch";
        ui.p.text_in(warn, Typo::COPY_13, ds::AMBER_900, Rect::new(x, cy, w, ROW), Align::Left, Truncate::Tail);
        cy += ROW;
    }
    let offered: Vec<MenuBarReading> = MenuBarReading::ALL.iter().copied().filter(|r| available(app, *r)).collect();
    let labels: Vec<String> = offered.iter().map(|r| r.label().to_string()).collect();
    let on: Vec<bool> = offered.iter().map(|r| s.menu_bar_readings.contains(r)).collect();
    let pick = |i: usize| {
        let r = offered[i];
        change(move |s| s.toggle(r))
    };
    cy += checkbox_grid(ui, "set.show", x, cy, w, &labels, &on, true, pick);
    cy += choice_row(ui, "Click opens", Some("Right-click always shows the menu"), "set.click", &["Menu", "Window"], &[false, true], s.click_opens_window, 0, |s, v| s.click_opens_window = v, x, cy, w);
    cy - y
}

/// When Velm raises an alert, and whether it sends a notification.
fn alerts(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    let mut cy = y;
    cy += section(ui, "Alerts", x, cy, w);
    let denied = app.store.notifications_denied;
    cy += row(ui, "Notifications", None, x, cy, w, |ui, r, m| {
        let on = s.notifications && !denied;
        let t = toggle_at_right(ui, "set.notify", r, m, on, !denied, change(move |s| {
            s.notifications = !on;
            if !on {
                crate::notify::request_permission();
            }
        }));
        if denied {
            allow(ui, "set.notify.allow", t.x - 14.0, m, action(|_| {
                let id = crate::app::bundle_identifier().unwrap_or_default();
                crate::app::open_url(&format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={id}"));
            }));
        }
    });
    let notify_on = s.notifications && !denied;
    let kinds: Vec<String> = ALERT_KINDS.iter().map(|(_, l)| l.to_string()).collect();
    let kinds_on: Vec<bool> = ALERT_KINDS.iter().map(|(k, _)| !s.is_muted(k)).collect();
    // Its choices are many, so they go under its name rather than beside it.
    cy += row(ui, "Notify about", None, x, cy, w, |_, _, _| {});
    cy += checkbox_grid(ui, "set.kinds", x, cy, w, &kinds, &kinds_on, notify_on, |i| {
        let kind = ALERT_KINDS[i].0;
        change(move |s| s.toggle_muted(kind))
    });
    let tip = Some("An app's share of the whole Mac's CPU, as the Apps page shows it");
    cy += choice_row(ui, "App CPU above", tip, "set.cpualert", &["5%", "10%", "25%", "50%"], &[5.0, 10.0, 25.0, 50.0], s.cpu_alert_percent, 1, |s, v| s.cpu_alert_percent = v, x, cy, w);
    let tip = Some("How long the app stays above that before the alert");
    cy += choice_row(ui, "For at least", tip, "set.cpuhold", &["30s", "2m", "5m", "10m"], &[30.0, 120.0, 300.0, 600.0], s.cpu_alert_seconds, 1, |s, v| s.cpu_alert_seconds = v, x, cy, w);
    let sizes = [512.0, 1024.0, 2048.0, 4096.0];
    cy += choice_row(ui, "App memory grows by", Some("Within 15 minutes"), "set.growth", &["512 MB", "1 GB", "2 GB", "4 GB"], &sizes, s.growth_alert_mb, 1, |s, v| s.growth_alert_mb = v, x, cy, w);
    cy += choice_row(ui, "Disk free below", Some("Of the startup disk"), "set.disk", &["5%", "10%", "15%", "20%"], &[5.0, 10.0, 15.0, 20.0], s.low_disk_percent, 1, |s, v| s.low_disk_percent = v, x, cy, w);
    let temps = [85.0, 95.0, 105.0];
    let labels: Vec<String> = temps.iter().map(|t| fmt::temperature(*t, s.fahrenheit)).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let tip = Some("The hottest sensor holding this for 30 seconds");
    cy += choice_row(ui, "Temperature above", tip, "set.hotalert", &labels, &temps, s.hot_alert_celsius, 1, |s, v| s.hot_alert_celsius = v, x, cy, w);
    if app.store.snapshot.battery.present {
        let tip = Some("A notification on power, to unplug and spare the battery");
        cy += choice_row(ui, "Battery charged to", tip, "set.charge", &["Off", "80%", "90%", "100%"], &[0, 80, 90, 100], s.charge_alert, 0, |s, v| s.charge_alert = v, x, cy, w);
    }
    cy - y
}

/// How long minute readings are kept, and how many there are.
fn history(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    cy += section(ui, "History", x, cy, w);
    let days = app.store.settings.history_days;
    let records = app.store.minute_records();
    let oldest = records.first().map(|r| r.timestamp);
    let saved = records.len();
    let now = app.store.snapshot.date;
    let dsel = KEEP_DAYS.iter().position(|d| *d == days).unwrap_or(1);
    let kept = oldest.map(|o| format!("{} minutes since {}", fmt::count(saved as i64), fmt::when_minute(o, now)));
    cy += noted_row(ui, "Keep for", kept.as_deref().map(|k| (k, ds::GRAY_900)), x, cy, w, |ui, r, m| keep_for(ui, r, m, days, dsel, oldest));
    cy += row(ui, "Clear history", None, x, cy, w, |ui, r, m| {
        let label = "Clear";
        let bw = button_width(ui, label);
        let clear = action(|_| {
            crate::app::confirm_then("Delete all history?", "Every saved reading and alert is removed now and can't be brought back.", "Delete", |app| {
                app.store.clear_history();
                app.refresh();
            });
        });
        let h = size::SMALL;
        button(ui, "set.clear", Rect::new(r - bw, m - h / 2.0, bw, h), label, oldest.is_some(), Some(clear));
    });
    cy - y
}

/// How many days of readings can be kept.
const KEEP_DAYS: [i64; 4] = [7, 30, 90, 365];

/// The choice of how long readings are kept, ending at `right`; a shorter time that would delete
/// readings asks first.
fn keep_for(ui: &mut Ui, right: f64, mid: f64, days: i64, selected: usize, oldest: Option<f64>) {
    select_at_right(ui, "set.history", right, mid, &strings(&["7 days", "30 days", "90 days", "1 year"]), selected, |i| {
        let d = KEEP_DAYS[i];
        action(move |app: &mut App| {
            // Only asked when there are readings old enough to lose.
            let loses = oldest.is_some_and(|o| o < velm_core::sys::now() - d as f64 * 86400.0);
            let keep = move |app: &mut App| {
                app.store.settings.history_days = d;
                app.store.set_history_retention(d);
                app.settings_changed();
            };
            if d < days && loses {
                let message = "History and alerts from before then are removed now and can't be brought back.";
                crate::app::confirm_then(&format!("Delete readings older than {d} days?"), message, "Delete", keep);
            } else {
                keep(app);
            }
        })
    });
}
