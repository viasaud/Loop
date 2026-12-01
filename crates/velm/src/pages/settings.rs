//! Settings: one column of plain rows, laid out like Specs, read top to bottom.

use super::common::table_head;
use crate::app::App;
use crate::settings::{MenuBarReading, ALERT_KINDS};
use crate::ui::ctx::{action, id, Action, Ui};
use crate::ui::font::Zero;
use crate::ui::geom::Rect;
use crate::ui::paint::{line_height, Align, Truncate};
use crate::ui::theme::{metrics, shade, status, Color, Typo, Weight};
use crate::ui::widgets::{fit_text, multi_segments, page_header, pill, pill_width, segments, segments_width, toggle};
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
/// Between one section's last row and the next section's heading.
const SECTION_GAP: f64 = 30.0;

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

fn change(f: impl Fn(&mut crate::settings::Settings) + 'static) -> Action {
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
    let top = y + page_header(ui, "Settings", x, y, w, |_, _, _| {}) + 18.0;
    // Two columns when each has room, as Specs lays out, each section going under the shorter
    // one; else one column, in order.
    let gap = 56.0;
    let side_by_side = w >= 420.0 * 2.0 + gap;
    let cw = if side_by_side { ((w - gap) / 2.0).min(620.0) } else { w.min(620.0) };
    let sections: [fn(&App, &mut Ui, f64, f64, f64) -> f64; 5] = [general, menu_bar, alerts, typeface, history];
    let mut bottoms = [top, top];
    for section in sections {
        let col = if side_by_side && bottoms[1] < bottoms[0] { 1 } else { 0 };
        let sy = bottoms[col] + if bottoms[col] > top { SECTION_GAP } else { 0.0 };
        bottoms[col] = sy + section(app, ui, x + col as f64 * (cw + gap), sy, cw);
    }
    let mut cy = bottoms[0].max(bottoms[1]) + SECTION_GAP;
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
    cy += row(ui, "Open the window on launch", None, None, x, cy, w, |ui, r, m| {
        switch(ui, "set.window", r, m, s.open_window_at_launch, true, change(|s| s.open_window_at_launch = !s.open_window_at_launch));
    });
    cy += row(ui, "Start on", None, None, x, cy, w, |ui, r, m| {
        seg_right(ui, "set.start", r, m, &["Overview", "Last page"], usize::from(s.open_last_page), true, |i| change(move |s| s.open_last_page = i == 1));
    });
    cy += row(ui, "Hide the Dock icon when closed", None, None, x, cy, w, |ui, r, m| {
        switch(ui, "set.dock", r, m, s.hide_dock_icon, true, change(|s| s.hide_dock_icon = !s.hide_dock_icon));
    });
    let intervals = [1.0, 2.0, 3.0, 5.0];
    let isel = intervals.iter().position(|v| *v == s.update_interval).unwrap_or(1);
    cy += row(ui, "Update every", Some("How often Velm takes a reading. Longer is lighter on the Mac"), None, x, cy, w, |ui, r, m| {
        seg_right(ui, "set.interval", r, m, &["1s", "2s", "3s", "5s"], isel, true, |i| change(move |s| s.update_interval = intervals[i]));
    });
    if app.store.snapshot.battery.present {
        cy += row(ui, "Slower on battery", Some("On battery power, a reading every 5 seconds at most"), None, x, cy, w, |ui, r, m| {
            switch(ui, "set.battery", r, m, s.slow_on_battery, true, change(|s| s.slow_on_battery = !s.slow_on_battery));
        });
    }
    cy += row(ui, "Temperature", None, None, x, cy, w, |ui, r, m| {
        seg_right(ui, "set.unit", r, m, &["°C", "°F"], usize::from(s.fahrenheit), true, |i| change(move |s| s.fahrenheit = i == 1));
    });
    cy += row(ui, "Network speed", Some("Bits a second is how internet plans are sold"), None, x, cy, w, |ui, r, m| {
        seg_right(ui, "set.bits", r, m, &["MB/s", "Mbps"], usize::from(s.network_bits), true, |i| change(move |s| s.network_bits = i == 1));
    });
    let keys: Vec<&str> = crate::hotkey::CHOICES.iter().map(|c| c.0).collect();
    let ksel = (s.hotkey.max(0) as usize).min(keys.len() - 1);
    cy += row(ui, "Shortcut", Some("Brings the window forward from any app"), None, x, cy, w, |ui, r, m| {
        seg_right(ui, "set.hotkey", r, m, &keys, ksel, true, |i| change(move |s| s.hotkey = i as i64));
    });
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
    let img = crate::status::image(&app.store, Some(true));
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
    cy += row(ui, "Click opens", Some("Right-click always shows the menu"), None, x, cy, w, |ui, r, m| {
        seg_right(ui, "set.click", r, m, &["Panel", "Window"], usize::from(s.click_opens_window), true, |i| change(move |s| s.click_opens_window = i == 1));
    });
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
    let cpus = [5.0, 10.0, 25.0, 50.0];
    let csel = cpus.iter().position(|v| *v == s.cpu_alert_percent).unwrap_or(1);
    cy += row(ui, "App CPU above", Some("An app's share of the whole Mac's CPU, as the Apps page shows it"), None, x, cy, w, |ui, r, m| {
        seg_right(ui, "set.cpualert", r, m, &["5%", "10%", "25%", "50%"], csel, true, |i| change(move |s| s.cpu_alert_percent = cpus[i]));
    });
    let holds = [30.0, 120.0, 300.0, 600.0];
    let hsel = holds.iter().position(|v| *v == s.cpu_alert_seconds).unwrap_or(1);
    cy += row(ui, "For at least", Some("How long the app stays above that before the alert"), None, x, cy, w, |ui, r, m| {
        seg_right(ui, "set.cpuhold", r, m, &["30s", "2m", "5m", "10m"], hsel, true, |i| change(move |s| s.cpu_alert_seconds = holds[i]));
    });
    let growths = [512.0, 1024.0, 2048.0, 4096.0];
    let gsel = growths.iter().position(|v| *v == s.growth_alert_mb).unwrap_or(1);
    cy += row(ui, "App memory grows by", Some("Within 15 minutes"), None, x, cy, w, |ui, r, m| {
        seg_right(ui, "set.growth", r, m, &["512 MB", "1 GB", "2 GB", "4 GB"], gsel, true, |i| change(move |s| s.growth_alert_mb = growths[i]));
    });
    let disks = [5.0, 10.0, 15.0, 20.0];
    let dsel = disks.iter().position(|v| *v == s.low_disk_percent).unwrap_or(1);
    cy += row(ui, "Disk free below", Some("Of the startup disk"), None, x, cy, w, |ui, r, m| {
        seg_right(ui, "set.disk", r, m, &["5%", "10%", "15%", "20%"], dsel, true, |i| change(move |s| s.low_disk_percent = disks[i]));
    });
    let temps = [85.0, 95.0, 105.0];
    let tsel = temps.iter().position(|v| *v == s.hot_alert_celsius).unwrap_or(1);
    let tl: Vec<String> = temps.iter().map(|t| fmt::temperature(*t, s.fahrenheit)).collect();
    let tlr: Vec<&str> = tl.iter().map(String::as_str).collect();
    cy += row(ui, "Temperature above", Some("The hottest sensor holding this for 30 seconds"), None, x, cy, w, |ui, r, m| {
        seg_right(ui, "set.hotalert", r, m, &tlr, tsel, true, |i| change(move |s| s.hot_alert_celsius = temps[i]));
    });
    if app.store.snapshot.battery.present {
        let charges = [0, 80, 90, 100];
        let bsel = charges.iter().position(|v| *v == s.charge_alert).unwrap_or(0);
        cy += row(ui, "Battery charged to", Some("A notification on power, to unplug and spare the battery"), None, x, cy, w, |ui, r, m| {
            seg_right(ui, "set.charge", r, m, &["Off", "80%", "90%", "100%"], bsel, true, |i| change(move |s| s.charge_alert = charges[i]));
        });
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
    let zsel = Zero::ALL.iter().position(|z| *z == s.typeface.zero).unwrap_or(0);
    cy += row(ui, "Zero", None, None, x, cy, w, |ui, r, m| {
        seg_right(ui, "set.zero", r, m, &zeros, zsel, true, |i| change(move |s| s.typeface.zero = Zero::ALL[i]));
    });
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
    let days = app.store.history_retention_days;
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
                if d < days && loses {
                    crate::app::run_free(move || {
                        if crate::app::confirm(
                            &format!("Delete readings older than {d} days?"),
                            "History and alerts from before then are removed now and can't be brought back.",
                            "Delete",
                            true,
                        ) {
                            crate::app::post(move |app| {
                                app.store.settings.history_days = d;
                                app.store.set_history_retention(d);
                                app.settings_changed();
                            });
                        }
                    });
                } else {
                    app.store.settings.history_days = d;
                    app.store.set_history_retention(d);
                    app.settings_changed();
                }
            })
        });
    });
    cy += row(ui, "Clear history", None, None, x, cy, w, |ui, r, m| {
        let label = "Clear";
        let bw = pill_width(ui, label, true);
        let clear = action(|_| {
            crate::app::run_free(|| {
                if crate::app::confirm("Delete all history?", "Every saved reading and alert is removed now and can't be brought back.", "Delete", true) {
                    crate::app::post(|app| {
                        app.store.clear_history();
                        app.refresh();
                    });
                }
            });
        });
        pill(ui, "set.clear", Rect::new(r - bw, m - 12.0, bw, 24.0), label, true, oldest.is_some(), Some(clear));
    });
    cy - y
}
