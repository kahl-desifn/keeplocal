//! iCalendar (RFC 5545) export of warranty expiry dates.

use chrono::{DateTime, Datelike, NaiveDate, Utc};

use crate::model::Document;

/// Build a VCALENDAR with one all-day VEVENT per document that has a warranty.
#[must_use]
pub fn calendar(docs: &[Document], now: DateTime<Utc>) -> String {
    let stamp = now.format("%Y%m%dT%H%M%SZ").to_string();
    let mut out = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//keeplocal//warranty vault//EN\r\nCALSCALE:GREGORIAN\r\n");

    for doc in docs {
        let Some(warranty) = doc.warranty.as_ref() else {
            continue;
        };
        let start = warranty.expires_on;
        let end = start.succ_opt().unwrap_or(start);
        let summary = format!("Warranty expires: {}", doc.title);
        let mut description = format!("{} warranty, {} months", doc.title, warranty.months);
        if let Some(vendor) = doc.vendor.as_deref() {
            description.push_str(&format!(", vendor {vendor}"));
        }
        if let Some(purchased) = doc.purchased_on {
            description.push_str(&format!(", purchased {purchased}"));
        }

        out.push_str("BEGIN:VEVENT\r\n");
        out.push_str(&fold(&format!(
            "UID:keeplocal-{}-{}@keeplocal.local",
            doc.id,
            ymd(start)
        )));
        out.push_str(&fold(&format!("DTSTAMP:{stamp}")));
        out.push_str(&fold(&format!("DTSTART;VALUE=DATE:{}", ymd(start))));
        out.push_str(&fold(&format!("DTEND;VALUE=DATE:{}", ymd(end))));
        out.push_str(&fold(&format!("SUMMARY:{}", escape_text(&summary))));
        out.push_str(&fold(&format!("DESCRIPTION:{}", escape_text(&description))));
        out.push_str("BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-P7D\r\n");
        out.push_str(&fold(&format!("DESCRIPTION:{}", escape_text(&summary))));
        out.push_str("END:VALARM\r\nEND:VEVENT\r\n");
    }

    out.push_str("END:VCALENDAR\r\n");
    out
}

fn ymd(date: NaiveDate) -> String {
    format!("{:04}{:02}{:02}", date.year(), date.month(), date.day())
}

/// Escape the characters RFC 5545 reserves in TEXT values.
#[must_use]
pub fn escape_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' | '\r' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out
}

/// Fold a content line at 75 octets, never splitting a UTF-8 character.
#[must_use]
pub fn fold(line: &str) -> String {
    let mut out = String::new();
    let mut width = 0usize;
    for ch in line.chars() {
        let len = ch.len_utf8();
        if width + len > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(ch);
        width += len;
    }
    out.push_str("\r\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DocKind, Warranty};
    use chrono::TimeZone;

    fn doc_with_warranty(title: &str, expires: (i32, u32, u32)) -> Document {
        let date = NaiveDate::from_ymd_opt(expires.0, expires.1, expires.2).expect("valid date");
        Document {
            id: 7,
            title: title.to_string(),
            kind: DocKind::Receipt,
            path: "/tmp/a.txt".to_string(),
            purchased_on: NaiveDate::from_ymd_opt(2026, 1, 31),
            vendor: Some("Bosch, Power; Tools".to_string()),
            total: Some("249.00".to_string()),
            warranty: Some(Warranty {
                months: 24,
                expires_on: date,
            }),
        }
    }

    #[test]
    fn calendar_contains_one_event_per_warranty() {
        let now = Utc
            .with_ymd_and_hms(2026, 12, 10, 12, 0, 0)
            .single()
            .expect("time");
        let ics = calendar(&[doc_with_warranty("Bosch drill", (2028, 1, 31))], now);
        assert!(ics.starts_with("BEGIN:VCALENDAR\r\n"));
        assert!(ics.ends_with("END:VCALENDAR\r\n"));
        assert_eq!(ics.matches("BEGIN:VEVENT").count(), 1);
        assert!(ics.contains("DTSTART;VALUE=DATE:20280131"));
        assert!(ics.contains("DTEND;VALUE=DATE:20280201"));
        assert!(ics.contains("DTSTAMP:20261210T120000Z"));
        assert!(ics.contains("UID:keeplocal-7-20280131@keeplocal.local"));
    }

    #[test]
    fn documents_without_warranty_are_skipped() {
        let now = Utc
            .with_ymd_and_hms(2026, 12, 10, 12, 0, 0)
            .single()
            .expect("time");
        let mut doc = doc_with_warranty("Plain", (2028, 1, 31));
        doc.warranty = None;
        let ics = calendar(&[doc], now);
        assert_eq!(ics.matches("BEGIN:VEVENT").count(), 0);
    }

    #[test]
    fn reserved_characters_are_escaped() {
        assert_eq!(escape_text("a,b;c\\d\ne"), "a\\,b\\;c\\\\d\\ne");
        let now = Utc
            .with_ymd_and_hms(2026, 12, 10, 12, 0, 0)
            .single()
            .expect("time");
        let ics = calendar(&[doc_with_warranty("Bosch drill", (2028, 1, 31))], now);
        let unfolded = ics.replace("\r\n ", "");
        assert!(unfolded.contains("vendor Bosch\\, Power\\; Tools"));
    }

    #[test]
    fn long_arabic_lines_fold_without_breaking_utf8() {
        let long = format!("SUMMARY:{}", escape_text(&"ضمان سنة كاملة ".repeat(10)));
        let folded = fold(&long);
        assert!(folded.contains("\r\n "));
        for line in folded.split("\r\n") {
            assert!(line.len() <= 75, "line too long: {} bytes", line.len());
        }
        assert!(std::str::from_utf8(folded.as_bytes()).is_ok());
    }

    #[test]
    fn folding_short_line_only_adds_crlf() {
        assert_eq!(fold("VERSION:2.0"), "VERSION:2.0\r\n");
    }
}
