//! Settings: Loop's own settings, a card for each group, built as the Tweaks page is
//! (`kit::forms`). General settings first; then the menu bar item, shown as it looks now on a strip
//! of menu bar, with a key for each reading it can show; then when Loop raises alerts and which
//! kinds it sends as notifications, a key for each; then how long readings are kept.
use crate::kit::{action_keys, image_strip, ActionKey, KeyMark, change, field, page_title, section, strings, GUTTER, status_note};
use crate::app::App;
use crate::settings::{MenuBarReading, NotchReading, Settings, AlertKind, BATTERY_INTERVAL};
use crate::ui::ctx::{action, Action, Ui};
use crate::ui::geom::Rect;
use crate::ui::theme::{role, size};
use crate::ui::widgets::{allow_link_end, button, button_width, select_at_right, toggle_at_right};
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use loop_core::format as fmt;
use crate::pages::page::{Group, Page};
use loop_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page::new(PageId::Settings, "Settings", "gearshape", Group::Foot, render);

#[derive(Default)]
pub struct SettingsState {
    pub login_note: Option<String>,
    /// The login item's status and when it was asked for.
    login: std::cell::Cell<Option<(SMAppServiceStatus, f64)>>,
}

/// The login item's status. Asking is a round trip to a system service, milliseconds each time,
/// so the answer is kept for a few seconds instead of asked on every pass.
fn login_status(state: &SettingsState) -> SMAppServiceStatus {
    let now = loop_core::sys::now();
    if let Some((s, at)) = state.login.get() && now - at < 5.0 {
        return s;
    }
    let s = unsafe { SMAppService::mainAppService().status() };
    state.login.set(Some((s, now)));
    s
}

fn login_needs_approval(state: &SettingsState) -> bool {
    login_status(state) == SMAppServiceStatus::RequiresApproval
}

fn open_login_settings() {
    unsafe { SMAppService::openSystemSettingsLoginItems() };
}

/// Turns the login item on or off. Returns what went wrong, in plain words, if macOS refuses.
fn set_login(state: &SettingsState, enabled: bool) -> Option<String> {
    let service = unsafe { SMAppService::mainAppService() };
    let result = unsafe { if enabled { service.registerAndReturnError() } else { service.unregisterAndReturnError() } };
    state.login.set(None);
    result.err().map(|_| "macOS didn't allow that. Move Loop to the Applications folder and try again.".to_string())
}

/// The one step only System Settings can take, ending at `right`, left of a control.
fn allow(ui: &mut Ui, key: &str, right: f64, mid: f64, click: Action) {
    allow_link_end(ui, key, "Allow in System Settings", right, mid, click);
}

/// Whether this Mac has a battery: the reading's say once it is in, before it the registry's.
fn battery_here(app: &App) -> bool {
    static BUILT_IN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if app.store.has_data { app.store.snapshot.battery.present } else { *BUILT_IN.get_or_init(loop_core::specs::has_battery) }
}

fn available(app: &App, r: MenuBarReading) -> bool {
    let s = &app.store.snapshot;
    // Before the first reading: what Apple silicon Macs all report, and a battery as the registry has it.
    let known = app.store.has_data;
    match r {
        MenuBarReading::Gpu => !known || s.gpu.available,
        MenuBarReading::Battery => battery_here(app),
        MenuBarReading::Power => if known { s.battery.system_power.is_some() } else { battery_here(app) },
        MenuBarReading::Temperature => !known || s.sensors.hottest().is_some(),
        MenuBarReading::Cpu | MenuBarReading::Memory | MenuBarReading::Network => true,
    }
}

/// A reading's key on the Menu bar card: its page's icon and the letters the menu bar item labels
/// it with.
fn reading_key(r: MenuBarReading) -> (&'static str, &'static str) {
    match r {
        MenuBarReading::Cpu => ("cpu", "CPU"),
        MenuBarReading::Memory => ("memorychip", "RAM"),
        MenuBarReading::Gpu => ("cube", "GPU"),
        MenuBarReading::Temperature => ("thermometer.medium", "TMP"),
        MenuBarReading::Network => ("arrow.up.arrow.down", "NET"),
        MenuBarReading::Power => ("bolt", "PWR"),
        MenuBarReading::Battery => ("battery.100percent", "BAT"),
    }
}

/// The icon of a kind of alert, as a switch for its notifications.
fn kind_symbol(kind: AlertKind) -> &'static str {
    match kind {
        AlertKind::Memory => "memorychip",
        AlertKind::Cpu => "cpu",
        AlertKind::Heat => "thermometer.high",
        AlertKind::Disk => "internaldrive",
        AlertKind::Battery => "battery.50percent",
    }
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let mut cy = y + page_title(ui, PAGE.title, x, y, w);
    if let Some(note) = &app.page_state.settings.login_note {
        cy += size::GAP_HALF;
        cy += status_note(ui, "set.login.note", role::ERROR, note, "Loop can open at login only from the Applications folder", None, x, cy, w);
    }
    cy += GUTTER;
    let mut cards: Vec<fn(&App, &mut Ui, f64, f64, f64) -> f64> = vec![general, menu_bar];
    // Only a Mac with a camera notch has the notch summary to set.
    if crate::app::notch_present(app.mtm) {
        cards.push(notch);
    }
    cards.extend([alerts as fn(&App, &mut Ui, f64, f64, f64) -> f64, history]);
    for (i, card) in cards.into_iter().enumerate() {
        if i > 0 {
            cy += GUTTER;
        }
        cy += card(app, ui, x, cy, w);
    }
    cy - y
}

/// What Loop does at login and launch, how often it reads, and in what unit.
fn general(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    let battery = battery_here(app);
    let approval = login_needs_approval(&app.page_state.settings);
    let enabled = approval || login_status(&app.page_state.settings) == SMAppServiceStatus::Enabled;
    section(ui, "gearshape", "General", x, y, w, |r| {
        let flip = action(move |app: &mut App| {
            app.page_state.settings.login_note = set_login(&app.page_state.settings, !enabled);
            if login_needs_approval(&app.page_state.settings) && !enabled {
                open_login_settings();
            }
        });
        r.row("set.login", "Open at login", None, false, Some(flip.clone()), |ui, right, mid| {
            let t = toggle_at_right(ui, "set.login", right, mid, enabled, Some(flip));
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
                r.idle_switch(name, &format!("Loop already updates every {BATTERY_INTERVAL} seconds or less often"), key, s.slow_on_battery);
            } else {
                r.switch(name, Some(&format!("On battery, readings slow to one every {BATTERY_INTERVAL} seconds")), key, field!(s, slow_on_battery), false);
            }
        }
        r.choice("Temperature", None, "set.unit", &["°C", "°F"], &[false, true], field!(s, fahrenheit), 0, false);
        r.choice("Network speed", Some("Internet speeds are usually given in Mbps"), "set.bits", &["MB/s", "Mbps"], &[false, true], field!(s, network_bits), 0, false);
    })
}

/// The summary that opens from the camera notch: whether it does, then, while it does, a key for
/// each reading it can show and whether it shows the alert going on.
fn notch(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    section(ui, "menubar.rectangle", "Notch", x, y, w, |r| {
        r.switch("Open on hover", None, "set.notch", field!(s, notch_summary), false);
        if s.notch_summary {
            let keys: Vec<ActionKey> = NotchReading::ALL
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    let m = *m;
                    let (symbol, name) = notch_key(m);
                    ActionKey { key: format!("set.notch.{i}"), symbol, mark: KeyMark::On(s.notch_readings.contains(&m)), name, tip: (name != m.label()).then(|| m.label()), click: change(move |s| s.toggle_notch(m)) }
                })
                .collect();
            r.add(|ui, x, y, w| action_keys(ui, &keys, keys.len(), x, y, w));
            r.switch("Alerts", None, "set.notch.alert", field!(s, notch_alert), false);
            r.switch("Open on its own", None, "set.notch.peek", field!(s, notch_peek), false);
        }
    })
}

/// The symbol and short name on a notch reading's key.
fn notch_key(r: NotchReading) -> (&'static str, &'static str) {
    match r {
        NotchReading::Cpu => ("cpu", "CPU"),
        NotchReading::Memory => ("memorychip", "RAM"),
        NotchReading::Gpu => ("cube", "GPU"),
        NotchReading::Network => ("arrow.up.arrow.down", "NET"),
        NotchReading::Disk => ("internaldrive", "DSK"),
        NotchReading::Storage => ("externaldrive", "STO"),
        NotchReading::Battery => ("battery.100percent", "BAT"),
        NotchReading::Temperature => ("thermometer.medium", "TMP"),
    }
}

/// The menu bar item as it looks now, on a strip of dark menu bar, then a key for each reading it
/// can show, in one line.
fn menu_bar(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    let offered: Vec<MenuBarReading> = MenuBarReading::ALL.iter().copied().filter(|r| available(app, *r)).collect();
    section(ui, "display", "Menu bar", x, y, w, |r| {
        r.add(|ui, x, y, w| preview(app, ui, x, y, w));
        let keys: Vec<ActionKey> = offered
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let m = *m;
                let (symbol, name) = reading_key(m);
                ActionKey { key: format!("set.show.{i}"), symbol, mark: KeyMark::On(s.menu_bar_readings.contains(&m)), name, tip: (name != m.label()).then(|| m.label()), click: change(move |s| s.toggle(m)) }
            })
            .collect();
        r.add(|ui, x, y, w| action_keys(ui, &keys, keys.len(), x, y, w));
    })
}

/// The menu bar item as a dark menu bar shows it, centred on a strip sunk into the card.
/// Returns the height.
fn preview(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let img = crate::status::image(&crate::status::look(&app.store, crate::status::Bar { dark: true, awake: crate::toggles::awake::is_on() }));
    image_strip(ui, &img, x, y, w)
}

/// When Loop raises an alert, then whether it sends a notification, and for which kinds.
fn alerts(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let s = app.store.settings.clone();
    let battery = battery_here(app);
    let denied = app.store.notifications_denied;
    let notify_on = s.notifications && !denied;
    let temps = [85.0, 95.0, 105.0];
    let temp_labels: Vec<String> = temps.iter().map(|t| fmt::temperature(*t, s.fahrenheit)).collect();
    let temp_labels: Vec<&str> = temp_labels.iter().map(String::as_str).collect();
    section(ui, "exclamationmark.triangle", "Alerts", x, y, w, |r| {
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
        r.row("set.notify", "Send notifications", Some("Alerts always show in Loop; this also notifies you"), false, click, |ui, right, mid| {
            let t = toggle_at_right(ui, "set.notify", right, mid, notify_on, (!denied).then_some(flip));
            if denied {
                allow(ui, "set.notify.allow", t.x - 14.0, mid, action(|_| {
                    let id = crate::app::bundle_identifier().unwrap_or_default();
                    crate::app::open_url(&format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={id}"));
                }));
            }
        });
        let kinds: Vec<ActionKey> = AlertKind::ALL
            .into_iter()
            .map(|kind| ActionKey { key: format!("set.kinds.{}", kind.raw()), symbol: kind_symbol(kind), mark: KeyMark::On(!s.is_muted(kind)), name: kind.label(), tip: None, click: change(move |s| s.toggle_muted(kind)) })
            .collect();
        // Which kinds notify, shown only while notifications are sent.
        if notify_on {
            r.add(|ui, x, y, w| action_keys(ui, &kinds, kinds.len(), x, y, w));
        }
    })
}

/// How long minute readings are kept, how many there are, and the way to delete them.
fn history(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let days = app.store.settings.history_days;
    let records = app.store.minute_records();
    let oldest = records.first().map(|r| r.timestamp);
    let saved = records.len();
    let dsel = KEEP_DAYS.iter().position(|d| *d == days).unwrap_or(1);
    // What clearing deletes, said on hover: how much is kept, as a span of time.
    let kept = oldest.map(|_| format!("{} of readings", fmt::duration(saved as f64 * 60.0)));
    section(ui, "clock", "History", x, y, w, |r| {
        r.row("set.history", "Keep readings for", None, false, None, |ui, right, mid| keep_for(ui, right, mid, days, dsel, oldest));
        r.row("set.clear", "Clear history", kept.as_deref(), false, None, |ui, right, mid| {
            let label = "Clear";
            let bw = button_width(ui, None, label);
            let clear = action(|_| {
                crate::app::confirm_then("Delete all history?", "All saved readings and alerts will be deleted. This can't be undone.", "Delete", |app| {
                    app.store.clear_history();
                    app.refresh();
                });
            });
            let h = size::SMALL;
            button(ui, "set.clear", Rect::new(right - bw, mid - h / 2.0, bw, h), None, label, oldest.is_some().then_some(clear));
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
            let loses = oldest.is_some_and(|o| o < loop_core::sys::now() - d as f64 * 86400.0);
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
