//! The icons named in the core all have a Hugeicon, and each draws at the stroke asked for.

use velm_core::{hugeicons, mole};

#[test]
fn core_symbols_are_covered() {
    let mut used: Vec<&str> = mole::Task::ALL.iter().map(|t| t.symbol()).collect();
    used.extend([
        "velm.mole",
        "memorychip.fill",
        "memorychip",
        "cpu",
        "chart.line.uptrend.xyaxis",
        "gauge.with.dots.needle.100percent",
        "thermometer.high",
        "internaldrive",
        "battery.50percent",
    ]);
    for symbol in used {
        let svg = hugeicons::svg(symbol, 1.75).unwrap_or_else(|| panic!("{symbol}"));
        assert!(svg.contains("stroke-width=\"1.75\"") || !svg.contains("stroke-width"), "{symbol}");
        assert!(svg.starts_with("<svg") && svg.ends_with("</svg>"), "{symbol}");
    }
}
