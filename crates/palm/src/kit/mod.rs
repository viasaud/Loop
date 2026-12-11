//! The component library every page is laid out from: one file per family of components.
//! Improve a component here and every page that uses it changes with it.

pub mod apps;
pub mod card;
pub mod charts;
pub mod figures;
pub mod forms;
pub mod load;
pub mod meters;
pub mod notice;
pub mod past;
pub mod readings;
pub mod reorder;
pub mod rows;
pub mod sheet;
pub mod tiles;
pub mod words;

pub use apps::*;
pub use card::*;
pub use charts::*;
pub use figures::*;
pub use forms::*;
pub use load::*;
pub use meters::*;
pub use notice::*;
pub use readings::*;
pub use reorder::*;
pub use rows::*;
pub use sheet::*;
pub use tiles::*;
pub use words::*;

/// Puts `item` in the set, or takes it out when it is there: what a click on something that
/// opens and closes does.
pub fn flip<T: Eq + std::hash::Hash>(set: &mut std::collections::HashSet<T>, item: T) {
    if !set.remove(&item) {
        set.insert(item);
    }
}

