//! The notch's month view: a month of the Gregorian calendar, each day with its Umm al-Qura Hijri
//! date, from `NSCalendar`. Names are in English whatever the Mac's language; the week starts
//! where the Mac's calendar starts it.

use objc2::rc::Retained;
use objc2_foundation::{NSCalendar, NSCalendarIdentifierIslamicUmmAlQura, NSCalendarOptions, NSCalendarUnit, NSDate, NSLocale, NSString};

/// A day in the month's grid.
pub struct Day {
    pub greg: i64,
    pub hijri: i64,
    /// Before today, in the current month (or any day of an earlier month).
    pub past: bool,
    pub today: bool,
    /// On a Gregorian month's first day, that month's name, whole and short (outside this year, the
    /// short name and the year's last two digits, both ways); the same for a Hijri month's first, against this Hijri year.
    pub greg_starts: Option<(String, String)>,
    pub hijri_starts: Option<(String, String)>,
}

/// A month, ready to draw.
pub struct Month {
    /// The weekdays' initials, in the order of the week.
    pub initials: Vec<String>,
    /// Blank cells before the first day.
    pub lead: usize,
    pub days: Vec<Day>,
    /// The days of the months either side that fill the grid's other cells: those before the first
    /// day, and those after the last, to six weeks.
    pub before: Vec<Day>,
    pub after: Vec<Day>,
}

/// Sets `cal` to English names.
fn english(cal: &NSCalendar) {
    cal.setLocale(Some(&NSLocale::localeWithLocaleIdentifier(&NSString::from_str("en_US"))));
}

/// The Umm al-Qura calendar, in English.
fn hijri_calendar() -> Retained<NSCalendar> {
    let cal = NSCalendar::calendarWithIdentifier(unsafe { NSCalendarIdentifierIslamicUmmAlQura }).unwrap_or_else(NSCalendar::currentCalendar);
    english(&cal);
    cal
}

/// Every Gregorian month's whole name, in English: what a month's first day can say.
pub fn month_names() -> Vec<String> {
    let greg = NSCalendar::currentCalendar();
    english(&greg);
    names(&greg.monthSymbols())
}

/// Every Hijri month's short name with a year's last two digits: the longest a Hijri month's first
/// day can say, in another Hijri year.
pub fn hijri_year_names() -> Vec<String> {
    names(&hijri_calendar().shortMonthSymbols()).into_iter().map(|n| format!("{}-00", n.replace('.', ""))).collect()
}

fn names(list: &objc2_foundation::NSArray<NSString>) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// The month `offset` months from the current one.
pub fn month(offset: i32) -> Month {
    let greg = NSCalendar::currentCalendar();
    let hijri = hijri_calendar();
    // The Gregorian one's week start is the Mac's; its names are in English, from another.
    let greg_names = NSCalendar::currentCalendar();
    english(&greg_names);
    let now = NSDate::now();
    let first = greg.components_fromDate(NSCalendarUnit::Year | NSCalendarUnit::Month, &now);
    first.setDay(1);
    let start = greg.dateFromComponents(&first).unwrap_or_else(|| now.clone());
    let start = greg.dateByAddingUnit_value_toDate_options(NSCalendarUnit::Month, offset as isize, &start, NSCalendarOptions::empty()).unwrap_or(start);
    let count = greg.rangeOfUnit_inUnit_forDate(NSCalendarUnit::Day, NSCalendarUnit::Month, &start).length;
    let weekday = greg.component_fromDate(NSCalendarUnit::Weekday, &start) as usize;
    let week_start = greg.firstWeekday();
    let lead = (weekday + 7 - week_start) % 7;
    let today = greg.component_fromDate(NSCalendarUnit::Day, &now) as usize;
    let this_year = greg.component_fromDate(NSCalendarUnit::Year, &now);
    let this_hijri_year = hijri.component_fromDate(NSCalendarUnit::Year, &now);
    let greg_words = (names(&greg_names.monthSymbols()), names(&greg_names.shortMonthSymbols()));
    let hijri_words = (names(&hijri.monthSymbols()), names(&hijri.shortMonthSymbols()));
    // A month's name, whole and short, on its first day.
    // Another year's month says which, both ways, by the year's last two digits, no dots: "Mar-27", "Shbn-49".
    let starts = |(long, short): &(Vec<String>, Vec<String>), day: isize, month: isize, year: isize, this: isize| {
        let i = (month as usize).saturating_sub(1);
        let (long, short) = (long.get(i).cloned().unwrap_or_default(), short.get(i).cloned().unwrap_or_default());
        (day == 1).then(|| if year == this { (long, short) } else { let named = format!("{}-{:02}", short.replace('.', ""), year % 100); (named.clone(), named) })
    };
    // The day `n` days on from the month's first (before it, if negative).
    let day = |n: isize| {
        let date = greg.dateByAddingUnit_value_toDate_options(NSCalendarUnit::Day, n, &start, NSCalendarOptions::empty());
        let parts = |cal: &NSCalendar| date.as_ref().map_or((0, 0, 0), |d| {
            let c = cal.components_fromDate(NSCalendarUnit::Year | NSCalendarUnit::Month | NSCalendarUnit::Day, d);
            (c.day(), c.month(), c.year())
        });
        let ((g_day, g_month, g_year), (h_day, h_month, h_year)) = (parts(&greg), parts(&hijri));
        let greg_starts = starts(&greg_words, g_day, g_month, g_year, this_year);
        let hijri_starts = starts(&hijri_words, h_day, h_month, h_year, this_hijri_year);
        let inside = (0..count as isize).contains(&n);
        let (past, today) = match offset.cmp(&0) {
            _ if !inside => (n < 0, false),
            std::cmp::Ordering::Less => (true, false),
            std::cmp::Ordering::Equal => (n + 1 < today as isize, n + 1 == today as isize),
            std::cmp::Ordering::Greater => (false, false),
        };
        Day { greg: g_day as i64, hijri: h_day as i64, past, today, greg_starts, hijri_starts }
    };
    let days = (0..count as isize).map(day).collect();
    let symbols = names(&greg_names.veryShortStandaloneWeekdaySymbols());
    let initials = (0..7).map(|i| symbols.get((week_start - 1 + i) % 7).cloned().unwrap_or_default()).collect();
    let before = (-(lead as isize)..0).map(day).collect();
    let after = (count as isize..(42 - lead) as isize).map(day).collect();
    Month { initials, lead, days, before, after }
}
