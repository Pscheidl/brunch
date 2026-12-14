use crate::catalog::DeliveryOptions;
use crate::working_day::{first_order_date, working_day};
use chrono::{DateTime, Datelike, Days, Months, NaiveDate, NaiveTime, Utc};
use leptos::prelude::*;

const WEEKDAYS: [&str; 7] = [
    "Pondělí",
    "Úterý",
    "Středa",
    "Čtvrtek",
    "Pátek",
    "Sobota",
    "Neděle",
];
const MONTHS: [&str; 12] = [
    "Leden",
    "Únor",
    "Březen",
    "Duben",
    "Květen",
    "Červen",
    "Červenec",
    "Srpen",
    "Září",
    "Říjen",
    "Listopad",
    "Prosinec",
];

pub fn current_instant() -> Option<DateTime<Utc>> {
    #[cfg(target_arch = "wasm32")]
    {
        DateTime::from_timestamp_millis(js_sys::Date::now() as i64)
    }
    #[cfg(not(target_arch = "wasm32"))]
    None
}

pub fn earliest_date(options: &DeliveryOptions, now: Option<DateTime<Utc>>) -> Option<NaiveDate> {
    let mut earliest: NaiveDate = options.dates.first()?.value.parse().ok()?;
    if let Some(now) = now {
        let cutoff = NaiveTime::parse_from_str(&options.order_cutoff_time, "%H:%M").ok()?;
        earliest = earliest.max(first_order_date(now, options.order_lead_days, cutoff)?);
    }
    while !options.open_day(earliest) {
        earliest = earliest.checked_add_days(Days::new(1))?;
    }
    Some(earliest)
}

impl DeliveryOptions {
    fn open_day(&self, date: NaiveDate) -> bool {
        working_day(date) && !self.blocked_dates.contains(&date)
    }

    pub fn selectable_date(&self, date: NaiveDate, earliest: Option<NaiveDate>) -> bool {
        earliest.is_some_and(|first| date >= first) && self.open_day(date)
    }
}

pub fn date_label(date: NaiveDate) -> String {
    format!(
        "{} {}. {}. {}",
        WEEKDAYS[date.weekday().num_days_from_monday() as usize],
        date.day(),
        date.month(),
        date.year()
    )
}

#[component]
pub fn DeliveryCalendar(
    day: RwSignal<String>,
    earliest: RwSignal<Option<NaiveDate>>,
    options: RwSignal<DeliveryOptions>,
    pickup: Signal<bool>,
    on_select: Callback<NaiveDate>,
) -> impl IntoView {
    let month = RwSignal::new(None::<NaiveDate>);
    Effect::new(move |_| {
        let selected = day
            .get()
            .parse::<NaiveDate>()
            .ok()
            .and_then(|d| d.with_day(1));
        if month.get_untracked() != selected {
            month.set(selected);
        }
    });
    let shift = move |forward| {
        month.update(|month| {
            if let Some(start) = *month {
                let next = if forward {
                    start.checked_add_months(Months::new(1))
                } else {
                    start.checked_sub_months(Months::new(1))
                };
                if let Some(next) = next.filter(|next| {
                    earliest
                        .get_untracked()
                        .is_some_and(|first| *next >= first.with_day(1).unwrap())
                }) {
                    *month = Some(next);
                }
            }
        });
    };
    view! {
        <div class="delivery-calendar" role="group" aria-label=move ||if pickup.get() {"Kalendář odběru"}else{"Kalendář doručení"}>
            <div class="calendar-nav">
                <button type="button" aria-label="Předchozí měsíc"
                    disabled=move ||month.get() <= earliest.get().and_then(|d| d.with_day(1))
                    on:click=move |_|shift(false)>"‹"</button>
                <strong aria-live="polite">{move ||month.get().map(|d| format!("{} {}", MONTHS[d.month0() as usize], d.year()))}</strong>
                <button type="button" aria-label="Následující měsíc"
                    disabled=move || month.get().is_none_or(|d| d.year()==9999 && d.month()==12)
                    on:click=move |_|shift(true)>"›"</button>
            </div>
            <div class="calendar-grid">
                {["Po","Út","St","Čt","Pá","So","Ne"].into_iter().map(|label|view!{<span class="weekday">{label}</span>}).collect_view()}
                {move ||month.get().map(|start| {
                    let offset = start.weekday().num_days_from_monday() as usize;
                    let minimum = earliest.get();
                    let padding = (0..offset).map(|_|view!{<span aria-hidden="true"></span>}).collect_view();
                    let days = (0..31).filter_map(|i|start.checked_add_days(Days::new(i)))
                        .take_while(move |d|d.month()==start.month()).map(move |date| {
                            let selectable = options.with(|options| options.selectable_date(date, minimum));
                            let value = date.to_string();
                            let selected = move ||day.with(|day| *day==value);
                            view! {
                                <button type="button" disabled=!selectable aria-label=date_label(date)
                                    aria-pressed=move ||selected().to_string()
                                    on:click=move |_|on_select.run(date)>{date.day()}</button>
                            }
                        }).collect_view();
                    (padding,days)
                })}
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(value: &str) -> NaiveDate {
        value.parse().unwrap()
    }

    fn options(server_date: &str, days: u16, cutoff: &str) -> DeliveryOptions {
        serde_json::from_value(serde_json::json!({
            "dates": [{"value": server_date, "label": server_date}], "slots": [],
            "order_lead_days": days, "order_cutoff_time": cutoff,
        }))
        .unwrap()
    }

    #[test]
    fn stale_server_dates_never_allow_today_or_the_past() {
        let now = Some("2026-11-24T18:59:59Z".parse().unwrap());
        let options = options("2026-11-23", 1, "20:00");
        let first = earliest_date(&options, now);
        assert_eq!(first, Some(date("2026-11-25")));
        assert!(!options.selectable_date(date("2026-11-23"), first));
        assert!(!options.selectable_date(date("2026-11-24"), first));
        assert!(options.selectable_date(date("2026-11-25"), first));
        assert!(!options.selectable_date(date("2026-11-28"), first));
        let cutoff = Some("2026-11-24T19:00:00Z".parse().unwrap());
        assert_eq!(earliest_date(&options, cutoff), Some(date("2026-11-26")));
    }

    #[test]
    fn closures_can_move_the_first_day_and_exclude_individual_later_dates() {
        let mut options = options("2026-11-27", 1, "20:00");
        options.blocked_dates = ["2026-11-27", "2026-11-30", "2026-12-10"]
            .map(date)
            .into_iter()
            .collect();
        let first = earliest_date(&options, None);
        assert_eq!(first, Some(date("2026-12-01")));
        assert!(options.selectable_date(date("2026-12-09"), first));
        assert!(!options.selectable_date(date("2026-12-10"), first));
        assert!(options.selectable_date(date("2026-12-11"), first));
        options.blocked_dates.remove(&date("2026-11-30"));
        assert_eq!(earliest_date(&options, None), Some(date("2026-11-30")));
    }

    #[test]
    fn server_floor_holidays_and_missing_options_remain_respected() {
        assert_eq!(
            earliest_date(
                &options("2026-11-30", 2, "09:00"),
                Some("2026-11-24T08:00:00Z".parse().unwrap())
            ),
            Some(date("2026-11-30"))
        );
        assert_eq!(
            earliest_date(
                &options("2026-12-23", 1, "20:00"),
                Some("2026-12-23T07:00:00Z".parse().unwrap())
            ),
            Some(date("2026-12-28"))
        );
        assert_eq!(earliest_date(&DeliveryOptions::default(), None), None);
        assert!(!DeliveryOptions::default().selectable_date(date("2026-11-25"), None));
    }
}
