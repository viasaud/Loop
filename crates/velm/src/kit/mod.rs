//! The component library every page is laid out from: one file per family of components.
//! Improve a component here and every page that uses it changes with it.

pub mod apps;
pub mod card;
pub mod charts;
pub mod figures;
pub mod forms;
pub mod gallery;
pub mod head;
pub mod lead;
pub mod load;
pub mod meters;
pub mod past;
pub mod rows;
pub mod sheet;
pub mod tables;
pub mod words;

pub use apps::*;
pub use card::*;
pub use charts::*;
pub use figures::*;
pub use forms::*;
pub use head::*;
pub use lead::*;
pub use load::*;
pub use meters::*;
pub use rows::*;
pub use sheet::*;
pub use tables::*;
pub use words::*;

/// Puts `item` in the set, or takes it out when it is there: what a click on something that
/// opens and closes does.
pub fn flip<T: Eq + std::hash::Hash>(set: &mut std::collections::HashSet<T>, item: T) {
    if !set.remove(&item) {
        set.insert(item);
    }
}

/// Two trails added reading by reading, for a line of a total such as both directions of traffic.
pub fn sum(a: Vec<f64>, b: Vec<f64>) -> Vec<f64> {
    a.iter().zip(b.iter()).map(|(x, y)| x + y).collect()
}
