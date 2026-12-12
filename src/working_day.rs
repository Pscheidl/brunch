use chrono::{DateTime, Datelike, Days, NaiveDate, NaiveTime, TimeZone, Utc, Weekday};
use chrono_tz::Europe::Prague;

/// Count calendar days in Prague, then skip unavailable fulfillment dates.
pub fn first_order_date(
    now: DateTime<Utc>,
    lead_days: u16,
    cutoff: NaiveTime,
) -> Option<NaiveDate> {
    let local_now = now.with_timezone(&Prague);
    let today = local_now.date_naive();
    // Close on the first occurrence of a repeated hour, or as soon as the
    // clock jumps past a nonexistent time at the start of daylight saving.
    let closed = match Prague
        .from_local_datetime(&today.and_time(cutoff))
        .earliest()
    {
        Some(deadline) => local_now >= deadline,
        None => local_now.time() >= cutoff,
    };
    let days = u64::from(lead_days) + u64::from(closed);
    let mut date = today.checked_add_days(Days::new(days))?;
    while !working_day(date) {
        date = date.succ_opt()?;
    }
    Some(date)
}

fn easter_sunday(year: i32) -> NaiveDate {
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = (h + l - 7 * m + 114) % 31 + 1;
    NaiveDate::from_ymd_opt(year, month as u32, day as u32).expect("Gregorian Easter date")
}

pub fn working_day(date: NaiveDate) -> bool {
    let holiday = matches!(
        (date.month(), date.day()),
        (1, 1)
            | (5, 1)
            | (5, 8)
            | (7, 5)
            | (7, 6)
            | (9, 28)
            | (10, 28)
            | (11, 17)
            | (12, 24)
            | (12, 25)
            | (12, 26)
    );
    let easter = easter_sunday(date.year());
    !matches!(date.weekday(), Weekday::Sat | Weekday::Sun)
        && !holiday
        && Some(date) != easter.checked_sub_days(Days::new(2))
        && Some(date) != easter.checked_add_days(Days::new(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prague_dst_changes_close_once_even_when_the_cutoff_hour_is_skipped_or_repeated() {
        let cutoff = NaiveTime::from_hms_opt(2, 30, 0).unwrap();
        for (instant, expected) in [
            ("2026-03-29T00:59:59Z", "2026-03-30"),
            ("2026-03-29T01:00:00Z", "2026-03-31"),
            ("2026-10-25T00:29:59Z", "2026-10-26"),
            ("2026-10-25T00:30:00Z", "2026-10-27"),
            ("2026-10-25T01:05:00Z", "2026-10-27"),
        ] {
            assert_eq!(
                first_order_date(instant.parse().unwrap(), 1, cutoff),
                Some(expected.parse().unwrap())
            );
        }
    }
}
