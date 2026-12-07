//! The chip drawn: its package, the memory beside it, and the die with the CPU's clusters, the
//! fabric and the GPU's cores, each sized from what the Mac reports. Laid out on a 640 by 372
//! sheet and scaled to the card.

use crate::pages::kit::fitted;
use crate::ui::ctx::Ui;
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{Align, Path};
use crate::ui::theme::{palette, text, Color};
use crate::ui::widgets::write;

/// The sheet the drawing is laid out on.
const W: f64 = 640.0;
const H: f64 = 372.0;
const G5: Color = palette::GRAY_5;
const G6: Color = palette::GRAY_6;
const G7: Color = palette::GRAY_7;
const G8: Color = palette::GRAY_8;
const G9: Color = palette::GRAY_9;
/// The die's face.
const DIE: Color = palette::GRAY_0.mix(Color::BLACK, 0.3);

/// A cluster of cores of one kind sharing an L2 cache.
#[derive(Clone, Debug, PartialEq)]
pub struct Cluster {
    pub kind: usize,
    pub cores: i64,
    /// Its L2 in megabytes, when known.
    pub l2_mb: Option<f64>,
}

/// What a callout says: a title and a line under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub title: String,
    pub sub: String,
}

/// Everything the drawing needs; whatever is missing is left out.
#[derive(Default)]
pub struct Chip {
    /// The chip's name as etched on the die ("M5 PRO").
    pub etched: String,
    pub clusters: Vec<Cluster>,
    /// What each kind of core says, in order.
    pub kinds: Vec<Words>,
    pub gpu_cores: Option<i64>,
    pub gpu: Option<Words>,
    pub memory: Option<Words>,
    pub gpu_memory: Option<Words>,
}

fn kind_ink(i: usize) -> Color {
    palette::PARTS[i % palette::PARTS.len()]
}

/// Pencil, paper and the part being drawn: every coordinate is on the 640 by 372 sheet.
struct Pen<'a> {
    ui: &'a Ui<'a>,
    ox: f64,
    oy: f64,
    k: f64,
}

impl Pen<'_> {
    fn ink(&self, c: Color, op: f64) -> Color {
        c.alpha(op)
    }
    fn rect(&self, x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect::new(self.ox + x * self.k, self.oy + y * self.k, w.max(0.0) * self.k, h.max(0.0) * self.k)
    }
    fn pt(&self, x: f64, y: f64) -> Point {
        Point::new(self.ox + x * self.k, self.oy + y * self.k)
    }
    /// A rectangle: filled, outlined (the stroke centred on the edge, as drawn on paper), or both.
    fn r(&self, x: f64, y: f64, w: f64, h: f64, rx: f64, fill: Option<Color>, line: Option<(Color, f64)>, op: f64) {
        let rect = self.rect(x, y, w, h);
        if let Some(c) = fill {
            self.ui.p.fill_round(rect, rx * self.k, self.ink(c, op));
        }
        if let Some((c, sw)) = line {
            let half = sw * self.k / 2.0;
            self.ui.p.stroke_round(rect.inset(-half, -half), rx * self.k + half, self.ink(c, op), sw * self.k);
        }
    }
    fn fill(&self, x: f64, y: f64, w: f64, h: f64, rx: f64, c: Color, op: f64) {
        self.r(x, y, w, h, rx, Some(c), None, op);
    }
    fn outline(&self, x: f64, y: f64, w: f64, h: f64, rx: f64, c: Color, sw: f64, op: f64) {
        self.r(x, y, w, h, rx, None, Some((c, sw)), op);
    }
    fn l(&self, x1: f64, y1: f64, x2: f64, y2: f64, c: Color, sw: f64, op: f64) {
        self.ui.p.line(self.pt(x1, y1), self.pt(x2, y2), self.ink(c, op), sw * self.k);
    }
    /// A horizontal rule as a thin filled bar: cheaper than a stroke, and there are thousands.
    fn hl(&self, x1: f64, x2: f64, y: f64, c: Color, sw: f64, op: f64) {
        self.ui.p.fill_rect(self.rect(x1, y - sw / 2.0, x2 - x1, sw), self.ink(c, op));
    }
    fn dot(&self, x: f64, y: f64, rad: f64, c: Color, op: f64) {
        self.ui.p.circle(self.pt(x, y), rad * self.k, self.ink(c, op));
    }
    fn polyline(&self, pts: &[(f64, f64)], c: Color, sw: f64, op: f64) {
        let path = Path::new();
        for (i, &(x, y)) in pts.iter().enumerate() {
            if i == 0 { path.move_to(self.pt(x, y)) } else { path.line_to(self.pt(x, y)) }
        }
        self.ui.p.stroke(&path, self.ink(c, op), sw * self.k);
    }

    /// A part standing `lift` off what is under it: a tight contact shadow and a wide soft one,
    /// then its face.
    fn raised(&self, x: f64, y: f64, w: f64, h: f64, rx: f64, face: Color, line: Color, lift: f64) {
        let k = self.k;
        self.ui.p.shadow_round(self.rect(x, y, w, h), rx * k, &[(0.3 * lift * k, 0.6 * lift * k, 0.0, 0.35), (0.8 * lift * k, 2.5 * lift * k, -0.5 * lift * k, 0.3)]);
        self.r(x, y, w, h, rx, Some(face), Some((line, 1.0)), 1.0);
    }
    /// A core standing off the die: its shadow under an opaque face.
    fn keycap(&self, x: f64, y: f64, w: f64, h: f64) {
        let k = self.k;
        self.ui.p.shadow_round(self.rect(x, y, w, h), 1.5 * k, &[(0.5 * k, 1.0 * k, 0.0, 0.6), (1.0 * k, 3.0 * k, -0.5 * k, 0.4)]);
        self.fill(x, y, w, h, 1.5, DIE, 1.0);
    }

    /// An SRAM macro: banks of bit cells, a decoder spine down the middle of each bank and a
    /// sense-amp row.
    fn sram(&self, x: f64, y: f64, w: f64, h: f64, banks_x: usize, banks_y: usize) {
        self.r(x, y, w, h, 1.2, Some(palette::GRAY_0), Some((G5, 0.75)), 1.0);
        let bw = (w - 2.0 - (banks_x - 1) as f64 * 1.5) / banks_x as f64;
        let bh = (h - 2.0 - (banks_y - 1) as f64 * 1.5) / banks_y as f64;
        for j in 0..banks_y {
            for i in 0..banks_x {
                let (bx, by) = (x + 1.0 + i as f64 * (bw + 1.5), y + 1.0 + j as f64 * (bh + 1.5));
                let mut yy = by + 1.2;
                while yy < by + bh - 2.2 {
                    self.hl(bx + 1.0, bx + bw / 2.0 - 1.0, yy, G6, 0.6, 0.9);
                    self.hl(bx + bw / 2.0 + 1.0, bx + bw - 1.0, yy, G6, 0.6, 0.9);
                    yy += 1.6;
                }
                self.fill(bx + bw / 2.0 - 0.6, by + 0.8, 1.2, bh - 1.6, 0.0, G7, 0.8);
                self.fill(bx + 0.8, by + bh - 1.8, bw - 1.6, 1.0, 0.0, G7, 0.8);
            }
        }
    }

    /// A CPU core: L1 caches, fetch and decode, register file and schedulers, execution units.
    fn cpu_core(&self, x: f64, y: f64, w: f64, h: f64, c: Color) {
        self.keycap(x, y, w, h);
        self.fill(x, y, w, h, 1.5, c, 0.07);
        self.outline(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 1.5, c, 0.75, 0.75);
        let p = 1.8;
        let iw = w - 2.0 * p;
        self.sram(x + p, y + p, iw * 0.48, 5.4, 1, 1);
        self.sram(x + p + iw * 0.52, y + p, iw * 0.48, 5.4, 1, 1);
        let mut yy = y + p + 6.6;
        self.fill(x + p, yy, iw, 2.0, 0.4, c, 0.5);
        for i in 0..6 {
            self.fill(x + p + 0.6 + i as f64 * iw / 6.0, yy + 0.5, iw / 6.0 - 1.2, 1.0, 0.0, c, 0.9);
        }
        yy += 3.2;
        let rh = h - (yy - y) - p - 9.0;
        self.fill(x + p, yy, iw * 0.34, rh, 0.6, c, 0.28);
        for k in 0..((rh / 1.5).max(0.0) as usize) {
            self.hl(x + p + 0.6, x + p + iw * 0.34 - 0.6, yy + 0.8 + k as f64 * 1.5, c, 0.5, 0.6);
        }
        self.fill(x + p + iw * 0.38, yy, iw * 0.62, rh * 0.45, 0.6, c, 0.18);
        self.fill(x + p + iw * 0.38, yy + rh * 0.55, iw * 0.62, rh * 0.45, 0.6, c, 0.18);
        self.dot(x + p + iw * 0.69, yy + rh * 0.22, 1.0, c, 0.9);
        self.dot(x + p + iw * 0.69, yy + rh * 0.78, 1.0, c, 0.9);
        let yy = y + h - p - 7.6;
        let n = 4;
        let uw = (iw - (n - 1) as f64) / n as f64;
        for i in 0..n {
            self.fill(x + p + i as f64 * (uw + 1.0), yy, uw, 3.4, 0.5, c, 0.85);
        }
        for i in 0..3 {
            self.fill(x + p + i as f64 * (iw / 3.0) + 0.3, yy + 4.4, iw / 3.0 - 0.6, 2.4, 0.4, c, 0.45);
        }
    }

    /// A GPU core: four ALU partitions over their lanes, tile memory, texture and ray tracing.
    fn gpu_core(&self, x: f64, y: f64, w: f64, h: f64) {
        let c = palette::PEACH;
        self.keycap(x, y, w, h);
        self.fill(x, y, w, h, 1.5, c, 0.06);
        self.outline(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 1.5, c, 0.75, 0.7);
        let p = 1.8;
        let iw = w - 2.0 * p;
        let lanes = 4;
        // A short tile has room for its partitions only.
        if h < 20.0 {
            let lw = (iw - (lanes - 1) as f64) / lanes as f64;
            for i in 0..lanes {
                self.fill(x + p + i as f64 * (lw + 1.0), y + 1.5, lw, (h - 3.0).max(0.0), 0.5, c, 0.4);
            }
            return;
        }
        let lw = (iw - (lanes - 1) as f64) / lanes as f64;
        let (top, lh) = (y + p, h * 0.5);
        for i in 0..lanes {
            let lx = x + p + i as f64 * (lw + 1.0);
            self.fill(lx, top, lw, lh, 0.5, c, 0.16);
            let mut k = 0.0;
            while top + 1.0 + k * 1.5 < top + lh * 0.55 {
                self.hl(lx + 0.5, lx + lw - 0.5, top + 1.0 + k * 1.5, c, 0.5, 0.55);
                k += 1.0;
            }
            for m in 0..3 {
                self.fill(lx + 0.5, top + lh * 0.6 + m as f64 * (lh * 0.13), lw - 1.0, lh * 0.09, 0.2, c, 0.75);
            }
        }
        let mut yy = top + lh + 1.6;
        self.sram(x + p, yy, iw, 4.6, 2, 1);
        yy += 6.0;
        let rest = h - (yy - y) - p;
        self.fill(x + p, yy, iw * 0.55, rest, 0.5, c, 0.55);
        self.fill(x + p + iw * 0.6, yy, iw * 0.4, rest, 0.5, c, 0.3);
        self.dot(x + p + iw * 0.8, yy + rest / 2.0, 0.9, c, 1.0);
    }

    /// A memory package: its ball grid and a marking pad.
    fn memory(&self, x: f64, y: f64, w: f64, h: f64) {
        self.raised(x, y, w, h, 4.0, palette::GRAY_0, G5, 3.0);
        self.outline(x + 3.0, y + 3.0, w - 6.0, h - 6.0, 2.5, palette::GRAY_4, 0.5, 1.0);
        let (cols, rows) = (((w - 10.0) / 5.5) as usize, ((h - 14.0) / 5.5) as usize);
        for j in 0..rows {
            for i in 0..cols {
                self.dot(x + 5.5 + i as f64 * 5.5, y + 8.0 + j as f64 * 5.5, 0.85, G6, 1.0);
            }
        }
        self.fill(x + w / 2.0 - 7.0, y + h - 11.0, 14.0, 4.0, 1.0, palette::GRAY_4, 1.0);
    }

    /// A vertical bracket from y0 to y1 at x, its ends turned `face` points. Returns its middle.
    fn bracket(&self, x: f64, y0: f64, y1: f64, c: Color, face: f64) -> f64 {
        self.l(x, y0, x, y1, c, 1.0, 1.0);
        self.l(x, y0, x + 2.0 * face, y0, c, 1.0, 1.0);
        self.l(x, y1, x + 2.0 * face, y1, c, 1.0, 1.0);
        (y0 + y1) / 2.0
    }
}

/// Where a callout stands: which side of the sheet its words are on.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
}

/// A callout: words at the side, a leader to a dot on the drawing.
struct Callout {
    words: Words,
    side: Side,
    /// Where the words' first line sits, and where the leader ends.
    ty: f64,
    target: (f64, f64),
    ink: Color,
}

/// The least between one label's title and the next on a side.
const LABEL_GAP: f64 = 40.0;

/// Moves the labels of each side apart so their titles stand at least `LABEL_GAP` from each
/// other, keeping them on the sheet; the leaders bend to reach their targets.
fn spread(callouts: &mut [Callout]) {
    for side in [Side::Left, Side::Right] {
        let mut at: Vec<usize> = (0..callouts.len()).filter(|&i| callouts[i].side == side).collect();
        at.sort_by(|&a, &b| callouts[a].ty.total_cmp(&callouts[b].ty));
        for w in 1..at.len() {
            callouts[at[w]].ty = callouts[at[w]].ty.max(callouts[at[w - 1]].ty + LABEL_GAP);
        }
        // Whatever was pushed past the sheet's foot is pulled back up.
        let last = H - 30.0;
        for w in (0..at.len()).rev() {
            let limit = if w + 1 == at.len() { last } else { callouts[at[w + 1]].ty - LABEL_GAP };
            callouts[at[w]].ty = callouts[at[w]].ty.min(limit);
        }
    }
}

/// The die's and the package's geometry on the sheet.
struct Plan {
    ix: f64,
    iw: f64,
    /// Where each cluster stands: its top, and the height of every cluster.
    cluster_ys: Vec<f64>,
    ch: f64,
    gy: f64,
    gb: f64,
}

/// Draws the chip across `w` at x, y. Returns its height.
pub fn draw(ui: &Ui, chip: &Chip, x: f64, y: f64, w: f64) -> f64 {
    let k = w / W;
    let ox = x;

    // The sheet's geometry.
    let (px, py, pw, ph) = (154.0, 10.0, 332.0, 352.0);
    let (mw, mh) = (42.0, 232.0);
    let my = py + (ph - mh) / 2.0;
    let (ml, mr) = (px + 16.0, px + pw - 16.0 - mw);
    let (dx, dy, dh) = (ml + mw + 20.0, py + 30.0, ph - 60.0);
    let dw = mr - 20.0 - dx;
    let phy_w = 9.0;
    let (ix0, ix1) = (dx + 8.0, dx + dw - 8.0);
    let ix = ix0 + phy_w + 5.0;
    let iw = ix1 - phy_w - 5.0 - ix;
    let iy = dy + 14.0;
    let n = chip.clusters.len().max(1) as f64;
    let (cg, ch) = (5.0, (112.0 - (n - 1.0) * 5.0).div_euclid(n).clamp(16.0, 34.0));
    let cluster_ys: Vec<f64> = (0..chip.clusters.len()).map(|i| iy + i as f64 * (ch + cg)).collect();
    let cpu_bottom = iy + chip.clusters.len() as f64 * (ch + cg) - cg;
    let (fy, fh) = (cpu_bottom + 6.0, 16.0);
    let gy = fy + fh + 6.0;
    let gb = dy + dh - 14.0;
    let plan = Plan { ix, iw, cluster_ys, ch, gy, gb };

    // Callouts, and the place on the drawing each points at.
    let span = |kind: usize| -> Option<(f64, f64)> {
        let at: Vec<usize> = (0..chip.clusters.len()).filter(|&i| chip.clusters[i].kind == kind).collect();
        Some((plan.cluster_ys[*at.first()?], plan.cluster_ys[*at.last()?] + ch))
    };
    let bx = ix - 3.0;
    let gx = ix + iw + 3.0;
    let mut callouts = Vec::new();
    for (i, words) in chip.kinds.iter().enumerate() {
        if let Some((y0, y1)) = span(i) {
            callouts.push(Callout { words: words.clone(), side: Side::Left, ty: (y0 + y1) / 2.0 + 4.0, target: (bx, (y0 + y1) / 2.0), ink: kind_ink(i) });
        }
    }
    if let Some(words) = &chip.memory {
        callouts.push(Callout { words: words.clone(), side: Side::Left, ty: my + mh - 30.0, target: (ml + mw / 2.0, my + mh - 34.0), ink: G9 });
    }
    if let Some(words) = &chip.gpu_memory {
        callouts.push(Callout { words: words.clone(), side: Side::Right, ty: my + 34.0, target: (mr + mw / 2.0, my + 30.0), ink: G9 });
    }
    let gpu_mid = (gy + gb) / 2.0;
    if let (Some(words), Some(_)) = (&chip.gpu, chip.gpu_cores) {
        callouts.push(Callout { words: words.clone(), side: Side::Right, ty: gpu_mid + 4.0, target: (gx, gpu_mid), ink: palette::PEACH });
    }

    spread(&mut callouts);
    let pen = Pen { ui, ox, oy: y, k };
    package(&pen, (px, py, pw, ph));
    pen.memory(ml, my, mw, mh);
    pen.memory(mr, my, mw, mh);
    traces(&pen, (ml, mr, mw), (my, mh), (dx, dy, dw, dh));
    die(&pen, (dx, dy, dw, dh), phy_w, &chip.etched);
    cpu(&pen, chip, &plan, bx);
    fabric(&pen, &plan, fy, fh);
    gpu(&pen, chip, &plan, gx);
    for c in &callouts {
        callout(&pen, c);
    }
    H * k
}

/// The package: pin-1 chamfer, an inner ring and a row of capacitors above and below.
fn package(p: &Pen, (px, py, pw, ph): (f64, f64, f64, f64)) {
    p.raised(px, py, pw, ph, 14.0, palette::GRAY_0.mix(palette::GRAY_1, 0.5), G5, 5.0);
    p.outline(px + 4.0, py + 4.0, pw - 8.0, ph - 8.0, 11.0, palette::GRAY_3, 1.0, 1.0);
    let chamfer = Path::new();
    chamfer.move_to(p.pt(px + 9.0, py + 22.0));
    chamfer.line_to(p.pt(px + 9.0, py + 9.0));
    chamfer.line_to(p.pt(px + 22.0, py + 9.0));
    chamfer.close();
    p.ui.p.fill(&chamfer, p.ink(G6, 1.0));
    for i in 0..16 {
        let x = px + 40.0 + i as f64 * 16.6;
        for y in [py + 8.0, py + ph - 13.0] {
            p.r(x, y, 9.0, 5.0, 1.0, Some(palette::GRAY_4), Some((G6, 0.5)), 1.0);
            p.fill(x, y, 2.2, 5.0, 0.0, G8, 1.0);
            p.fill(x + 6.8, y, 2.2, 5.0, 0.0, G8, 1.0);
        }
    }
}

/// Fanned traces from the die's edges to the memory packages.
fn traces(p: &Pen, (ml, mr, mw): (f64, f64, f64), (my, mh): (f64, f64), (dx, dy, dw, dh): (f64, f64, f64, f64)) {
    for k in 0..13 {
        let kf = k as f64;
        let yy = dy + 38.0 + kf * (dh - 76.0) / 12.0;
        let m = my + 20.0 + kf * (mh - 40.0) / 12.0;
        p.polyline(&[(dx - 3.0, yy), (dx - 9.0, yy), (ml + mw + 6.0, m), (ml + mw, m)], G5, 0.7, 0.9);
        p.polyline(&[(dx + dw + 3.0, yy), (dx + dw + 9.0, yy), (mr - 6.0, m), (mr, m)], G5, 0.7, 0.9);
    }
}

/// The die: its frame, pad ring, corner marks, memory interfaces and etched name.
fn die(p: &Pen, (dx, dy, dw, dh): (f64, f64, f64, f64), phy_w: f64, etched: &str) {
    p.outline(dx - 4.0, dy - 4.0, dw + 8.0, dh + 8.0, 6.0, palette::GRAY_4, 1.0, 1.0);
    p.raised(dx, dy, dw, dh, 4.0, DIE, G6, 3.0);
    for i in 0..((dw - 10.0) / 4.5) as usize {
        let x = dx + 6.0 + i as f64 * 4.5;
        p.fill(x, dy + 2.0, 2.0, 3.0, 0.0, G5, 1.0);
        p.fill(x, dy + dh - 5.0, 2.0, 3.0, 0.0, G5, 1.0);
    }
    for i in 0..((dh - 10.0) / 4.5) as usize {
        let y = dy + 6.0 + i as f64 * 4.5;
        p.fill(dx + 2.0, y, 3.0, 2.0, 0.0, G5, 1.0);
        p.fill(dx + dw - 5.0, y, 3.0, 2.0, 0.0, G5, 1.0);
    }
    for (cx, cy, sx, sy) in [(dx + 9.0, dy + 9.0, 1.0, 1.0), (dx + dw - 9.0, dy + 9.0, -1.0, 1.0), (dx + 9.0, dy + dh - 9.0, 1.0, -1.0), (dx + dw - 9.0, dy + dh - 9.0, -1.0, -1.0)] {
        p.l(cx, cy, cx + 5.0 * sx, cy, G7, 0.75, 1.0);
        p.l(cx, cy, cx, cy + 5.0 * sy, G7, 0.75, 1.0);
    }
    // The memory interfaces along both long edges.
    let (ix0, ix1) = (dx + 8.0, dx + dw - 8.0);
    for px in [ix0, ix1 - phy_w] {
        let (py, ph) = (dy + 30.0, dh - 60.0);
        p.r(px, py, phy_w, ph, 1.0, Some(palette::GRAY_0), Some((G5, 0.75)), 1.0);
        for k in 0..(ph / 3.2) as usize {
            p.fill(px + 1.5, py + 1.6 + k as f64 * 3.2, phy_w - 3.0, 1.4, 0.0, G6, if k % 8 != 0 { 0.9 } else { 0.4 });
        }
    }
    if !etched.is_empty() {
        let mut style = text::META.ink(p.ink(G7, 1.0));
        style.typo.size = 6.5 * p.k;
        style.typo.line = 8.0 * p.k;
        style.typo.weight = 500;
        write(p.ui, style, etched, p.rect(dx + dw - 14.0 - 80.0, dy + 5.0, 80.0, 8.0), Align::Right);
    }
}

/// The CPU's clusters, each a row of cores and the L2 they share, and a bracket for each kind.
fn cpu(p: &Pen, chip: &Chip, plan: &Plan, bx: f64) {
    const MB_PX: f64 = 2.7;
    let (ix, iw, ch) = (plan.ix, plan.iw, plan.ch);
    // A cluster is as wide as the widest of its kind, so cores line up down the rows.
    let widest = |kind: usize| chip.clusters.iter().filter(|c| c.kind == kind).map(|c| c.cores).max().unwrap_or(1).max(1);
    for (i, c) in chip.clusters.iter().enumerate() {
        let y = plan.cluster_ys[i];
        let ink = kind_ink(c.kind);
        let mb = c.l2_mb.unwrap_or(8.0);
        let l2w = (mb * MB_PX).min(iw * 0.4);
        let slots = widest(c.kind) as f64;
        let cw = (iw - l2w - 4.0 - (slots - 1.0) * 2.0) / slots;
        for j in 0..c.cores {
            p.cpu_core(ix + j as f64 * (cw + 2.0), y, cw, ch, ink);
        }
        p.sram(ix + iw - l2w, y, l2w, ch, if mb > 8.0 { 2 } else { 1 }, 2);
    }
    for kind in 0..chip.kinds.len() {
        let at: Vec<usize> = (0..chip.clusters.len()).filter(|&i| chip.clusters[i].kind == kind).collect();
        if let (Some(&a), Some(&b)) = (at.first(), at.last()) {
            p.bracket(bx, plan.cluster_ys[a], plan.cluster_ys[b] + ch, kind_ink(kind), 1.0);
        }
    }
}

/// The fabric between the CPU and the GPU, with a bank of system cache either side.
fn fabric(p: &Pen, plan: &Plan, fy: f64, fh: f64) {
    let (ix, iw) = (plan.ix, plan.iw);
    let slcw = iw * 0.3;
    p.sram(ix, fy, slcw, fh, 3, 1);
    p.sram(ix + iw - slcw, fy, slcw, fh, 3, 1);
    let (fx, fw) = (ix + slcw + 4.0, iw - 2.0 * slcw - 8.0);
    p.r(fx, fy, fw, fh, 1.0, Some(palette::GRAY_0), Some((G5, 0.75)), 1.0);
    for k in 0..4 {
        p.hl(fx + 2.0, fx + fw - 2.0, fy + 3.0 + k as f64 * 3.3, G6, 0.7, 1.0);
    }
    for k in 0..7 {
        p.fill(fx + 3.0 + k as f64 * (fw - 6.0) / 6.0 - 1.2, fy + 1.5, 2.4, fh - 3.0, 0.5, G7, 0.8);
    }
}

/// How many rows the GPU's cores stand in: the fewest, in pairs, that keep a row to ten cores.
fn gpu_rows(cores: i64) -> i64 {
    let mut rows = 2;
    while (cores + rows - 1) / rows > 10 {
        rows += 2;
    }
    rows
}

/// The GPU's cores in rows, a shared strip between each pair of rows, and a bracket. The
/// command processor sits in the middle strip only.
fn gpu(p: &Pen, chip: &Chip, plan: &Plan, gx: f64) {
    let Some(n) = chip.gpu_cores.filter(|n| *n > 0) else { return };
    let (ix, iw, gy, gb) = (plan.ix, plan.iw, plan.gy, plan.gb);
    let (strip, gap) = (10.0, 3.0);
    let rows = gpu_rows(n);
    let pairs = (rows / 2) as f64;
    let rowh = (((gb - gy - (pairs - 1.0) * gap) / pairs) - strip - 4.0) / 2.0;
    let cols = (n + rows - 1) / rows;
    let gcw = (iw - (cols - 1) as f64 * 2.0) / cols as f64;
    let ink = palette::PEACH;
    for pair in 0..rows / 2 {
        let top = gy + pair as f64 * (2.0 * rowh + strip + 4.0 + gap);
        for half in 0..2 {
            let row = pair * 2 + half;
            let y = top + half as f64 * (rowh + strip + 4.0);
            for i in 0..(n - row * cols).clamp(0, cols) {
                p.gpu_core(ix + i as f64 * (gcw + 2.0), y, gcw, rowh);
            }
        }
        let sy = top + rowh + 2.0;
        if pair == rows / 4 {
            p.sram(ix, sy, iw * 0.78, strip, 6, 1);
            p.fill(ix + iw * 0.78 + 3.0, sy, iw * 0.22 - 3.0, strip, 1.0, ink, 0.25);
            p.outline(ix + iw * 0.78 + 3.5, sy + 0.5, iw * 0.22 - 4.0, strip - 1.0, 1.0, ink, 0.6, 0.6);
        } else {
            p.sram(ix, sy, iw, strip, 6, 1);
        }
    }
    p.bracket(gx, gy, gb, ink, -1.0);
}

/// Words at a side, a leader to a haloed dot on the drawing.
fn callout(p: &Pen, c: &Callout) {
    let (ax, ay) = c.target;
    let (x0, sign) = if c.side == Side::Left { (140.0, 1.0) } else { (500.0, -1.0) };
    p.polyline(&[(x0, c.ty - 4.0), (x0 - 6.0 * sign, c.ty - 4.0), (x0 - 16.0 * sign, ay), (ax, ay)], G6, 1.0, 1.0);
    let room = (x0 - 6.0) * p.k;
    let sub_style = fitted(p.ui, text::META, &c.words.sub, room);
    let title_style = fitted(p.ui, text::BODY, &c.words.title, room);
    let (align, left) = if c.side == Side::Left { (Align::Right, 0.0) } else { (Align::Left, x0 + 6.0) };
    let (wx, ww) = (p.ox + left * p.k, room);
    write(p.ui, title_style, &c.words.title, Rect::new(wx, p.oy + (c.ty - 14.0) * p.k, ww, 20.0), align);
    if !c.words.sub.is_empty() {
        write(p.ui, sub_style, &c.words.sub, Rect::new(wx, p.oy + (c.ty + 6.0) * p.k, ww, 16.0), align);
    }
    p.dot(ax, ay, 2.4, c.ink, 1.0);
    p.dot(ax, ay, 4.5, c.ink, 0.18);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_cores_stand_in_pairs_of_rows_of_at_most_ten() {
        assert_eq!((gpu_rows(7), gpu_rows(16), gpu_rows(20), gpu_rows(40), gpu_rows(76)), (2, 2, 2, 4, 8));
    }

    #[test]
    fn labels_on_a_side_keep_their_distance() {
        let c = |side, ty| Callout { words: Words { title: String::new(), sub: String::new() }, side, ty, target: (0.0, 0.0), ink: G9 };
        let mut v = vec![c(Side::Left, 100.0), c(Side::Left, 110.0), c(Side::Right, 105.0), c(Side::Left, 340.0), c(Side::Left, 350.0)];
        spread(&mut v);
        let left: Vec<f64> = v.iter().filter(|c| c.side == Side::Left).map(|c| c.ty).collect();
        assert!(left.windows(2).all(|w| w[1] - w[0] >= LABEL_GAP - 1e-9), "{left:?}");
        assert!(left.last().unwrap() <= &(H - 30.0));
        assert_eq!(v[2].ty, 105.0, "the other side is left alone");
    }

    #[test]
    fn kinds_take_their_colours_in_order() {
        assert_eq!(kind_ink(0), palette::SKY);
        assert_eq!(kind_ink(1), palette::VIOLET);
        assert_eq!(kind_ink(2), palette::PEACH);
    }
}
