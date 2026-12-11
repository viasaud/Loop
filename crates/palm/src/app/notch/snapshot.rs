//! The notch's pictures for `--snapshot`: the panel open on a made-up notch, as each state, and at
//! the worst data it can be fed.

use super::{App, CanvasView, Cell, Geo, Instant, Layout, Mode, NSPoint, NSRect, NSSize, Painter, Peek, Peeking, Pid, QuitRow, Retained, Severity, Surface, Tweens, active_alerts, window_size};

pub(in crate::app) fn snapshot_peek_view(app: &mut App, peek: Peek) -> Retained<CanvasView> {
    app.notch.peeking = Some(Peeking { peek, since: Instant::now(), mostly: Cell::new(None), slot: 0, previous: None });
    snapshot_view(app)
}

pub(in crate::app) fn snapshot_quit_view(app: &mut App) -> Retained<CanvasView> {
    app.notch.mode = Mode::Quit;
    snapshot_view(app)
}

pub(in crate::app) fn snapshot_calendar_view(app: &mut App, offset: i32) -> Retained<CanvasView> {
    app.notch.mode = Mode::Calendar;
    app.notch.month = offset;
    snapshot_view(app)
}

/// For a development snapshot: the panel open, on a made-up notch, in a view of its own.
pub(in crate::app) fn snapshot_view(app: &mut App) -> Retained<CanvasView> {
    let geo = Geo { mid_x: 0.0, top_y: 0.0, notch_w: 190.0, notch_h: 32.0 };
    app.notch.geo = Some(geo);
    app.notch.open = true;
    app.notch.sprung = None;
    app.notch.tweens = Tweens::default();
    if active_alerts(&app.store.insights).is_empty() {
        let since = app.store.snapshot.date - 600.0;
        app.store.insights.push(palm_core::insights::Insight { id: "cpu.saturated".into(), severity: Severity::Warning, title: "CPU is saturated".into(), detail: String::new(), symbol: String::new(), since, app_id: None, grew: None });
    }
    let layout = Layout::new(app, &Painter::new(true), geo);
    let panel = (layout.w, layout.h);
    app.notch.layout = Some(layout);
    app.notch.size = panel;
    let (w, h) = window_size(panel);
    let view = CanvasView::new(app.mtm, Surface::Notch);
    view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w + 40.0, h + 20.0)));
    view
}

/// A state of the data the notch is shown at its worst in: readings at their extremes (with lots
/// of storage free, or almost none), ten long-named heavy apps, or no apps.
#[derive(Clone, Copy)]
pub(in crate::app) enum Worst {
    Readings,
    ReadingsLow,
    Quit,
    QuitEmpty,
}

thread_local! {
    static SAVED: std::cell::RefCell<Option<(palm_core::models::Snapshot, Vec<palm_core::insights::Insight>, Vec<crate::settings::NotchReading>, bool)>> = const { std::cell::RefCell::new(None) };
}

fn app_row(pid: Pid, name: &str, bundle: Option<&str>, cpu: f64, mb: u64) -> QuitRow {
    QuitRow { pid, name: name.into(), bundle: bundle.map(str::to_owned), cpu, memory: mb * 1_048_576 }
}

/// For a development snapshot: the panel at its worst `case`, fed made-up data.
pub(in crate::app) fn snapshot_worst_view(app: &mut App, case: Worst) -> Retained<CanvasView> {
    use palm_core::models::{SensorGroup, TemperatureReading};
    const GIB: f64 = 1_073_741_824.0;
    let st = &mut app.store;
    SAVED.with(|s| *s.borrow_mut() = Some((st.snapshot.clone(), st.insights.clone(), st.settings.notch_readings.clone(), st.settings.notch_alert)));
    st.has_data = true;
    st.settings.notch_readings = crate::settings::NotchReading::ALL.to_vec();
    st.settings.notch_alert = true;
    let s = &mut st.snapshot;
    (s.cpu.user, s.cpu.system) = (0.7, 0.3);
    s.memory.total = s.memory.total.max(16 * 1_073_741_824);
    (s.memory.app, s.memory.wired, s.memory.compressed) = (s.memory.total / 10_000 * 9_999, 0, 0);
    (s.gpu.available, s.gpu.utilization) = (true, 1.0);
    (s.network.down_rate, s.network.up_rate) = (999.0 * GIB / 1024.0, 24.0 * GIB / 1024.0);
    (s.disk.read_rate, s.disk.write_rate) = (2.0 * GIB, 0.4 * GIB);
    let free: u64 = if matches!(case, Worst::ReadingsLow) { 3_000_000_000 } else { 12_345_000_000_000 };
    if let Some(boot) = s.disk.volumes.iter_mut().find(|v| v.is_boot) {
        (boot.total, boot.available) = (boot.total.max(free * 2), free);
    }
    (s.battery.present, s.battery.percent) = (true, 1);
    s.sensors.temperatures = vec![TemperatureReading { name: "CPU die".into(), group: SensorGroup::Cpu, celsius: 105.0, key: String::new(), vendor: None, own: false }];
    let since = s.date - 600.0;
    let title = "Microsoft Visual Studio Code - Insiders: memory grew 1023.99 MB or more in 59m";
    st.insights = vec![palm_core::insights::Insight { id: "growth.code".into(), severity: Severity::Critical, title: title.into(), detail: String::new(), symbol: "chart.line.uptrend.xyaxis".into(), since, app_id: None, grew: None }];
    app.notch.mode = if matches!(case, Worst::Quit | Worst::QuitEmpty) { Mode::Quit } else { Mode::Readings };
    app.notch.fake_apps = match case {
        Worst::Quit => {
            let safari = Some("/Applications/Safari.app");
            let rows = [
                ("Microsoft Visual Studio Code - Insiders", safari, 312.5, 2400),
                ("Adobe Photoshop 2026", safari, 99.9, 1800),
                ("Microsoft Remote Desktop", None, 0.05, 310),
                ("Safari", safari, 0.0, 540),
                ("Notes", safari, 120.0, 95),
                ("Xcode", safari, 45.5, 3100),
                ("Slack", safari, 12.0, 820),
                ("Spotify", safari, 0.0, 260),
                ("Final Cut Pro", safari, 88.8, 1500),
                ("Activity Monitor", safari, 0.05, 140),
                ("Zoom", safari, 5.0, 410),
            ];
            Some(rows.into_iter().zip(1..).map(|((name, bundle, cpu, mb), pid)| app_row(pid, name, bundle, cpu, mb)).collect())
        }
        Worst::QuitEmpty => Some(Vec::new()),
        Worst::Readings | Worst::ReadingsLow => None,
    };
    snapshot_view(app)
}

/// Puts the real readings back and the notch on the readings, after any of the snapshots above.
pub(in crate::app) fn snapshot_done(app: &mut App) {
    if let Some((snapshot, insights, readings, alert)) = SAVED.with(|s| s.borrow_mut().take()) {
        app.store.snapshot = snapshot;
        app.store.insights = insights;
        app.store.settings.notch_readings = readings;
        app.store.settings.notch_alert = alert;
    }
    app.notch.fake_apps = None;
    app.notch.peeking = None;
    app.notch.mode = Mode::Readings;
}
