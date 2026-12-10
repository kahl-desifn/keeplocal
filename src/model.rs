//! Core data types shared by the CLI, the store and the HTTP layer.

use std::fmt;
use std::str::FromStr;

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

/// What kind of document was filed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocKind {
    Receipt,
    Invoice,
    Warranty,
    Manual,
    Contract,
    Other,
}

impl fmt::Display for DocKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Receipt => "receipt",
            Self::Invoice => "invoice",
            Self::Warranty => "warranty",
            Self::Manual => "manual",
            Self::Contract => "contract",
            Self::Other => "other",
        };
        f.write_str(s)
    }
}

impl FromStr for DocKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "receipt" => Ok(Self::Receipt),
            "invoice" => Ok(Self::Invoice),
            "warranty" => Ok(Self::Warranty),
            "manual" => Ok(Self::Manual),
            "contract" => Ok(Self::Contract),
            "other" => Ok(Self::Other),
            other => Err(format!("unknown document kind: {other}")),
        }
    }
}

/// A warranty period attached to a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warranty {
    pub months: u32,
    pub expires_on: NaiveDate,
}

impl Warranty {
    /// Build a warranty that starts on `purchased` and lasts `months` months.
    #[must_use]
    pub fn from_purchase(purchased: NaiveDate, months: u32) -> Self {
        Self {
            months,
            expires_on: add_months(purchased, months),
        }
    }

    /// Days left until the warranty expires relative to `today`.
    #[must_use]
    pub fn days_left(&self, today: NaiveDate) -> i64 {
        (self.expires_on - today).num_days()
    }
}

/// Add `months` calendar months to a date, clamping to the end of the month.
#[must_use]
pub fn add_months(date: NaiveDate, months: u32) -> NaiveDate {
    let mut year = date.year();
    let mut month0 = date.month0() + months;
    year += (month0 / 12) as i32;
    month0 %= 12;
    let month = month0 + 1;
    let day = date.day().min(days_in_month(year, month));
    NaiveDate::from_ymd_opt(year, month, day).unwrap_or(date)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

/// One filed document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    pub id: i64,
    pub title: String,
    pub kind: DocKind,
    pub path: String,
    pub purchased_on: Option<NaiveDate>,
    pub vendor: Option<String>,
    pub total: Option<String>,
    pub warranty: Option<Warranty>,
}

impl Document {
    /// Warranty expiry as an ISO date string, when one is known.
    #[must_use]
    pub fn warranty_expires(&self) -> Option<NaiveDate> {
        self.warranty.as_ref().map(|w| w.expires_on)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_months_clamps_to_month_end() {
        let jan31 = NaiveDate::from_ymd_opt(2026, 1, 31).expect("valid date");
        assert_eq!(
            add_months(jan31, 1),
            NaiveDate::from_ymd_opt(2026, 2, 28).expect("valid date")
        );
    }

    #[test]
    fn leap_year_february_is_handled() {
        let jan31 = NaiveDate::from_ymd_opt(2028, 1, 31).expect("valid date");
        assert_eq!(
            add_months(jan31, 1),
            NaiveDate::from_ymd_opt(2028, 2, 29).expect("valid date")
        );
    }

    #[test]
    fn warranty_from_purchase_uses_month_math() {
        let bought = NaiveDate::from_ymd_opt(2026, 11, 30).expect("valid date");
        let w = Warranty::from_purchase(bought, 24);
        assert_eq!(
            w.expires_on,
            NaiveDate::from_ymd_opt(2028, 11, 30).expect("valid date")
        );
        assert_eq!(
            w.days_left(NaiveDate::from_ymd_opt(2028, 11, 20).expect("valid date")),
            10
        );
    }

    #[test]
    fn doc_kind_round_trips() {
        for raw in [
            "receipt", "invoice", "warranty", "manual", "contract", "other",
        ] {
            let kind: DocKind = raw.parse().expect("known kind");
            assert_eq!(kind.to_string(), raw);
        }
        assert!("bogus".parse::<DocKind>().is_err());
    }
}
