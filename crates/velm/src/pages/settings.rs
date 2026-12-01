//! Settings: one column of plain rows, laid out like Specs, read top to bottom.

use super::common::table_head;
use crate::app::App;
use crate::settings::{MenuBarReading, Settings, ALERT_KINDS};
use crate::ui::ctx::{action, id, Action, Ui};
use crate::ui::font::Zero;
use crate::ui::geom::Rect;
use crate::ui::paint::{line_height, Align, Truncate};
use crate::ui::theme::{metrics, shade, status, Color, Typo, Weight};
use crate::ui::widgets::{fit_text, flow_columns, multi_segments, page_title, pill, pill_width, segments, segments_width, toggle};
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

/// A setting, the way Specs lists a fact: its name on the left in grey, its control on the
/// right (drawn by `control` against the right edge and the row's middle), and under the name an
/// optional note in its own colour. Hovering the name shows `tip`. Returns the row's height.
fn row(ui: &mut Ui, title: &str, tip: Option<&str>, note: Option<(&str, Color)>, x: f64, y: f64, w: f64, control: impl FnOnce(&mut Ui, f64, f64)) -> f64 {
    let th = line_height(Typo::ROW);
    let nh = note.map(|(n, c)| ui.measure(|ui| ui.p.paragraph(n, Typo::CAPTION, c, 0.0, 0.0, w * 0.55, 0)));
    let content = th + nh.map_or(0.0, |h| 3.0 + h);
    let h = (content + 14.0).max(ROW_H);
    let ty = y + (h - content) / 2.0;
    let tw = ui.p.text_width(title, Typo::ROW);
    if let Some(t) = tip {
        ui.hit(id(&format!("set.tip.{title}")), Rect::new(x, ty, tw, th), None);
        ui.tip(t);
    }
    ui.p.text(title, Typo::ROW, shade::TEXT2, x, ty);
    if let Some((n, c)) = note {
        ui.p.paragraph(n, Typo::CAPTION, c, x, ty + th + 3.0, w * 0.55, 0);
    }
    control(ui, x + w, y + h / 2.0);
    h
}

const ROW_H: f64 = 42.0;

fn strings(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|s| s.to_string()).collect()
}

fn seg_right(ui: &mut Ui, key: &str, right: f64, mid: f64, labels: &[&str], selected: usize, enabled: bool, pick: impl Fn(usize) -> Action) -> f64 {
    let labels = strings(labels);
    let w = segments_width(ui, &labels);
    segments(ui, key, right - w, mid - metrics::CONTROL_HEIGHT / 2.0, &labels, selected, enabled, pick);
    w
}

fn switch(ui: &mut Ui, key: &str, right: f64, mid: f64, on: bool, enabled: bool, click: Action) -> Rect {
    toggle(ui, key, right - 32.0, mid - 9.5, on, enabled, click)
}

/// A setting that is on or off; `flip` turns it the other way.
fn switch_row(ui: &mut Ui, title: &str, tip: Option<&str>, key: &str, on: bool, flip: fn(&mut Settings), x: f64, y: f64, w: f64) -> f64 {
    row(ui, title, tip, None, x, y, w, |ui, r, m| {
        switch(ui, key, r, m, on, true, change(flip));
    })
}

/// A setting that is one of a few values, each under its label; `set` chooses one. A value
/// that is none of them shows as the one at `fallback`.
fn choice_row<T: PartialEq + Copy + 'static>(ui: &mut Ui, title: &str, tip: Option<&str>, key: &str, labels: &[&str], values: &[T], current: T, fallback: usize, set: fn(&mut Settings, T), x: f64, y: f64, w: f64) -> f64 {
    let selected = values.iter().position(|v| *v == current).unwrap_or(fallback);
    row(ui, title, tip, None, x, y, w, |ui, r, m| {
        seg_right(ui, key, r, m, labels, selected, true, |i| {
            let v = values[i];
            change(move |s| set(s, v))
        });
    })
}

/// A quiet text button left of a control, for the one step only System Settings can take.
fn allow_link(ui: &mut Ui, key: &str, right: f64, mid: f64, click: Action) {
    let label = "Allow in System Settings";
    let typo = Typo::BODY_STRONG;
    let lw = ui.p.text_width(label, typo);
    let lh = line_height(typo);
    let r = Rect::new(right - lw, mid - lh / 2.0, lw, lh);
    let (hover, _) = ui.hit(id(key), r.inset(-4.0, -4.0), Some(click));
    ui.p.text(label, typo, if hover { shade::TEXT } else { status::WARNING }, r.x, r.y);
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
    let sections: [fn(&App, &mut Ui, f64, f64, f64) -> f64; 6] = [general, app_icon, menu_bar, alerts, typeface, history];
    let blocks = sections.map(|section| move |ui: &mut Ui, x, y, w| section(app, ui, x, y, w));
    let mut cy = top + flow_columns(ui, x, top, w, 420.0, 620.0, blocks) + metrics::SECTION_GAP;
    let version = format!("Velm {}", velm_core::VERSION);
    ui.p.text(&version, Typo::CAPTION, shade::TEXT3, x, cy);
    cy += line_height(Typo::CAPTION);
    cy - y
}

/// What Velm does at login and launch, how often it reads, and in what unit.
fn general(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    let mut cy = y;
    cy += table_head(ui, "General", None, x, cy, w);
    let note = app.page_state.settings.login_note.clone();
    let enabled = login_enabled();
    let approval = login_needs_approval();
    let login_note = note.as_deref().map(|n| (n, status::SERIOUS));
    cy += row(ui, "Open at login", None, login_note, x, cy, w, |ui, r, m| {
        let t = switch(ui, "set.login", r, m, enabled, true, action(move |app: &mut App| {
            app.page_state.settings.login_note = set_login(!enabled);
            if login_needs_approval() && !enabled {
                open_login_settings();
            }
        }));
        if approval {
            allow_link(ui, "set.login.allow", t.x - 14.0, m, action(|_| open_login_settings()));
        }
    });
    cy += switch_row(ui, "Open the window on launch", None, "set.window", s.open_window_at_launch, |s| s.open_window_at_launch = !s.open_window_at_launch, x, cy, w);
    cy += choice_row(ui, "Start on", None, "set.start", &["Overview", "Last page"], &[false, true], s.open_last_page, 0, |s, v| s.open_last_page = v, x, cy, w);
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

/// The icons Velm can show in the Dock, each as it looks there, the one chosen ringed.
fn app_icon(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    use crate::app_icon::{image, variant, DEFAULT, VARIANTS};
    let chosen = app.store.settings.app_icon.clone();
    let mut cy = y;
    cy += table_head(ui, "App icon", None, x, cy, w);
    cy += 12.0;
    let n = VARIANTS.len() as f64;
    let gap = 14.0;
    let side = ((w - 8.0 - gap * (n - 1.0)) / n).min(40.0).floor();
    for (i, v) in VARIANTS.iter().enumerate() {
        let r = Rect::new(x + 4.0 + i as f64 * (side + gap), cy, side, side);
        let on = v.key == chosen;
        let key = v.key;
        let ring = r.inset(-4.0, -4.0);
        let (hover, _) = ui.hit(id(&format!("set.icon.{key}")), ring, (!on).then(|| change(move |s| s.app_icon = key.to_string())));
        ui.tip(v.name);
        if on || hover {
            ui.p.stroke_round(ring, side * 0.225 + 4.0, if on { shade::TEXT } else { shade::LINE_STRONG }, 2.0);
        }
        if let Some(img) = image(key) {
            // The picture carries the margin round its tile that icons have.
            let m = side * 100.0 / 824.0;
            ui.p.image(&img, r.inset(-m, -m), 1.0);
        }
    }
    cy += side + 14.0;
    let name = variant(&chosen).map_or("", |v| v.name);
    let note = if chosen == DEFAULT { name.to_string() } else { format!("{name}, in the Dock while Velm is open. Finder keeps Ink on mint") };
    cy += ui.p.paragraph(&note, Typo::CAPTION, shade::TEXT3, x, cy, w, 0);
    cy - y
}

/// The menu bar item as it looks now, in a strip of menu bar, and what it shows.
fn menu_bar(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    let mut cy = y;
    cy += table_head(ui, "Menu bar", None, x, cy, w);
    cy += 6.0;
    let strip = Rect::new(x, cy, w, 32.0);
    ui.p.fill_round(strip, 8.0, shade::RAISED);
    let clock = velm_core::time::format(app.store.snapshot.date, "%a %-d %b %H:%M");
    let cw = ui.p.text_width(&clock, Typo::ROW);
    ui.p.text_in(&clock, Typo::ROW, shade::TEXT2, Rect::new(strip.max_x() - 12.0 - cw, cy, cw, strip.h), Align::Left, Truncate::Tail);
    let img = crate::status::image(&app.store, true);
    let size = img.size();
    let ix = strip.max_x() - 12.0 - cw - 18.0 - size.width;
    ui.p.image(&img, Rect::new(ix, cy + (strip.h - size.height) / 2.0, size.width, size.height), 1.0);
    cy += strip.h + 6.0;
    if size.width > 240.0 {
        let warn = "Wide enough that macOS may hide it beside a notch";
        cy += 4.0;
        ui.p.text(warn, Typo::CAPTION, status::WARNING, x, cy);
        cy += line_height(Typo::CAPTION);
    }
    let offered: Vec<MenuBarReading> = MenuBarReading::ALL.iter().copied().filter(|r| available(app, *r)).collect();
    let labels: Vec<String> = offered.iter().map(|r| r.label().to_string()).collect();
    let on: Vec<bool> = offered.iter().map(|r| s.menu_bar_readings.contains(r)).collect();
    let pick = |i: usize| {
        let r = offered[i];
        change(move |s| s.toggle(r))
    };
    cy += 8.0;
    multi_segments(ui, "set.show", x, cy, Some(w), &labels, &on, true, pick);
    cy += metrics::CONTROL_HEIGHT + 6.0;
    cy += choice_row(ui, "Click opens", Some("Right-click always shows the menu"), "set.click", &["Menu", "Window"], &[false, true], s.click_opens_window, 0, |s, v| s.click_opens_window = v, x, cy, w);
    cy - y
}

/// When Velm raises an alert, and whether it sends a notification.
fn alerts(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    let mut cy = y;
    cy += table_head(ui, "Alerts", None, x, cy, w);
    let denied = app.store.notifications_denied;
    cy += row(ui, "Notifications", None, None, x, cy, w, |ui, r, m| {
        let on = s.notifications && !denied;
        let t = switch(ui, "set.notify", r, m, on, !denied, change(move |s| {
            s.notifications = !on;
            if !on {
                crate::notify::request_permission();
            }
        }));
        if denied {
            allow_link(ui, "set.notify.allow", t.x - 14.0, m, action(|_| {
                let id = crate::app::bundle_identifier().unwrap_or_default();
                crate::app::open_url(&format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={id}"));
            }));
        }
    });
    let notify_on = s.notifications && !denied;
    let kinds: Vec<String> = ALERT_KINDS.iter().map(|(_, l)| l.to_string()).collect();
    let kinds_on: Vec<bool> = ALERT_KINDS.iter().map(|(k, _)| !s.muted_alerts.iter().any(|m| m == k)).collect();
    let kw = segments_width(ui, &kinds);
    cy += row(ui, "Notify about", None, None, x, cy, w, |ui, r, m| {
        multi_segments(ui, "set.kinds", r - kw, m - metrics::CONTROL_HEIGHT / 2.0, None, &kinds, &kinds_on, notify_on, |i| {
            let kind = ALERT_KINDS[i].0;
            change(move |s| s.toggle_muted(kind))
        });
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

/// Victor Mono's alternate glyphs, over one line that shows each of them: the a, the zero,
/// the 7, the 6 and the 9.
fn typeface(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    let mut cy = y;
    cy += table_head(ui, "Typeface", None, x, cy, w);
    cy += 8.0;
    let sample = Typo::new(28.0, Weight::Light);
    let sh = line_height(sample);
    fit_text(ui, "Data 0.7 GB · 69% · 1,960 MB", sample, shade::TEXT, Rect::new(x, cy, w, sh));
    cy += sh + 8.0;
    let zeros: Vec<&str> = Zero::ALL.iter().map(|z| z.label()).collect();
    cy += choice_row(ui, "Zero", None, "set.zero", &zeros, &Zero::ALL, s.typeface.zero, 0, |s, v| s.typeface.zero = v, x, cy, w);
    let glyphs = strings(&["Round a", "Crossed 7", "Straight 6 9"]);
    let gon = [s.typeface.round_a, s.typeface.crossed_seven, s.typeface.straight_six_nine];
    let gw = segments_width(ui, &glyphs);
    cy += row(ui, "Variants", None, None, x, cy, w, |ui, r, m| {
        multi_segments(ui, "set.glyphs", r - gw, m - metrics::CONTROL_HEIGHT / 2.0, None, &glyphs, &gon, true, |i| {
            change(move |s| match i {
                0 => s.typeface.round_a = !s.typeface.round_a,
                1 => s.typeface.crossed_seven = !s.typeface.crossed_seven,
                _ => s.typeface.straight_six_nine = !s.typeface.straight_six_nine,
            })
        });
    });
    cy - y
}

/// How long minute readings are kept, and how many there are.
fn history(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let mut cy = y;
    cy += table_head(ui, "History", None, x, cy, w);
    let days = app.store.settings.history_days;
    let oldest = app.store.minute_records.first().map(|r| r.timestamp);
    let saved = app.store.minute_records.len();
    let now = app.store.snapshot.date;
    let options = [7, 30, 90, 365];
    let dsel = options.iter().position(|d| *d == days).unwrap_or(1);
    let kept = oldest.map(|o| format!("{} minutes since {}", fmt::count(saved as i64), fmt::when_minute(o, now)));
    cy += row(ui, "Keep for", None, kept.as_deref().map(|k| (k, shade::TEXT3)), x, cy, w, |ui, r, m| {
        seg_right(ui, "set.history", r, m, &["7d", "30d", "90d", "1y"], dsel, true, |i| {
            let d = options[i];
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
    });
    cy += row(ui, "Clear history", None, None, x, cy, w, |ui, r, m| {
        let label = "Clear";
        let bw = pill_width(ui, label, true);
        let clear = action(|_| {
            crate::app::confirm_then("Delete all history?", "Every saved reading and alert is removed now and can't be brought back.", "Delete", |app| {
                app.store.clear_history();
                app.refresh();
            });
        });
        pill(ui, "set.clear", Rect::new(r - bw, m - 12.0, bw, 24.0), label, true, oldest.is_some(), Some(clear));
    });
    cy - y
}
