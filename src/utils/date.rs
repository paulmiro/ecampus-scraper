use chrono::{Days, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};

/// Format of the dates stored as the revision of files.
const FORMAT: &str = "%Y-%m-%d %H:%M";

/// Parses a date as ILIAS shows it in lists, like `2. Nov 2026, 13:54` or `Heute, 13:54`.
pub(crate) fn parse_ilias_date(text: &str, today: NaiveDate) -> Option<NaiveDateTime> {
    let (day, time) = text.trim().rsplit_once(", ")?;
    let time = NaiveTime::parse_from_str(time.trim(), "%H:%M").ok()?;

    let date = match day.trim().to_lowercase().as_str() {
        "heute" | "today" => today,
        "gestern" | "yesterday" => today.checked_sub_days(Days::new(1))?,
        "morgen" | "tomorrow" => today.checked_add_days(Days::new(1))?,
        day => {
            let mut parts = day.split_whitespace();
            let day_of_month = parts.next()?.strip_suffix('.')?.parse().ok()?;
            let month = month(parts.next()?)?;
            let year = parts.next()?.parse().ok()?;
            if parts.next().is_some() {
                return None;
            }
            NaiveDate::from_ymd_opt(year, month, day_of_month)?
        }
    };

    Some(date.and_time(time))
}

/// The first of `texts` that is a date, see [`parse_ilias_date`], in the format of revisions.
pub(crate) fn find_revision_date(texts: &[String]) -> Option<String> {
    let today = Local::now().date_naive();
    texts
        .iter()
        .find_map(|text| parse_ilias_date(text, today))
        .map(|date| date.format(FORMAT).to_string())
}

/// The point in time of a revision date as seconds since the Unix epoch, in local time.
pub(crate) fn revision_timestamp(revision: &str) -> Option<i64> {
    let date = NaiveDateTime::parse_from_str(revision, FORMAT).ok()?;
    Some(Local.from_local_datetime(&date).earliest()?.timestamp())
}

fn month(name: &str) -> Option<u32> {
    let prefix: String = name.chars().take(3).collect();
    let month = match prefix.as_str() {
        "jan" => 1,
        "feb" => 2,
        "mär" | "mar" | "mrz" => 3,
        "apr" => 4,
        "mai" | "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "okt" | "oct" => 10,
        "nov" => 11,
        "dez" | "dec" => 12,
        _ => return None,
    };
    Some(month)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32, h: u32, min: u32) -> Option<NaiveDateTime> {
        NaiveDate::from_ymd_opt(y, m, d)?.and_hms_opt(h, min, 0)
    }

    #[test]
    fn parses_absolute_and_relative_dates() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
        for (text, expected) in [
            ("2. Nov 2026, 13:54", date(2026, 11, 2, 13, 54)),
            ("28. Okt 2026, 10:44", date(2026, 10, 28, 10, 44)),
            ("9. Mär 2027, 08:05", date(2027, 3, 9, 8, 5)),
            ("02. Dec 2026, 13:54", date(2026, 12, 2, 13, 54)),
            ("Heute, 09:15", date(2026, 3, 1, 9, 15)),
            ("Gestern, 23:59", date(2026, 2, 28, 23, 59)),
            ("Yesterday, 23:59", date(2026, 2, 28, 23, 59)),
        ] {
            assert_eq!(parse_ilias_date(text, today), expected, "{}", text);
        }
    }

    #[test]
    fn ignores_other_properties() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
        for text in [
            "pdf",
            "8.87 MB",
            "Anzahl Seiten: 42",
            "Anmeldungsende: 9. Mär 2027, 10:00",
            "Verfügbarkeit: 10. Nov 2026, 10:00 - 9. Mär 2027, 10:00",
            "31. Feb 2026, 10:00",
        ] {
            assert_eq!(parse_ilias_date(text, today), None, "{}", text);
        }
    }

    #[test]
    fn revision_dates_round_trip() {
        let revision = find_revision_date(&["pdf".to_string(), "2. Nov 2026, 13:54".to_string()]);
        assert_eq!(revision.as_deref(), Some("2026-11-02 13:54"));
        assert!(revision_timestamp("2026-11-02 13:54").is_some());
        assert_eq!(revision_timestamp("Heute"), None);
    }
}
