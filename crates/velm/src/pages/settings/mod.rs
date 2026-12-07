//! Settings: Velm's own settings, a card for each group, built as the Tweaks page is
//! (`pages::form`). General settings first; then the menu bar item, shown as it looks now on a strip
//! of menu bar, with a key for each reading it can show; then when Velm raises alerts and which
//! kinds it sends as notifications, a key for each; then how long readings are kept.
use crate::kit::{change, field, hairline, header, section, strings, CARD_ROW, GUTTER, MAX_W, SUMMARY_H, flow_network, status_note};
use crate::app::App;
use crate::settings::{MenuBarReading, Settings, ALERT_KINDS, BATTERY_INTERVAL};
use crate::ui::ctx::{action, id, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{baseline, centred_baseline, Align};
use crate::ui::theme::{icon, palette, role, size, text, Typo};
use crate::ui::widgets::{allow_link, button, button_width, raised, select_at_right, sunken, toggle_at_right, write};
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use velm_core::format as fmt;
use crate::pages::page::{Group, Page};
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page::new(PageId::Settings, "Settings", "gearshape", Group::Foot, render);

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

/// The one step only System Settings can take, ending at `right`, left of a control.
fn allow(ui: &mut Ui, key: &str, right: f64, mid: f64, click: Action) {
    let label = "Allow in System Settings";
    let typo = Typo::LABEL_14.strong();
    let lw = ui.p.text_width(label, typo);
    // Its capitals centred on the row's middle, as the name and the control are.
    let top = centred_baseline(Rect::new(right - lw, mid - CARD_ROW / 2.0, lw, CARD_ROW), typo) - baseline(typo);
    allow_link(ui, key, label, right - lw, top, None, click);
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

/// A reading's key on the Menu bar card: its page's icon, the letters the menu bar item labels
/// it with, and its figure now.
fn reading_key(app: &App, r: MenuBarReading) -> (&'static str, &'static str, String) {
    let s = &app.store.snapshot;
    match r {
        MenuBarReading::Cpu => ("cpu", "CPU", fmt::percent(s.cpu.total())),
        MenuBarReading::Memory => ("memorychip", "RAM", fmt::percent(s.memory.used_fraction())),
        MenuBarReading::Gpu => ("cube", "GPU", fmt::percent(s.gpu.utilization)),
        MenuBarReading::Temperature => ("thermometer.medium", "TMP", s.sensors.hottest().map(|h| fmt::temperature(h.celsius, app.store.settings.fahrenheit)).unwrap_or_default()),
        MenuBarReading::Network => ("arrow.up.arrow.down", "NET", flow_network(&s.network).0),
        MenuBarReading::Power => ("bolt", "PWR", s.battery.system_power.map(fmt::power).unwrap_or_default()),
        MenuBarReading::Battery => ("battery.100percent", "BAT", format!("{}%", s.battery.percent)),
    }
}

/// The icon of a kind of alert (`ALERT_KINDS`), as a switch for its notifications.
fn kind_symbol(kind: &str) -> &'static str {
    match kind {
        "memory" => "memorychip",
        "cpu" => "cpu",
        "heat" => "thermometer.high",
        "disk" => "internaldrive",
        _ => "battery.50percent",
    }
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let w = w.min(MAX_W);
    let summary = format!("Velm {}", velm_core::VERSION);
    let mut cy = y + header(ui, PAGE.title, &summary, x, y, w, 0.0);
    if let Some(note) = &app.page_state.settings.login_note {
        cy += size::GAP_HALF;
        cy += status_note(ui, "set.login.note", role::ERROR, note, "Velm can open at login only from the Applications folder", x, cy, w);
    }
    // Between the header and the first card.
    cy += size::GAP_HALF + 4.0;
    let cards: [fn(&App, &mut Ui, f64, f64, f64) -> f64; 4] = [general, menu_bar, alerts, history];
    for (i, card) in cards.into_iter().enumerate() {
        if i > 0 {
            cy += GUTTER;
        }
        cy += card(app, ui, x, cy, w);
    }
    cy - y
}

/// What Velm does at login and launch, how often it reads, and in what unit.
fn general(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    let battery = app.store.snapshot.battery.present;
    let (enabled, approval) = (login_enabled(), login_needs_approval());
    section(ui, "gearshape", "General", None, x, y, w, |r| {
        let flip = action(move |app: &mut App| {
            app.page_state.settings.login_note = set_login(!enabled);
            if login_needs_approval() && !enabled {
                open_login_settings();
            }
        });
        r.row("set.login", "Open at login", None, false, Some(flip.clone()), |ui, right, mid| {
            let t = toggle_at_right(ui, "set.login", right, mid, enabled, true, flip);
            if approval {
                allow(ui, "set.login.allow", t.x - 14.0, mid, action(|_| open_login_settings()));
            }
        });
        r.switch("Show the window at launch", None, "set.window", field!(s, open_window_at_launch), false);
        let tip = Some("Less often is lighter on the Mac");
        r.choice("Update every", tip, "set.interval", &["1 s", "2 s", "3 s", "5 s"], &[1.0, 2.0, 3.0, 5.0], field!(s, update_interval), 1, false);
        if battery {
            let (name, key) = ("Update less often on battery", "set.battery");
            // Readings are already that far apart: the switch would change nothing.
            if s.update_interval >= BATTERY_INTERVAL {
                r.idle_switch(name, "Velm already updates every 5 seconds or less often", key, s.slow_on_battery);
            } else {
                r.switch(name, Some("On battery, readings slow to one every 5 seconds"), key, field!(s, slow_on_battery), false);
            }
        }
        r.choice("Temperature", None, "set.unit", &["°C", "°F"], &[false, true], field!(s, fahrenheit), 0, false);
        r.choice("Network speed", Some("Internet speeds are usually given in Mbps"), "set.bits", &["MB/s", "Mbps"], &[false, true], field!(s, network_bits), 0, false);
    })
}

/// The menu bar item as it looks now, on a strip of dark menu bar, then a key for each reading it
/// can show, in one line.
fn menu_bar(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    let offered: Vec<MenuBarReading> = MenuBarReading::ALL.iter().copied().filter(|r| available(app, *r)).collect();
    section(ui, "display", "Menu bar", None, x, y, w, |r| {
        r.add(|ui, x, y, w| preview(app, ui, x, y, w));
        let keys: Vec<Tile> = offered
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let m = *m;
                let (symbol, name, value) = reading_key(app, m);
                Tile { key: format!("set.show.{i}"), symbol, name, value, tip: (name != m.label()).then(|| m.label()), on: s.menu_bar_readings.contains(&m), enabled: true, click: change(move |s| s.toggle(m)) }
            })
            .collect();
        r.add(|ui, x, y, w| tiles(ui, &keys, x, y, w));
    })
}

/// The strip the menu bar item is shown on, and how far it sits in from its row.
const STRIP_H: f64 = 44.0;
const STRIP_PAD: f64 = 12.0;
const STRIP_RADIUS: f64 = 10.0;

/// The menu bar item as a dark menu bar shows it, centred on a strip sunk into the card, and a
/// warning under it when it is wide enough for macOS to hide. Returns the height.
fn preview(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    hairline(ui, x, y, w);
    let strip = Rect::new(x, y + STRIP_PAD, w, STRIP_H);
    if !ui.dry() {
        sunken(ui, strip, STRIP_RADIUS, palette::GRAY_1);
    }
    let img = crate::status::image(&crate::status::look(&app.store, true, crate::toggles::awake::is_on()));
    let size = img.size();
    let ix = strip.x + (strip.w - size.width) / 2.0;
    ui.p.image(&img, Rect::new(ix, strip.y + (strip.h - size.height) / 2.0, size.width, size.height), 1.0);
    let mut h = STRIP_PAD + STRIP_H + STRIP_PAD;
    if size.width > 240.0 {
        let warn = "On a Mac with a notch, macOS may hide an item this wide";
        write(ui, text::META.ink(role::WARNING), warn, Rect::new(x, y + h - 4.0, w, SUMMARY_H), Align::Left);
        h += SUMMARY_H + 4.0;
    }
    h
}

/// When Velm raises an alert, then whether it sends a notification, and for which kinds.
fn alerts(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    let battery = app.store.snapshot.battery.present;
    let denied = app.store.notifications_denied;
    let notify_on = s.notifications && !denied;
    let temps = [85.0, 95.0, 105.0];
    let temp_labels: Vec<String> = temps.iter().map(|t| fmt::temperature(*t, s.fahrenheit)).collect();
    let temp_labels: Vec<&str> = temp_labels.iter().map(String::as_str).collect();
    section(ui, "exclamationmark.triangle", "Alerts", None, x, y, w, |r| {
        let tip = Some("An app's share of the whole Mac's CPU, as on the Apps page");
        r.choice("App CPU above", tip, "set.cpualert", &["5%", "10%", "25%", "50%"], &[5.0, 10.0, 25.0, 50.0], field!(s, cpu_alert_percent), 1, false);
        let tip = Some("How long an app stays above it before you're alerted");
        r.choice("For at least", tip, "set.cpuhold", &["30 s", "2 min", "5 min", "10 min"], &[30.0, 120.0, 300.0, 600.0], field!(s, cpu_alert_seconds), 1, true);
        let sizes = [512.0, 1024.0, 2048.0, 4096.0];
        r.choice("App memory grows by", Some("Within 15 minutes"), "set.growth", &["512 MB", "1 GB", "2 GB", "4 GB"], &sizes, field!(s, growth_alert_mb), 1, false);
        r.choice("Free disk space below", Some("On the startup disk"), "set.disk", &["5%", "10%", "15%", "20%"], &[5.0, 10.0, 15.0, 20.0], field!(s, low_disk_percent), 1, false);
        let tip = Some("When the hottest sensor stays above it for 30 seconds");
        r.choice("Temperature above", tip, "set.hotalert", &temp_labels, &temps, field!(s, hot_alert_celsius), 1, false);
        if battery {
            let tip = Some("Reminds you to unplug, to spare the battery");
            r.choice("Battery charged to", tip, "set.charge", &["Off", "80%", "90%", "100%"], &[0, 80, 90, 100], field!(s, charge_alert), 0, false);
        }
        let flip = change(move |s| {
            s.notifications = !notify_on;
            if !notify_on {
                crate::notify::request_permission();
            }
        });
        let click = (!denied).then(|| flip.clone());
        r.row("set.notify", "Send notifications", Some("Alerts always show in Velm; this also notifies you"), false, click, |ui, right, mid| {
            let t = toggle_at_right(ui, "set.notify", right, mid, notify_on, !denied, flip);
            if denied {
                allow(ui, "set.notify.allow", t.x - 14.0, mid, action(|_| {
                    let id = crate::app::bundle_identifier().unwrap_or_default();
                    crate::app::open_url(&format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={id}"));
                }));
            }
        });
        let kinds: Vec<Tile> = ALERT_KINDS
            .iter()
            .map(|(kind, label)| {
                let on = !s.is_muted(kind);
                Tile { key: format!("set.kinds.{kind}"), symbol: kind_symbol(kind), name: label, value: (if on { "On" } else { "Off" }).to_string(), tip: None, on, enabled: notify_on, click: change(move |s| s.toggle_muted(kind)) }
            })
            .collect();
        r.add(|ui, x, y, w| tiles(ui, &kinds, x, y, w));
    })
}

/// A key among a line of them: its icon, its name, a figure under it, whether it is on, whether
/// it can be changed now, and what a click does.
struct Tile<'a> {
    key: String,
    symbol: &'a str,
    name: &'a str,
    value: String,
    tip: Option<&'a str>,
    on: bool,
    enabled: bool,
    click: Action,
}

/// The keys' height, the room round them in their row, between them, inside them, and their corners.
const TILE_H: f64 = 76.0;
const TILE_ROW_PAD: f64 = 12.0;
const TILE_GAP: f64 = 8.0;
const TILE_PAD: f64 = 12.0;
const TILE_RADIUS: f64 = 10.0;
/// From a key's foot up to the top of its name, with its figure under it.
const TILE_LINES: f64 = 42.0;

/// Keys in one line across a card's row, all the same width, under a hairline. Returns the height.
fn tiles(ui: &mut Ui, items: &[Tile], x: f64, y: f64, w: f64) -> f64 {
    hairline(ui, x, y, w);
    let n = items.len().max(1) as f64;
    let tw = (w - TILE_GAP * (n - 1.0)) / n;
    for (i, t) in items.iter().enumerate() {
        tile(ui, t, Rect::new(x + i as f64 * (tw + TILE_GAP), y + TILE_ROW_PAD, tw, TILE_H));
    }
    TILE_ROW_PAD + TILE_H + TILE_ROW_PAD
}

/// A key that is on or off, as a room is on a home panel: raised, lighter under the pointer and
/// sunk while held; its icon at the top, mint while on, and its name and figure at the foot. One
/// that can't be changed now is drawn in the grays of a disabled control.
fn tile(ui: &mut Ui, t: &Tile, r: Rect) {
    let (hover, pressed) = ui.hit(id(&t.key), r, t.enabled.then(|| t.click.clone()));
    if let Some(tip) = t.tip {
        ui.tip(tip);
    }
    if !ui.dry() {
        let lit = ui.lit(hover && t.enabled);
        if pressed && t.enabled {
            sunken(ui, r, TILE_RADIUS, palette::GRAY_3);
        } else {
            raised(ui, r, TILE_RADIUS, palette::GRAY_3.mix(palette::GRAY_4, lit));
        }
        ui.p.stroke_round(r.inset(0.5, 0.5), TILE_RADIUS - 0.5, palette::GRAY_4.mix(palette::GRAY_5, lit), 1.0);
    }
    let (icon_ink, name_ink, value_ink) = match (t.enabled, t.on) {
        (false, _) => (palette::GRAY_7, palette::GRAY_8, palette::GRAY_7),
        (true, true) => (role::ACCENT, palette::GRAY_10, palette::GRAY_9),
        (true, false) => (palette::GRAY_8, palette::GRAY_9, palette::GRAY_8),
    };
    let ix = r.x + TILE_PAD;
    ui.p.symbol(t.symbol, icon::SIZE, icon_ink, Point::new(ix + icon::SIZE / 2.0, r.y + TILE_PAD + icon::SIZE / 2.0));
    let room = r.w - TILE_PAD * 2.0;
    write(ui, text::BODY.ink(name_ink), t.name, Rect::new(ix, r.max_y() - TILE_LINES, room, 20.0), Align::Left);
    write(ui, text::META.ink(value_ink), &t.value, Rect::new(ix, r.max_y() - TILE_LINES + 18.0, room, 16.0), Align::Left);
}

/// How long minute readings are kept, how many there are, and the way to delete them.
fn history(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let days = app.store.settings.history_days;
    let records = app.store.minute_records();
    let oldest = records.first().map(|r| r.timestamp);
    let saved = records.len();
    let now = app.store.snapshot.date;
    let dsel = KEEP_DAYS.iter().position(|d| *d == days).unwrap_or(1);
    let kept = oldest.map(|o| format!("{} {} saved since {}", fmt::count(saved as i64), if saved == 1 { "minute" } else { "minutes" }, fmt::when_minute(o, now)));
    section(ui, "clock", "History", kept.as_deref(), x, y, w, |r| {
        r.row("set.history", "Keep readings for", None, false, None, |ui, right, mid| keep_for(ui, right, mid, days, dsel, oldest));
        r.row("set.clear", "Clear history", None, false, None, |ui, right, mid| {
            let label = "Clear";
            let bw = button_width(ui, label);
            let clear = action(|_| {
                crate::app::confirm_then("Delete all history?", "All saved readings and alerts will be deleted. This can't be undone.", "Delete", |app| {
                    app.store.clear_history();
                    app.refresh();
                });
            });
            let h = size::SMALL;
            button(ui, "set.clear", Rect::new(right - bw, mid - h / 2.0, bw, h), label, oldest.is_some(), Some(clear));
        });
    })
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
                let message = "Readings and alerts from before then will be deleted. This can't be undone.";
                crate::app::confirm_then(&format!("Delete readings older than {d} days?"), message, "Delete", keep);
            } else {
                keep(app);
            }
        })
    });
}
