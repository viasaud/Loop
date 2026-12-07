//! What a page tells the rest of Loop about itself, in one place: each page's folder declares
//! one `Page`, and `pages::ALL` lists them in the sidebar's order.

use crate::app::{App, SearchField};
use crate::store::{ChartRange, Store};
use crate::ui::ctx::Ui;
use loop_core::link::PageId;
use loop_core::ioreport::ChipPart;

/// Where a page stands in the sidebar: under a heading, or pinned at the foot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Monitor,
    Hardware,
    Tools,
    /// Over the sidebar's card, apart from the groups, and not in the View menu.
    Foot,
}

impl Group {
    /// The heading the group starts under in the sidebar.
    pub fn heading(self) -> &'static str {
        match self {
            Group::Monitor => "MONITOR",
            Group::Hardware => "HARDWARE",
            Group::Tools => "TOOLS",
            Group::Foot => "",
        }
    }
}

/// What a page needs read while it is on show, beyond what every page gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "one switch per optional read, each set by the page on show")]
pub struct Reads {
    /// Developer tools' processes (language servers, build daemons and the like).
    pub developer: bool,
    /// Each app's traffic, which is measured only while such a page is open (and a little after).
    pub app_traffic: bool,
    /// Clock speeds and residency of one part of the chip.
    pub chip: Option<ChipPart>,
    /// Every sensor, not only the chip's (the USB-C ports among them).
    pub all_sensors: bool,
    /// Temperatures at the full pace, the SMC's own every few seconds.
    pub temperatures: bool,
    /// The SSD's temperature and lifetime counts.
    pub drive_health: bool,
    pub memory_detail: bool,
    /// The battery pack's own detail, its temperature among it.
    pub battery_detail: bool,
    pub network_detail: bool,
}

impl Reads {
    pub const NONE: Reads = Reads {
        developer: false,
        app_traffic: false,
        chip: None,
        all_sensors: false,
        temperatures: false,
        drive_health: false,
        memory_detail: false,
        battery_detail: false,
        network_detail: false,
    };
}

/// A native search field a page places, by name: its placeholder, and which field it is to the
/// window's delegate.
pub type Field = (&'static str, &'static str, SearchField);

/// One page of the window, as the sidebar, the View menu, the store and the sampler see it.
pub struct Page {
    pub id: PageId,
    /// Its name, in the sidebar and the View menu.
    pub title: &'static str,
    /// Its symbol, in the sidebar and the View menu.
    pub symbol: &'static str,
    pub group: Group,
    /// Listed in the View menu with a number key.
    pub in_menu: bool,
    /// Draws the page at x, y across w, under the page margin; returns its height.
    pub render: fn(&mut App, &mut Ui, f64, f64, f64) -> f64,
    /// What it reads again each time the window moves to it.
    pub opened: fn(&mut App),
    /// A key pressed while the page has the keyboard: up and down walk the pages unless the page
    /// takes the keys itself. Returns whether it was used.
    pub key: fn(&mut App, u16) -> bool,
    /// False while this Mac has nothing to show on it.
    pub available: fn(&Store) -> bool,
    /// Its live figure in the sidebar, or nothing.
    pub figure: fn(&Store) -> String,
    pub reads: Reads,
    /// Whether an alert (by its id) is explained on this page.
    pub explains: fn(&str) -> bool,
    /// The range its chart starts at until one is chosen.
    pub first_range: ChartRange,
    /// The live ranges its chart offers.
    pub live_ranges: fn(&Store) -> &'static [ChartRange],
    /// The native search fields it places.
    pub fields: &'static [Field],
    /// Puts a made-up state on show for snapshots, by its name: `--<page>-case <name>`.
    pub fake: fn(&str),
}

impl Page {
    /// A page with nothing beyond its name, symbol, group and drawing: shown on every Mac, in the
    /// View menu, reading nothing of its own. A page's folder overrides the rest it needs.
    pub const fn new(id: PageId, title: &'static str, symbol: &'static str, group: Group, render: fn(&mut App, &mut Ui, f64, f64, f64) -> f64) -> Page {
        Page {
            id,
            title,
            symbol,
            group,
            in_menu: !matches!(group, Group::Foot),
            render,
            opened: |_| {},
            key: crate::app::sidebar::key,
            available: |_| true,
            figure: |_| String::new(),
            reads: Reads::NONE,
            explains: |_| false,
            first_range: ChartRange::Minute,
            live_ranges: |_| &ChartRange::LIVE,
            fields: &[],
            fake: |_| {},
        }
    }
}
