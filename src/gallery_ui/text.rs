//! Localized size and date formatting.

use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};

const MONTHS_EN: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const MONTHS_TR: [&str; 12] = [
    "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
    "Kasım", "Aralık",
];
const SHORT_TR: [&str; 12] = [
    "Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara",
];

fn turkish() -> bool {
    crate::i18n::language() == "tr"
}

/// Zero-based month.
pub fn month_long(month: u32) -> &'static str {
    let names = if turkish() { MONTHS_TR } else { MONTHS_EN };
    names[month as usize % 12]
}

pub fn month_short(month: u32) -> &'static str {
    if turkish() {
        SHORT_TR[month as usize % 12]
    } else {
        &MONTHS_EN[month as usize % 12][..3]
    }
}

/// "June 11, 2026" or "11 Haziran 2026".
pub fn day(date: NaiveDate) -> String {
    let month = month_long(date.month0());
    if turkish() {
        format!("{} {month} {}", date.day(), date.year())
    } else {
        format!("{month} {}, {}", date.day(), date.year())
    }
}

pub fn month_year(date: NaiveDate) -> String {
    format!("{} {}", month_long(date.month0()), date.year())
}

/// "Jun 11" or "11 Haz".
pub fn day_short(date: NaiveDate) -> String {
    let month = month_short(date.month0());
    if turkish() {
        format!("{} {month}", date.day())
    } else {
        format!("{month} {}", date.day())
    }
}

pub fn day_short_year(date: NaiveDate) -> String {
    if turkish() {
        format!("{} {}", day_short(date), date.year())
    } else {
        format!("{}, {}", day_short(date), date.year())
    }
}

/// "04:36 PM" or "16:36".
pub fn time(time: NaiveDateTime) -> String {
    if turkish() {
        format!("{:02}:{:02}", time.hour(), time.minute())
    } else {
        let (pm, hour) = time.hour12();
        let half = if pm { "PM" } else { "AM" };
        format!("{hour:02}:{:02} {half}", time.minute())
    }
}

/// "Jun 11, 2026, 04:36 PM" or "11 Haz 2026 16:36".
pub fn date_time(at: NaiveDateTime) -> String {
    let month = month_short(at.month0());
    if turkish() {
        format!("{:02} {month} {} {}", at.day(), at.year(), time(at))
    } else {
        format!("{month} {:02}, {}, {}", at.day(), at.year(), time(at))
    }
}

/// Turkish-aware uppercase.
pub fn upper(text: &str) -> String {
    if turkish() {
        text.replace('i', "İ").to_uppercase()
    } else {
        text.to_uppercase()
    }
}

/// Empty for zero.
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes == 0 {
        return String::new();
    }
    let (mut unit, mut value) = (0, bytes as f64);
    while value >= 1024. && unit < UNITS.len() - 1 {
        value /= 1024.;
        unit += 1;
    }
    let decimals = if value >= 10. || unit == 0 { 0 } else { 1 };
    format!("{value:.decimals$} {}", UNITS[unit])
}

/// "12 items" or, with a group count, "12 items · 3 groups".
pub fn item_count(items: usize, groups: Option<usize>) -> String {
    let text = crate::i18n::tf("gallery.itemCount", &[&items, &groups.unwrap_or(0)]).to_string();
    match groups {
        None => text.split(" · ").next().unwrap_or_default().to_owned(),
        Some(1) => text.replace("1 groups", "1 group"),
        Some(_) => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_formatted() {
        let mb = 1024 * 1024;
        assert_eq!(format_size(0), "");
        assert_eq!(format_size(3 * mb / 2), "1.5 MB");
        assert_eq!(format_size(3899 * mb / 10), "390 MB");
        assert_eq!(format_size(15 * 1024 * mb), "15 GB");
    }

    #[test]
    fn dates_read_like_the_browser_writes_them() {
        let at = NaiveDate::from_ymd_opt(2026, 6, 1)
            .unwrap()
            .and_hms_opt(16, 5, 9)
            .unwrap();
        assert_eq!(date_time(at), "Jun 01, 2026, 04:05 PM");
        assert_eq!(day(at.date()), "June 1, 2026");
        assert_eq!(day_short_year(at.date()), "Jun 1, 2026");
        assert_eq!(item_count(1, None), "1 item");
        assert_eq!(item_count(5, Some(1)), "5 items · 1 group");
    }
}
