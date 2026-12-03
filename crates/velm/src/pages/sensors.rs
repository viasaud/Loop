//! The Sensors page: the hottest part of the chip over time, then each group of sensors by its
//! hottest reading beside the fans and the USB-C ports. Every sensor is read on its own; the
//! page shows what a person can act on: how hot each part runs, and how hard the fans work.

use super::common::{fact_table, kind_table, table_stack, Fact, Figure, Kind};
use super::lead::{beside_list, lead, Stat};
use crate::app::App;
use crate::ui::chart::{load_color, temperature_bounds, time_label, zone_color, zone_of, Scale, Series, TimeChart};
use crate::ui::ctx::Ui;
use crate::ui::theme::{metrics, role, subject, Color};
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::link::PageId as Page;
use velm_core::models::{FanReading, SensorGroup, SensorSnapshot, TemperatureReading, ThermalLevel};

/// A temperature's zones from the bottom up, in °C: a condition, so healthy green while the chip
/// is comfortable, a warning from 70, an error as it nears the point where macOS starts holding
/// it back.
pub fn heat_zones() -> Vec<(f64, Color)> {
    vec![(f64::NEG_INFINITY, role::HEALTHY), (70.0, role::WARNING), (95.0, role::ERROR)]
}

/// A temperature's colour: its line, its meter's lit ticks and its dot.
pub fn heat_color(celsius: f64) -> Color {
    zone_color(&heat_zones(), celsius)
}

/// The sensors page's dot: the hotter of what the sensors read and what macOS says of it, so a
/// Mac being held back never shows calm, and the dot always matches a colour of the line.
pub fn sensors_dot(celsius: f64, thermal: ThermalLevel) -> Color {
    let zones = heat_zones();
    let by_heat = if celsius.is_nan() { 0 } else { zone_of(&zones, celsius) };
    // macOS's word as the zone it matches: fair a warning, serious or critical an error.
    let by_state = match thermal {
        ThermalLevel::Nominal => 0,
        ThermalLevel::Fair => 1,
        ThermalLevel::Serious | ThermalLevel::Critical => 2,
    };
    zones[by_heat.max(by_state).min(zones.len() - 1)].1
}

/// How far along a temperature is, from room temperature to as hot as a Mac's chip runs.
fn heat_fraction(celsius: f64) -> f64 {
    ((celsius - 20.0) / (105.0 - 20.0)).clamp(0.0, 1.0)
}

/// A temperature's figure: to a tenth, its meter and ink by its heat.
fn heat_figure(celsius: f64, f: bool) -> Figure {
    Figure { text: fmt::temperature_tenths(celsius, f), fraction: heat_fraction(celsius), active: true, color: heat_color(celsius) }
}

/// The sensors, gathered into what a person would recognise, each group's readings in order.
fn sensor_groups(s: &SensorSnapshot) -> Vec<(SensorGroup, Vec<&TemperatureReading>)> {
    SensorGroup::ALL
        .into_iter()
        .map(|g| (g, s.temperatures.iter().filter(|t| t.group == g).collect::<Vec<_>>()))
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

/// The sensors page, laid out as the other hardware pages are: the hottest reading as one big
/// figure over its line, then the groups of sensors beside the fans and ports.
pub fn sensors(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Sensors);
    let s = &st.snapshot.sensors;
    let f = st.settings.fahrenheit;
    let t = |c: f64| fmt::temperature(c, f);
    let tenths = |c: f64| fmt::temperature_tenths(c, f);
    let thermal = s.thermal;
    // The system's own finer word for it when it gives one, else ProcessInfo's.
    let state = match s.pressure {
        Some(p) => format!("thermal pressure is {}", p.label().to_lowercase()),
        None => format!("thermal state is {}", thermal.label().to_lowercase()),
    };
    let hottest = s.hottest();
    let now = hottest.map_or(f64::NAN, |r| r.celsius);

    let points = st.series_steps(MetricKey::Temperature, range, 360);
    let all = st.series(MetricKey::Temperature, range, usize::MAX);
    let axis = temperature_bounds(f, all.iter().map(|p| p.value).chain(hottest.map(|h| h.celsius)).reduce(f64::max));
    let mut chart = TimeChart::new("sensors.chart", vec![Series::new("Hottest", heat_color(now), points)], range.seconds(), st.snapshot.date);
    chart.zones = heat_zones();
    chart.scale = Scale::Fixed(axis.1);
    chart.baseline = axis.0;
    chart.format = &t;
    chart.empty_text = "No temperature readings";

    let stats = [
        Stat::peak(st, MetricKey::Temperature, range, tenths),
        Stat { tip: Some(format!("The hottest sensor {}, weighted by time", super::lead::span(st, range, "over"))), ..Stat::average(st, MetricKey::Temperature, range, tenths) },
    ];
    let dot = sensors_dot(now, thermal);
    // Where the heat is, by the part a person knows ("on the GPU"), not by a sensor's key.
    let read = |reading: Option<(f64, &[f64])>| match reading {
        Some((date, v)) => (tenths(v[0]), heat_color(v[0]), time_label(date, range.seconds())),
        None => match hottest {
            None => (thermal.label().into(), dot, format!("No temperature readings · {state}")),
            Some(h) => (tenths(now), dot, format!("Hottest: {} · {state}", h.group.label())),
        },
    };
    let (lead_h, _) = lead(ui, st, Page::Sensors, chart, &stats, read, x, y, w);
    // On the left the groups, then the lid and the light; on the right the fans and the USB-C
    // ports. macOS's word for the heat is in the caption.
    let facts = surroundings(s);
    let groups = |ui: &mut Ui, x, y, w| group_table(ui, s, f, x, y, w);
    let surroundings = |ui: &mut Ui, x, y, w| fact_table(ui, "sensors.fact", "Lid and light", &facts, x, y, w);
    let fans = |ui: &mut Ui, x, y, w| fan_table(ui, s, x, y, w);
    let ports = |ui: &mut Ui, x, y, w| if s.ports.is_empty() { 0.0 } else { port_table(ui, s, x, y, w) };
    lead_h + beside_list(ui, metrics::MIN_COLUMN, x, y + lead_h, w, |ui, x, y, w| table_stack(ui, x, y, w, &[&groups, &surroundings]), |ui, _, x, y, w| table_stack(ui, x, y, w, &[&fans, &ports]))
}

/// What a port's power-delivery controller calls its partner, as a person would write it:
/// "pd charger" is a PD charger.
fn partner_name(raw: &str) -> String {
    match raw.strip_prefix("pd ") {
        Some(rest) => format!("PD {rest}"),
        None => raw.to_string(),
    }
}

/// Each USB-C port: what its power-delivery controller calls the partner, the bus voltage and
/// current, and the power on it, whichever way it flows.
fn port_table(ui: &mut Ui, s: &SensorSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let kinds: Vec<Kind> = s
        .ports
        .iter()
        .map(|port| {
            let live = port.is_live();
            let watts = port.watts();
            let name = match (&port.partner, live) {
                (Some(p), true) => format!("Port {} · {}", port.id, partner_name(p)),
                _ => format!("Port {}", port.id),
            };
            // The row gives the port, its partner, volts and watts: the tip, the exact figures
            // behind them.
            let (amount, figure, tip) = if live {
                (format!("{:.2} V", port.volts), fmt::power(watts), format!("{:.3} V at {:.3} A", port.volts, port.amps))
            } else {
                ("No power".to_string(), "—".to_string(), String::new())
            };
            // Against 100 W, the most a USB-C cable carries without the extended power range.
            Kind::new(name, amount, tip, Figure::steady(figure, watts / 100.0, live, subject::POWER.main))
        })
        .collect();
    kind_table(ui, "sensors.port", "USB-C ports", Some("Power"), "", &kinds, None, x, y, w)
}

/// The lid's angle and the light around the Mac, as facts.
fn surroundings(s: &SensorSnapshot) -> Vec<Fact> {
    let mut facts = Vec::new();
    if let Some(a) = s.lid_angle {
        facts.push(Fact::new("Lid angle", format!("{}°", a.round() as i64), "Reported by the hinge sensor in whole degrees"));
    }
    if let Some(lux) = s.ambient_lux {
        facts.push(Fact::new("Ambient light", light_text(lux, s.light_kelvin), light_tip(lux, s.light_kelvin)));
    }
    facts
}

/// What the light's row rounds away: tenths of a lux in a bright room, and the colour to the
/// kelvin; nothing when the row already says it all.
fn light_tip(lux: f64, kelvin: Option<f64>) -> String {
    let k = kelvin.map(|k| fmt::count(fmt::whole(k)));
    match (lux >= 10.0, k) {
        (true, Some(k)) => format!("{lux:.1} lux, with a colour temperature of {k} K"),
        (true, None) => format!("{lux:.1} lux"),
        (false, Some(k)) => format!("Colour temperature: {k} K"),
        (false, None) => String::new(),
    }
}

/// The light around the Mac as the page writes it: a dim room told apart by tenths of a lux, a
/// bright one in whole lux, and its colour to the nearest 10 K when the sensor gives one.
fn light_text(lux: f64, kelvin: Option<f64>) -> String {
    let lux_text = if lux < 10.0 { format!("{lux:.1} lux") } else { format!("{} lux", fmt::count(fmt::whole(lux))) };
    let kelvin = kelvin.map_or_else(String::new, |k| format!(" · {} K", fmt::count(fmt::whole(k / 10.0) * 10)));
    format!("{lux_text}{kelvin}")
}

/// Each group of sensors as the memory page lists its kinds: how many sensors it has, then its
/// hottest reading as a tick meter and a figure, in the colour of its heat.
fn group_table(ui: &mut Ui, s: &SensorSnapshot, f: bool, x: f64, y: f64, w: f64) -> f64 {
    let t = |c: f64| fmt::temperature_tenths(c, f);
    let kinds: Vec<Kind> = sensor_groups(s)
        .iter()
        .map(|(group, readings)| {
            let name = group.label();
            let g = Spread::of(readings);
            // The row gives the group, its count and its hottest: the tip, the rest.
            let (amount, tip) = match readings.as_slice() {
                [one] => ("1 sensor".to_string(), if one.name.starts_with(name) { String::new() } else { one.name.clone() }),
                _ => (format!("{} sensors", readings.len()), format!("Coolest {}, average {}", t(g.coolest), t(g.mean))),
            };
            Kind::new(name, amount, tip, heat_figure(g.hottest, f))
        })
        .collect();
    kind_table(ui, "sensors.group", "Temperatures", Some("Hottest"), "No temperature readings", &kinds, None, x, y, w)
}

/// How a group's sensors read now: its coolest, its mean and its hottest.
#[derive(Debug, PartialEq)]
struct Spread {
    coolest: f64,
    mean: f64,
    hottest: f64,
}

impl Spread {
    /// Of a group's readings; all not-a-number for none.
    fn of(readings: &[&TemperatureReading]) -> Spread {
        if readings.is_empty() {
            return Spread { coolest: f64::NAN, mean: f64::NAN, hottest: f64::NAN };
        }
        let now = readings.iter().map(|r| r.celsius);
        Spread {
            coolest: now.clone().fold(f64::INFINITY, f64::min),
            mean: now.clone().sum::<f64>() / readings.len() as f64,
            hottest: now.fold(f64::NEG_INFINITY, f64::max),
        }
    }
}

/// A fan's figure: its speed as a whole percent of its top speed (the rpm beside it is exact),
/// its meter lit
/// that far while it turns and healthy green until it nears the top; a stopped fan is 0%, and a
/// fan whose top speed is unknown shows a dash.
fn fan_figure(fan: &FanReading) -> Figure {
    let on = fan.rpm >= 1.0;
    let share = if fan.max_rpm > 0.0 { (fan.rpm / fan.max_rpm).clamp(0.0, 1.0) } else { 0.0 };
    let text = match (fan.max_rpm > 0.0, on) {
        (false, _) => "—".into(),
        (true, false) => "0%".into(),
        (true, true) => format!("{}%", (share * 100.0).round() as i64),
    };
    let figure = Figure::steady(text, share, on, role::HEALTHY);
    Figure { color: load_color(role::HEALTHY, figure.fraction), ..figure }
}

/// The fans, each at its speed and what share of its top speed that is.
fn fan_table(ui: &mut Ui, s: &SensorSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let kinds: Vec<Kind> = s
        .fans
        .iter()
        .map(|fan| {
            let on = fan.rpm >= 1.0;
            let fig = fan_figure(fan);
            let rpm = |v: f64| format!("{} rpm", fmt::count(fmt::whole(v)));
            let amount = if on { rpm(fan.rpm) } else { "Off".to_string() };
            // The row gives the fan, its speed and its share of the top: the tip, the rest.
            let mut parts = Vec::new();
            if let Some(target) = fan.target_rpm {
                parts.push(format!("Target speed {}", rpm(target)));
            }
            if fan.max_rpm > 0.0 {
                parts.push(format!("Spins between {} and {} when running", fmt::count(fmt::whole(fan.min_rpm)), rpm(fan.max_rpm)));
            } else {
                parts.push("Top speed not reported".to_string());
            }
            if fan.manual {
                parts.push("Under manual control".to_string());
            }
            let tip = parts.join(". ");
            // The SMC numbers its fans from 0 (F0Ac, F1Ac); people count from 1.
            Kind::new(format!("Fan {}", fan.id + 1), amount, tip, fig)
        })
        .collect();
    kind_table(ui, "sensors.fan", "Fans", Some("% of max"), "No fans found", &kinds, None, x, y, w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use velm_core::models::PortReading;

    fn reading(name: &str, celsius: f64) -> TemperatureReading {
        TemperatureReading::new(name, SensorGroup::Cpu, celsius)
    }

    /// Green while the chip is comfortable, amber from 70 °C, red from 95 °C, at exactly those
    /// figures; the meter runs from room temperature to as hot as a chip runs.
    #[test]
    fn heat_takes_its_state_colour_at_its_thresholds() {
        assert_eq!(heat_color(69.99), role::HEALTHY);
        assert_eq!(heat_color(70.0), role::WARNING);
        assert_eq!(heat_color(94.99), role::WARNING);
        assert_eq!(heat_color(95.0), role::ERROR);
        assert_eq!(heat_color(-5.0), role::HEALTHY);
        assert_eq!(heat_fraction(20.0), 0.0);
        assert_eq!(heat_fraction(105.0), 1.0);
        assert_eq!(heat_fraction(62.5), 0.5);
        assert_eq!((heat_fraction(5.0), heat_fraction(130.0)), (0.0, 1.0));
    }

    /// The dot is the worse of the heat and macOS's word for it, so a Mac being held back never
    /// shows calm; with no reading it is macOS's word alone.
    #[test]
    fn the_dot_is_the_worse_of_heat_and_state() {
        assert_eq!(sensors_dot(50.0, ThermalLevel::Nominal), role::HEALTHY);
        assert_eq!(sensors_dot(50.0, ThermalLevel::Fair), role::WARNING);
        assert_eq!(sensors_dot(50.0, ThermalLevel::Serious), role::ERROR);
        assert_eq!(sensors_dot(50.0, ThermalLevel::Critical), role::ERROR);
        assert_eq!(sensors_dot(80.0, ThermalLevel::Nominal), role::WARNING);
        assert_eq!(sensors_dot(99.0, ThermalLevel::Fair), role::ERROR);
        assert_eq!(sensors_dot(f64::NAN, ThermalLevel::Nominal), role::HEALTHY);
        assert_eq!(sensors_dot(f64::NAN, ThermalLevel::Serious), role::ERROR);
    }

    #[test]
    fn a_reading_shows_tenths_its_meter_and_heat() {
        let fig = heat_figure(71.04, false);
        assert_eq!(fig.text, "71.0°C");
        assert_eq!(fig.color, role::WARNING);
        assert!(fig.active && (fig.fraction - (51.04 / 85.0)).abs() < 1e-12);
        assert_eq!(heat_figure(37.0, true).text, "98.6°F");
    }

    /// A group's figures: its coolest, mean and hottest now.
    #[test]
    fn a_group_spreads_from_its_coolest_to_its_hottest() {
        let (a, b, c) = (reading("a", 40.0), reading("b", 50.0), reading("c", 45.0));
        assert_eq!(Spread::of(&[&a, &b, &c]), Spread { coolest: 40.0, mean: 45.0, hottest: 50.0 });
        assert_eq!(Spread::of(&[&b]), Spread { coolest: 50.0, mean: 50.0, hottest: 50.0 });
        assert!(Spread::of(&[]).hottest.is_nan());
    }

    /// Every group with readings, in the page's order, each sensor once.
    #[test]
    fn groups_keep_every_sensor_once_in_order() {
        let mut s = SensorSnapshot::default();
        for (name, group) in [("Charger", SensorGroup::Charger), ("Chip die 1", SensorGroup::Cpu), ("SSD", SensorGroup::Storage), ("Chip die 2", SensorGroup::Cpu)] {
            s.temperatures.push(TemperatureReading::new(name, group, 40.0));
        }
        let groups = sensor_groups(&s);
        let shape: Vec<(SensorGroup, Vec<&str>)> = groups.iter().map(|(g, r)| (*g, r.iter().map(|t| t.name.as_str()).collect())).collect();
        assert_eq!(shape, [(SensorGroup::Cpu, vec!["Chip die 1", "Chip die 2"]), (SensorGroup::Storage, vec!["SSD"]), (SensorGroup::Charger, vec!["Charger"])]);
        assert!(sensor_groups(&SensorSnapshot::default()).is_empty());
    }

    /// A fan's figure: a whole percent of its top speed while it turns, 0% stopped, a dash
    /// with no top speed; its meter green until the top of its range.
    #[test]
    fn fans_show_their_share_of_top_speed() {
        let fan = |rpm: f64, max: f64| FanReading { id: 0, rpm, min_rpm: 2317.0, max_rpm: max, target_rpm: None, manual: false };
        let turning = fan_figure(&fan(2316.0, 7826.0));
        assert_eq!((turning.text.as_str(), turning.active), ("30%", true));
        assert!((turning.fraction - 2316.0 / 7826.0).abs() < 1e-12);
        assert_eq!(turning.color, role::HEALTHY);
        let stopped = fan_figure(&fan(0.0, 7826.0));
        assert_eq!((stopped.text.as_str(), stopped.fraction, stopped.active), ("0%", 0.0, false));
        assert_eq!(fan_figure(&fan(2316.0, 0.0)).text, "—");
        assert_eq!(fan_figure(&fan(9000.0, 7826.0)).text, "100%");
        assert_ne!(fan_figure(&fan(7800.0, 7826.0)).color, role::HEALTHY);
        // A fan barely turning still lights a tick.
        assert_eq!(fan_figure(&fan(5.0, 7826.0)).fraction, 0.01);
    }

    #[test]
    fn light_is_written_as_finely_as_it_matters() {
        assert_eq!(light_text(264.4, Some(4304.0)), "264 lux · 4,300 K");
        assert_eq!(light_text(0.0, None), "0.0 lux");
        assert_eq!(light_text(9.94, None), "9.9 lux");
        assert_eq!(light_text(12_345.6, Some(6505.0)), "12,346 lux · 6,510 K");
    }

    /// The lid and light are facts only when read.
    #[test]
    fn facts_appear_only_when_read() {
        let mut s = SensorSnapshot::default();
        assert!(surroundings(&s).is_empty());
        s.lid_angle = Some(112.4);
        s.ambient_lux = Some(264.4);
        let facts: Vec<(String, String)> = surroundings(&s).into_iter().map(|f| (f.name, f.value)).collect();
        assert_eq!(facts, [("Lid angle".to_string(), "112°".to_string()), ("Ambient light".to_string(), "264 lux".to_string())]);
    }

    #[test]
    fn partners_are_written_as_people_write_them() {
        assert_eq!(partner_name("pd charger"), "PD charger");
        assert_eq!(partner_name("usb device"), "usb device");
        assert_eq!(partner_name(""), "");
        assert!(PortReading { id: 2, partner: None, volts: 19.3, amps: 2.99 }.is_live());
    }
}
