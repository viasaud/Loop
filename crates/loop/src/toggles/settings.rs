//! What the Toggles page keeps: the order of the toggles, and which of them Loop's menu shows.

use super::Toggle;
use crate::settings::{get, Pref};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToggleSettings {
    /// Every toggle once, in the order the page lists them.
    pub order: Vec<Toggle>,
    /// The toggles Loop's menu shows, in the page's order.
    pub in_menu: Vec<Toggle>,
}

impl Default for ToggleSettings {
    fn default() -> Self {
        ToggleSettings { order: Toggle::ALL.to_vec(), in_menu: Vec::new() }
    }
}

impl ToggleSettings {
    pub fn load() -> ToggleSettings {
        Self::from_names(&get("toggleOrder", Vec::new()), &get("toggleMenu", Vec::new()))
    }

    pub fn save(&self) {
        self.order.iter().map(|t| t.raw().to_string()).collect::<Vec<_>>().write("toggleOrder");
        self.in_menu.iter().map(|t| t.raw().to_string()).collect::<Vec<_>>().write("toggleMenu");
    }

    /// From the saved names: unknown ones and repeats are dropped, and a toggle the list
    /// lacks (a newer Loop's) goes at the end.
    pub fn from_names(order: &[String], menu: &[String]) -> ToggleSettings {
        let known = |names: &[String]| {
            let mut found: Vec<Toggle> = Vec::new();
            for t in names.iter().filter_map(|n| Toggle::parse(n)) {
                if !found.contains(&t) {
                    found.push(t);
                }
            }
            found
        };
        let mut order = known(order);
        let missing: Vec<Toggle> = Toggle::ALL.into_iter().filter(|t| !order.contains(t)).collect();
        order.extend(missing);
        ToggleSettings { order, in_menu: known(menu) }
    }

    pub fn shows_in_menu(&self, t: Toggle) -> bool {
        self.in_menu.contains(&t)
    }

    pub fn set_in_menu(&mut self, t: Toggle, on: bool) {
        self.in_menu.retain(|m| *m != t);
        if on {
            self.in_menu.push(t);
        }
    }

    /// The toggles this Mac can do as the page lists them: the actions, then the switches,
    /// each group in the order the person set.
    pub fn grouped(&self) -> Vec<Toggle> {
        let available = || self.order.iter().copied().filter(|t| t.is_available());
        available().filter(|t| !t.is_switch()).chain(available().filter(|t| t.is_switch())).collect()
    }

    /// The toggles the menu shows, in the page's order.
    pub fn menu(&self) -> Vec<Toggle> {
        self.grouped().into_iter().filter(|t| self.in_menu.contains(t)).collect()
    }

    /// Moves `t` to just before `target` in the order, or just after it with `after`.
    pub fn place(&mut self, t: Toggle, target: Toggle, after: bool) {
        if t == target {
            return;
        }
        self.order.retain(|o| *o != t);
        let at = self.order.iter().position(|o| *o == target).map_or(self.order.len(), |i| i + usize::from(after));
        self.order.insert(at, t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(std::string::ToString::to_string).collect()
    }

    #[test]
    fn unknown_names_and_repeats_are_dropped_and_missing_toggles_follow() {
        let s = ToggleSettings::from_names(&names(&["lockScreen", "nonsense", "darkMode", "lockScreen"]), &names(&["bogus", "keepAwake", "keepAwake"]));
        assert_eq!(s.order[..2], [Toggle::LockScreen, Toggle::DarkMode]);
        assert_eq!(s.order.len(), Toggle::ALL.len());
        let rest: Vec<Toggle> = Toggle::ALL.into_iter().filter(|t| !matches!(t, Toggle::LockScreen | Toggle::DarkMode)).collect();
        assert_eq!(s.order[2..], rest[..]);
        assert_eq!(s.in_menu, [Toggle::KeepAwake]);
    }

    #[test]
    fn nothing_saved_gives_the_default_order_and_an_empty_menu() {
        assert_eq!(ToggleSettings::from_names(&[], &[]), ToggleSettings::default());
        assert_eq!(ToggleSettings::default().order, Toggle::ALL);
    }

    #[test]
    fn a_toggle_is_placed_before_or_after_another() {
        let mut s = ToggleSettings::default();
        s.place(Toggle::LockScreen, Toggle::EmptyTrash, false);
        assert_eq!(s.order[..2], [Toggle::LockScreen, Toggle::EmptyTrash]);
        s.place(Toggle::LockScreen, Toggle::EjectDisks, true);
        let at = |t: Toggle| s.order.iter().position(|o| *o == t).unwrap();
        assert_eq!(at(Toggle::LockScreen), at(Toggle::EjectDisks) + 1);
        assert_eq!(s.order.len(), Toggle::ALL.len());
    }

    #[test]
    fn actions_come_before_switches_whatever_the_saved_order() {
        let s = ToggleSettings::from_names(&names(&["darkMode", "lockScreen"]), &names(&["darkMode", "lockScreen"]));
        assert_eq!(s.menu(), [Toggle::LockScreen, Toggle::DarkMode]);
        let g = s.grouped();
        let first_switch = g.iter().position(|t| t.is_switch()).unwrap();
        assert!(g[first_switch..].iter().all(|t| t.is_switch()));
    }
}
