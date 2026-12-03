//! The Sensors page's readings on this Mac, live. Each is checked against a second source
//! wherever the Mac has one: the SMC read again over a connection of its own (temperatures,
//! fans, ports), the SMC's own maxima for the die sensors, the battery's gauge against its
//! thermistors, the charger's power three ways, the registry's own list of sensors, and
//! `notifyutil` for the thermal pressure. A reading with no second source (the lid, the light)
//! is held to its limits. The sampler's own rules (what it reads when, and how long a range
//! lasts) are checked with a clock the test moves. Each check is repeated, as one agreeing read
//! proves little; they run one at a time and load nothing. A check whose source this Mac lacks
//! passes without asserting. The pure parts are checked exactly in `sensor_parts.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use velm_core::battery::BatterySampler;
use velm_core::models::{SensorGroup, SensorSnapshot, TemperatureReading, ThermalPressure};
use velm_core::sampler::{Sampler, SamplerOptions};
use velm_core::sensors::{describe, describe_smc, plausible, reading_order, SensorSampler, SensorScope, Smc, REST_INTERVAL};
use velm_core::sys::{self, ioreg};

/// The live checks take turns with one sampler, warmed up once: a sampler's first reading waits
/// a second or so for the SMC's key list, and six of them starting at once (each walking it)
/// warm the chip by several degrees within milliseconds, which is both load these tests must not
/// put on the Mac and enough to split two paths read moments apart. Checks that move the clock
/// share it too: a clock set back makes every reading due at once (`sensors::due`).
fn live() -> MutexGuard<'static, Option<SensorSampler>> {
    static LIVE: Mutex<Option<SensorSampler>> = Mutex::new(None);
    let mut turn = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    if turn.is_none() {
        *turn = Some(ready_sampler());
    }
    turn
}

/// Long enough between repeats for HID sensors to have moved, short enough to keep the run quick.
fn pause() {
    std::thread::sleep(Duration::from_millis(150));
}

/// A sampler reading everything at every call, once the SMC's key list (walked on a thread of
/// its own, about a second) has come in, so SMC rows are in the reading.
fn ready_sampler() -> SensorSampler {
    let mut sampler = SensorSampler::new();
    let start = Instant::now();
    while !read(&mut sampler).temperatures.iter().any(|t| t.vendor.is_none()) && start.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(100));
    }
    sampler
}

fn read(sampler: &mut SensorSampler) -> SensorSnapshot {
    sampler.sample(sys::now(), 0.0, 0.0, SensorScope::All)
}

// MARK: This Mac's readings

/// Every row is one sensor under a name of its own and reads a temperature a part could have;
/// the lid and the light read within their limits.
#[test]
fn every_row_is_one_plausible_sensor() {
    let mut live = live();
    let sampler = live.as_mut().unwrap();
    for _ in 0..3 {
        let snap = read(sampler);
        let mut names = HashSet::new();
        for t in &snap.temperatures {
            assert!(names.insert(t.name.clone()), "two rows are named {}", t.name);
            assert!(t.celsius > 0.0 && t.celsius < 130.0, "{} reads {}", t.name, t.celsius);
        }
        if let Some(a) = snap.lid_angle {
            assert!((0.0..=360.0).contains(&a), "lid at {a}°");
        }
        if let Some(lux) = snap.ambient_lux {
            assert!((0.0..200_000.0).contains(&lux), "{lux} lux");
        }
        pause();
    }
}

/// What each SMC row shows is what its key holds: read over a connection of the test's own just
/// before and just after the sampler's read, its key brackets the row's value to within one
/// step. A row given another key's value, or a key decoded wrongly, falls outside.
#[test]
fn smc_rows_are_their_keys() {
    let mut live = live();
    let sampler = live.as_mut().unwrap();
    let Some(mut smc) = Smc::open() else { return };
    let mut checked = 0;
    for _ in 0..3 {
        let keys: Vec<String> = read(sampler).temperatures.iter().filter(|t| t.vendor.is_none()).map(|t| t.key.clone()).collect();
        let before: HashMap<String, f64> = keys.iter().filter_map(|k| Some((k.clone(), smc.read_number(k)?))).collect();
        let snap = read(sampler);
        let after: HashMap<String, f64> = keys.iter().filter_map(|k| Some((k.clone(), smc.read_number(k)?))).collect();
        for t in snap.temperatures.iter().filter(|t| t.vendor.is_none()) {
            let (Some(&b), Some(&a)) = (before.get(&t.key), after.get(&t.key)) else { continue };
            let (low, high) = (a.min(b) - 0.25, a.max(b) + 0.25);
            assert!((low..=high).contains(&t.celsius), "{} ({}) shows {:.3}, its key read {b:.3} then {a:.3}", t.name, t.key, t.celsius);
            checked += 1;
        }
        pause();
    }
    if Smc::open().is_some_and(|mut s| s.has_key("TN00")) {
        assert!(checked > 0, "no SMC rows to check on a Mac whose SMC has temperature keys");
    }
}

/// The die sensors read through HID agree with the SMC's own record of them: the hottest HID die
/// against the hottest the SMC keeps for its three power managers (TPDX, TRDX, TUDX). The SMC
/// refreshes those once a second, likely smoothed, while HID reads the sensor at the moment, and
/// a die under load moves several degrees in a second: right after a refresh the two still
/// differ by up to 3 °C either way, and while the chip cools after work the smoothed figure
/// lags above the moment's for seconds on end (−1.6 °C over eight pairs in a row). So each pair
/// is read just after the SMC's refresh, and the average gap of six pairs must be within 2.5 °C:
/// swings cancel, an offset doesn't. This catches a die read about 4 °C wrong (a wrong unit,
/// decoding or sensor family), not one read 1 °C wrong: the HID path has no finer second source.
#[test]
fn die_sensors_agree_with_the_smc() {
    let Some(mut smc) = Smc::open() else { return };
    let hottest = |smc: &mut Smc| ["TPDX", "TRDX", "TUDX"].iter().filter_map(|k| smc.read_number(k)).reduce(f64::max);
    let mut gaps = Vec::new();
    let start = Instant::now();
    // The waits poll only the SMC (three keys, a fraction of a millisecond), so the shared
    // sampler is taken only for the HID read and the other checks run in between; a pair whose
    // HID read came more than a quarter second after the refresh (another check had the sampler)
    // is not a pair.
    while gaps.len() < 6 && start.elapsed() < Duration::from_secs(40) {
        let Some(stale) = hottest(&mut smc) else { return };
        let waiting = Instant::now();
        let mut fresh = stale;
        while fresh == stale && waiting.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
            fresh = hottest(&mut smc).unwrap_or(stale);
        }
        let refreshed = Instant::now();
        let snap = read(live().as_mut().unwrap());
        if refreshed.elapsed() > Duration::from_millis(250) {
            continue;
        }
        let Some(hid) = snap.temperatures.iter().filter(|t| t.vendor.as_deref().is_some_and(|v| v.contains("tdie"))).map(|t| t.celsius).reduce(f64::max) else { return };
        gaps.push((hid - fresh, hid, fresh));
    }
    assert!(gaps.len() >= 6, "only {} pairs in 40 s", gaps.len());
    let mean = gaps.iter().map(|g| g.0).sum::<f64>() / gaps.len() as f64;
    assert!(mean.abs() <= 2.5, "average gap {mean:.2} °C between the hottest HID die and the SMC's; each (gap, HID, SMC): {gaps:?}");
}

/// The battery read two ways agrees: the gas gauge's own sensors, through HID, and the SMC's
/// thermistors on the pack (TB0T and on) sit within 2 °C of each other, and of the temperature
/// the gauge reports through IOKit where the Mac gives one (this M5 Pro doesn't).
#[test]
fn the_battery_agrees_two_ways() {
    let mut live = live();
    let sampler = live.as_mut().unwrap();
    let mut battery = BatterySampler::default();
    for _ in 0..3 {
        let snap = read(sampler);
        let rows: Vec<&TemperatureReading> = snap.temperatures.iter().filter(|t| t.group == SensorGroup::Battery).collect();
        let gauge: Vec<&&TemperatureReading> = rows.iter().filter(|t| t.vendor.is_some()).collect();
        let pack: Vec<&&TemperatureReading> = rows.iter().filter(|t| t.vendor.is_none()).collect();
        for g in &gauge {
            for p in &pack {
                assert!((g.celsius - p.celsius).abs() <= 2.0, "{} reads {:.2} °C, {} {:.2} °C", g.name, g.celsius, p.name, p.celsius);
            }
        }
        if let Some(iokit) = battery.sample(sys::now(), false).temperature {
            for t in &rows {
                assert!((t.celsius - iokit).abs() <= 2.0, "{} reads {:.2} °C, the gauge through IOKit {iokit:.2} °C", t.name, t.celsius);
            }
        }
        pause();
    }
}

/// With a charger in, its port's power agrees with two other sources. The SMC's own DC-in power
/// (PDTR), a key of its own read just after, agrees to 2% on every read: the precise check. The
/// battery gauge (SystemPowerIn, SystemVoltageIn) is a separate chip that publishes every 12 to
/// 60 seconds a figure that is not the moment's (56.28 W published while the port read 46.41),
/// so only its voltage, which the charger holds steady, is held to 2%, and its power to within
/// half again either way: enough to catch the wrong port, unit or key, not a few percent.
#[test]
fn the_chargers_power_agrees_three_ways() {
    let mut live = live();
    let sampler = live.as_mut().unwrap();
    let Some(mut smc) = Smc::open() else { return };
    let mut battery = BatterySampler::default();
    for _ in 0..3 {
        let snap = read(sampler);
        let Some(port) = snap.ports.iter().find(|p| p.is_live() && p.watts() > 5.0 && p.partner.as_deref().is_some_and(|p| p.contains("charger"))) else { return };
        let watts = port.watts();
        if let Some(dc_in) = smc.read_number("PDTR") {
            assert!((watts - dc_in).abs() <= dc_in * 0.02, "port {} shows {watts:.2} W, the SMC's DC-in {dc_in:.2} W", port.id);
        }
        if let Some(d) = battery.sample(sys::now(), true).detail {
            if let Some(volts) = d.input_volts {
                assert!((port.volts - volts).abs() <= volts * 0.02, "port {} shows {:.2} V, the gauge's input {volts:.2} V", port.id, port.volts);
            }
            if let Some(input) = d.input_watts {
                assert!(watts <= input * 1.5 && watts >= input / 1.5, "port {} shows {watts:.2} W, the gauge's input {input:.2} W", port.id);
            }
        }
        pause();
    }
}

/// Each fan is the SMC's, as it has no second source: as many as FNum says, each speed bracketed by its F?Ac key read just
/// before and just after, its limits exactly F?Mn and F?Mx, its target F?Tg (none when under 1),
/// and "manual" exactly when F?md is 1.
#[test]
fn fans_are_their_keys() {
    let mut live = live();
    let sampler = live.as_mut().unwrap();
    let Some(mut smc) = Smc::open() else { return };
    for _ in 0..3 {
        let count = smc.read_number("FNum").unwrap_or(0.0) as usize;
        let before: Vec<Option<f64>> = (0..count).map(|i| smc.read_number(&format!("F{i}Ac"))).collect();
        let fans = read(sampler).fans;
        let after: Vec<Option<f64>> = (0..count).map(|i| smc.read_number(&format!("F{i}Ac"))).collect();
        assert_eq!(fans.len(), count.min(8), "FNum says {count}");
        for fan in &fans {
            let i = fan.id;
            let (b, a) = (before[i].expect("its speed key"), after[i].expect("its speed key"));
            let (low, high) = (a.min(b).max(0.0) - 50.0, a.max(b).max(0.0) + 50.0);
            assert!((low..=high).contains(&fan.rpm), "fan {i} at {} rpm, F{i}Ac read {b} then {a}", fan.rpm);
            assert_eq!(fan.min_rpm, smc.read_number(&format!("F{i}Mn")).unwrap_or(0.0), "fan {i}'s lowest");
            assert_eq!(fan.max_rpm, smc.read_number(&format!("F{i}Mx")).unwrap_or(0.0), "fan {i}'s highest");
            if let Some(target) = fan.target_rpm {
                assert!(target >= 1.0, "fan {i}'s target {target}");
            }
            assert_eq!(fan.manual, smc.read_number(&format!("F{i}md")) == Some(1.0), "fan {i}'s manual flag");
            // Turning, it is within its own limits, give or take what a spin-up overshoots.
            if fan.rpm >= 1.0 && fan.max_rpm > 0.0 {
                assert!(fan.rpm <= fan.max_rpm * 1.05 && fan.rpm >= fan.min_rpm * 0.8, "fan {i} at {} rpm, outside {}–{}", fan.rpm, fan.min_rpm, fan.max_rpm);
            }
        }
        pause();
    }
}

/// The ports are the SMC's: one for each D?JV key from D1 to D9, each with its own bus keys
/// (D?JV, D?JI) bracketed by reads just before and after, or, for the one port a charger feeds
/// while its own keys read nothing, the SMC's DC-in (VD0R, ID0R). A partner is named only while
/// its bus is powered, and is then the port's D?DE text.
#[test]
fn ports_are_their_keys() {
    let mut live = live();
    let sampler = live.as_mut().unwrap();
    let Some(mut smc) = Smc::open() else { return };
    let ids: Vec<usize> = (1..=9).filter(|n| smc.has_key(&format!("D{n}JV"))).collect();
    for _ in 0..3 {
        let key = |smc: &mut Smc, k: &str| smc.read_number(k).filter(|v| v.is_finite()).unwrap_or(0.0);
        let before: Vec<(f64, f64)> = ids.iter().map(|n| (key(&mut smc, &format!("D{n}JV")), key(&mut smc, &format!("D{n}JI")).abs())).collect();
        let dc_before = (key(&mut smc, "VD0R"), key(&mut smc, "ID0R").abs());
        let ports = read(sampler).ports;
        let after: Vec<(f64, f64)> = ids.iter().map(|n| (key(&mut smc, &format!("D{n}JV")), key(&mut smc, &format!("D{n}JI")).abs())).collect();
        let dc_after = (key(&mut smc, "VD0R"), key(&mut smc, "ID0R").abs());
        assert_eq!(ports.iter().map(|p| p.id).collect::<Vec<_>>(), ids, "one port for each D?JV key");
        let within = |v: f64, a: f64, b: f64, slack: f64| v >= a.min(b) - slack && v <= a.max(b) + slack;
        for (i, port) in ports.iter().enumerate() {
            let (own_b, own_a) = (before[i], after[i]);
            let own = within(port.volts, own_b.0.max(0.0), own_a.0.max(0.0), 0.05) && within(port.amps, own_b.1, own_a.1, 0.05);
            let fed = own_b.0 < 0.5 && within(port.volts, dc_before.0, dc_after.0, 0.05) && within(port.amps, dc_before.1, dc_after.1, 0.05);
            assert!(own || fed, "port {} shows {:.3} V {:.3} A; its keys {own_b:?} then {own_a:?}, DC-in {dc_before:?} then {dc_after:?}", port.id, port.volts, port.amps);
            if port.is_live() {
                let text = smc.read_text(&format!("D{}DE", port.id)).filter(|t| !t.is_empty());
                assert_eq!(port.partner, text, "port {}'s partner", port.id);
            } else {
                assert_eq!(port.partner, None, "port {} has no power, so no partner", port.id);
            }
        }
        let fed = ports.iter().filter(|p| p.is_live() && before[ids.iter().position(|&n| n == p.id).unwrap()].0 < 0.5).count();
        assert!(fed <= 1, "the DC-in was given to {fed} ports");
        pause();
    }
}

// MARK: Every sensor, and only real ones

/// Every HID temperature service the registry lists (found through IOKit, not through the HID
/// event system the sampler uses) is a row, as many rows as services for each name and key,
/// except the calibration channel, the gauge sensors the SMC also keeps, and services that read
/// nothing (the power stages, unpowered at −9,201 °C; the light sensor's thermometer, not a
/// number), which the sampler must then report as silent. No row is a service the registry
/// doesn't list.
#[test]
fn every_hid_sensor_is_shown() {
    let mut live = live();
    let mut listed: HashMap<(String, String), usize> = HashMap::new();
    ioreg::for_each("IOHIDEventService", |entry| {
        let int = |k: &str| ioreg::property(entry, k).and_then(|v| v.as_i64());
        if int("PrimaryUsagePage") != Some(0xff00) || int("PrimaryUsage") != Some(5) {
            return;
        }
        let Some(product) = ioreg::property(entry, "Product").and_then(|v| v.as_str().map(str::to_string)) else { return };
        let key = int("LocationID").and_then(|c| velm_core::sensors::smc_key_text(c as u32)).unwrap_or_default();
        *listed.entry((product, key)).or_insert(0) += 1;
    });
    if listed.is_empty() {
        return;
    }
    let sampler = live.as_mut().unwrap();
    let snap = read(sampler);
    let mut shown: HashMap<(String, String), usize> = HashMap::new();
    for t in snap.temperatures.iter().filter(|t| t.vendor.is_some()) {
        *shown.entry((t.vendor.clone().unwrap(), t.key.clone())).or_insert(0) += 1;
    }
    let mut silent: HashMap<(String, String), usize> = HashMap::new();
    for k in sampler.silent_services() {
        *silent.entry(k).or_insert(0) += 1;
    }
    let smc_keys: HashSet<&str> = snap.temperatures.iter().filter(|t| t.vendor.is_none()).map(|t| t.key.as_str()).collect();
    for ((product, key), &count) in &listed {
        let rows = shown.get(&(product.clone(), key.clone())).copied().unwrap_or(0);
        let calibration = describe(product).is_none();
        let mirrored = key.len() == 4 && key.starts_with("TG") && key.ends_with('B') && smc_keys.contains(format!("TB{}T", &key[2..3]).as_str());
        if calibration || mirrored {
            assert_eq!(rows, 0, "{product} ({key}) is shown though it is a calibration channel or a copy");
        } else {
            let quiet = silent.get(&(product.clone(), key.clone())).copied().unwrap_or(0);
            assert_eq!(rows + quiet, count, "{product} ({key}): {count} services listed, {rows} shown, {quiet} silent");
        }
    }
    for (vendor, key) in shown.keys() {
        assert!(listed.contains_key(&(vendor.clone(), key.clone())), "{vendor} ({key}) is shown but not listed");
    }
}

/// Every SMC temperature key Velm can name (from a key-list walk of the test's own) that holds a
/// temperature a part could read is a row, and every SMC row is such a key.
#[test]
fn every_named_smc_key_is_shown() {
    let mut live = live();
    let Some(mut smc) = Smc::open() else { return };
    let named: Vec<String> = smc.keys().into_iter().filter(|k| describe_smc(k).is_some()).collect();
    if named.is_empty() {
        return;
    }
    let sampler = live.as_mut().unwrap();
    let snap = read(sampler);
    let rows: HashSet<&str> = snap.temperatures.iter().filter(|t| t.vendor.is_none()).map(|t| t.key.as_str()).collect();
    for key in &named {
        // Read twice around nothing else, so a key that answers is a key the sampler read too.
        if smc.read_number(key).is_some_and(plausible) && smc.read_number(key).is_some_and(plausible) {
            assert!(rows.contains(key.as_str()), "{key} reads a temperature but has no row");
        }
    }
    for key in &rows {
        assert!(named.iter().any(|k| k == key), "{key} is a row but not a key Velm names");
    }
}

/// Each row's name and group are the ones its source gives it: an SMC row exactly
/// `describe_smc`'s for its key, a HID row starting with `describe`'s name for its vendor name
/// and in its group. The rows are in order (by group, then as people read them), and the
/// headline is the hottest chip row out of as many as `chip_count` says.
#[test]
fn rows_are_named_grouped_and_ordered() {
    let mut live = live();
    let sampler = live.as_mut().unwrap();
    let snap = read(sampler);
    for t in &snap.temperatures {
        match &t.vendor {
            None => assert_eq!(describe_smc(&t.key), Some((t.name.clone(), t.group)), "{} ({})", t.name, t.key),
            Some(v) => {
                let (name, group) = describe(v).expect("a shown service has a name");
                assert!(t.name.starts_with(&name), "{} from “{v}” should start with {name}", t.name);
                assert_eq!(t.group, group, "{}", t.name);
            }
        }
    }
    let group = |g: SensorGroup| SensorGroup::ALL.iter().position(|&x| x == g).unwrap();
    for pair in snap.temperatures.windows(2) {
        let order = group(pair[0].group).cmp(&group(pair[1].group)).then_with(|| reading_order(&pair[0], &pair[1]));
        assert_ne!(order, std::cmp::Ordering::Greater, "{} is listed before {}", pair[0].name, pair[1].name);
    }
    let chip: Vec<&TemperatureReading> = snap.temperatures.iter().filter(|t| t.group.is_chip()).collect();
    if !chip.is_empty() {
        let hottest = chip.iter().map(|t| t.celsius).fold(f64::MIN, f64::max);
        assert_eq!(snap.hottest().map(|h| h.celsius), Some(hottest));
        assert_eq!(snap.chip_count(), chip.len());
    }
}

// MARK: What is read when

/// Within its interval the sampler hands back its last reading untouched; asked for every
/// sensor while it last read only the chip's, it reads again at once.
#[test]
fn readings_are_reused_until_due_or_widened() {
    let mut live = live();
    let sampler = live.as_mut().unwrap();
    let t = sys::now() + 1000.0;
    let first = sampler.sample(t, 1.5, 3.0, SensorScope::Chip);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(sampler.sample(t + 0.5, 1.5, 3.0, SensorScope::Chip), first, "read again before its interval");
    std::thread::sleep(Duration::from_millis(400));
    let widened = sampler.sample(t + 1.0, 1.5, 3.0, SensorScope::All);
    // 170 sensors in steps of 0.08 °C don't all read the same 800 ms later.
    assert_ne!(widened.temperatures, first.temperatures, "asked for every sensor, it handed back the chip-only reading");
}

/// A clock set back (by hand, or by a time sync) doesn't freeze the readings: the first reading
/// after it is a fresh one, not the last one handed back again, and its SMC rows are read anew
/// too: after one of them has refreshed in the SMC (once a second), its row has the new value.
#[test]
fn a_clock_set_back_reads_afresh() {
    let mut live = live();
    let sampler = live.as_mut().unwrap();
    let ahead = sampler.sample(sys::now() + 3600.0, 1.5, 3.0, SensorScope::All);
    let Some(row) = ahead.temperatures.iter().find(|t| t.vendor.is_none() && t.group.is_chip()).cloned() else { return };
    let Some(mut smc) = Smc::open() else { return };
    let start = Instant::now();
    let mut now_reads = smc.read_number(&row.key);
    while now_reads == Some(row.celsius) && start.elapsed() < Duration::from_millis(1500) {
        std::thread::sleep(Duration::from_millis(10));
        now_reads = smc.read_number(&row.key);
    }
    let back = sampler.sample(sys::now(), 1.5, 3.0, SensorScope::All);
    let after = smc.read_number(&row.key);
    assert_ne!(back.temperatures, ahead.temperatures, "an hour back, it handed back the reading from an hour ahead");
    let shown = back.temperatures.iter().find(|t| t.name == row.name).map(|t| t.celsius);
    assert!(shown == now_reads || shown == after, "{} ({}) shows {shown:?}; its key read {:?} an hour ahead, {now_reads:?} then {after:?} since", row.name, row.key, row.celsius);
}

/// With only the chip asked for, the other sensors keep their last reading, untouched, until
/// `REST_INTERVAL` has passed; then every sensor is read once more. The chip's rows are read
/// each time.
#[test]
fn the_rest_is_read_once_a_minute() {
    let mut live = live();
    let sampler = live.as_mut().unwrap();
    let rest = |s: &SensorSnapshot| s.temperatures.iter().filter(|t| !SensorScope::Chip.reads(t.group)).map(|t| (t.name.clone(), t.celsius)).collect::<Vec<_>>();
    let chip = |s: &SensorSnapshot| s.temperatures.iter().filter(|t| t.group.is_chip()).map(|t| t.celsius).collect::<Vec<_>>();
    let t = sys::now() + 2000.0;
    let all = sampler.sample(t, 0.0, 0.0, SensorScope::All);
    if rest(&all).is_empty() {
        return;
    }
    let mut chip_changed = false;
    for step in 1..=4 {
        std::thread::sleep(Duration::from_millis(300));
        let only_chip = sampler.sample(t + step as f64 * 5.0, 0.0, 0.0, SensorScope::Chip);
        assert_eq!(rest(&only_chip), rest(&all), "the other sensors were read again {}s in", step * 5);
        chip_changed |= chip(&only_chip) != chip(&all);
        assert_eq!(only_chip.ports, all.ports, "the ports were read again");
        assert_eq!(only_chip.lid_angle, all.lid_angle, "the lid was read again");
    }
    assert!(chip_changed, "the chip's rows were never read again");
    // Past the interval, everything is read: the rows are all still there.
    let later = sampler.sample(t + REST_INTERVAL + 25.0, 0.0, 0.0, SensorScope::Chip);
    let names = |s: &SensorSnapshot| s.temperatures.iter().map(|t| t.name.clone()).collect::<HashSet<_>>();
    assert_eq!(names(&later), names(&all));
}

/// Each sensor keeps its name and group when the sampler reloads its list of services (every
/// five minutes): the three die sensors under one name and key are told apart by registry order,
/// which the reload must not reshuffle.
#[test]
fn names_outlast_a_reload() {
    let mut live = live();
    let sampler = live.as_mut().unwrap();
    let t = sys::now() + 3000.0;
    let names = |s: &SensorSnapshot| s.temperatures.iter().map(|r| (r.name.clone(), r.group, r.key.clone(), r.vendor.clone())).collect::<HashSet<_>>();
    let before = names(&sampler.sample(t, 0.0, 0.0, SensorScope::All));
    for step in 1..=2 {
        let after = names(&sampler.sample(t + step as f64 * 301.0, 0.0, 0.0, SensorScope::All));
        assert_eq!(after.symmetric_difference(&before).collect::<Vec<_>>(), Vec::<&(String, SensorGroup, String, Option<String>)>::new(), "rows changed across a reload");
        pause();
    }
}

/// The thermal pressure is what macOS's own `notifyutil` reads for the same notification, read
/// just before and just after, and the thermal state that apps are told never claims more
/// trouble than the pressure does.
#[test]
fn the_pressure_is_the_systems() {
    let mut live = live();
    let notifyutil = || -> Option<ThermalPressure> {
        let out = sys::run_tool("/usr/bin/notifyutil", &["-g", "com.apple.system.thermalpressurelevel"], Duration::from_secs(5))?;
        let level = String::from_utf8(out).ok()?.split_whitespace().last()?.parse::<u64>().ok()?;
        // <libkern/OSThermalNotification.h>, written out here rather than through the mapping
        // under test.
        Some(match level {
            0 => ThermalPressure::Nominal,
            1 => ThermalPressure::Moderate,
            2 => ThermalPressure::Heavy,
            3 => ThermalPressure::Trapping,
            4 => ThermalPressure::Sleeping,
            _ => panic!("notifyutil gave level {level}, outside OSThermalPressureLevel"),
        })
    };
    let sampler = live.as_mut().unwrap();
    for _ in 0..3 {
        let before = notifyutil();
        let snap = sampler.sample(sys::now(), 0.0, 0.0, SensorScope::Chip);
        let after = notifyutil();
        if before.is_none() && after.is_none() {
            return;
        }
        assert!(snap.pressure == before || snap.pressure == after, "Velm reads {:?}, notifyutil {before:?} then {after:?}", snap.pressure);
        if snap.pressure == Some(ThermalPressure::Nominal) {
            assert!(snap.thermal <= velm_core::models::ThermalLevel::Fair, "nominal pressure, but a {:?} thermal state", snap.thermal);
        }
        pause();
    }
}

/// The whole sampler, as the app runs it with the Sensors page open, hands every sensor through:
/// the same rows a sensor sampler of its own reads, and, where the battery's gauge gives no
/// temperature, the battery's from its first row.
#[test]
fn the_app_gets_every_sensor() {
    let mut live = live();
    let options = SamplerOptions { sensors: SensorScope::All, sensor_interval: 0.0, smc_interval: 0.0, ..SamplerOptions::default() };
    let mut sampler = Sampler::new();
    let start = Instant::now();
    let mut s = sampler.sample(&options);
    while !s.sensors.temperatures.iter().any(|t| t.vendor.is_none()) && start.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(300));
        s = sampler.sample(&options);
    }
    let own = read(live.as_mut().unwrap());
    let names = |t: &[TemperatureReading]| t.iter().map(|t| t.name.clone()).collect::<HashSet<_>>();
    assert_eq!(names(&s.sensors.temperatures), names(&own.temperatures));
    if s.battery.present && let Some(t) = s.battery.temperature {
        let rows: Vec<f64> = s.sensors.temperatures.iter().filter(|r| r.group == SensorGroup::Battery).map(|r| r.celsius).collect();
        if BatterySampler::default().sample(sys::now(), false).temperature.is_none() {
            assert_eq!(rows.first().copied(), Some(t), "the battery's temperature is its first row");
        }
    }
}
