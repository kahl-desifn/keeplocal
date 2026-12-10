//! Pull vendor, kind, date, total and warranty length out of a document.
//!
//! The regex pass always runs and is the fallback. A local Ollama model is used
//! when it is reachable; every failure degrades to the regex result and records
//! why, so keeplocal works with no model installed at all.

use std::sync::OnceLock;
use std::time::Duration;

use chrono::NaiveDate;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::model::DocKind;

/// Fields recovered from a document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Extracted {
    pub vendor: Option<String>,
    pub kind: Option<DocKind>,
    pub purchased_on: Option<NaiveDate>,
    pub total: Option<String>,
    pub warranty_months: Option<u32>,
}

/// Which engine produced the fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "engine", content = "detail", rename_all = "snake_case")]
pub enum Source {
    /// A local Ollama model answered.
    Ollama,
    /// Regex only, with the reason the model was not used.
    RegexFallback(String),
}

/// Classification result plus provenance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Classified {
    pub fields: Extracted,
    pub source: Source,
}

impl Classified {
    /// True when a local model produced the fields.
    #[must_use]
    pub fn used_model(&self) -> bool {
        matches!(self.source, Source::Ollama)
    }
}

macro_rules! pattern {
    ($name:ident, $expr:expr) => {
        fn $name() -> Option<&'static Regex> {
            static CELL: OnceLock<Option<Regex>> = OnceLock::new();
            CELL.get_or_init(|| Regex::new($expr).ok()).as_ref()
        }
    };
}

pattern!(
    vendor_re,
    r"(?im)^\s*(?:vendor|seller|merchant|store|shop)\s*[:\-]\s*(.+?)\s*$"
);
pattern!(
    warranty_re,
    r"(?i)\bwarrant(?:y|ies)\b[^\d\n]{0,30}(\d{1,3})\s*(months?|mo|years?|yrs?)\b"
);
pattern!(
    total_re,
    r"(?i)(?:grand\s+total|total\s+due|amount\s+due|total)\s*[:\-]?\s*(?:[A-Z]{3}\s*)?([0-9][0-9.,]*)"
);
pattern!(iso_date_re, r"(\d{4})-(\d{2})-(\d{2})");
pattern!(slash_date_re, r"(\d{2})/(\d{2})/(\d{4})");
pattern!(
    named_date_re,
    r"(?i)(\d{1,2})\s+(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\s+(\d{4})"
);
pattern!(
    vendor_ar_re,
    r"(?m)^\s*(?:المتجر|البائع|التاجر|المحل)\s*[:\-]\s*(.+?)\s*$"
);
pattern!(
    warranty_ar_re,
    r"(?:ضمان|الضمان)[^\d\n]{0,15}(\d{1,3})\s*(شهر|أشهر|اشهر|شهور|سنة|سنوات|سنين)"
);
pattern!(
    total_ar_re,
    r"(?:الإجمالي|الاجمالي|الإجمالى|المجموع)\s*[:\-]?\s*(?:[A-Z]{3}\s*)?([0-9][0-9.,]*)"
);

fn month_number(name: &str) -> Option<u32> {
    let lower = name.to_ascii_lowercase();
    let idx = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ]
    .iter()
    .position(|m| lower.starts_with(m))?;
    u32::try_from(idx + 1).ok()
}

/// Regex-only classification. Never fails; missing fields stay `None`.
#[must_use]
pub fn regex_classify(text: &str) -> Extracted {
    let kind = classify_kind(text);

    let vendor = first_capture(&[vendor_re, vendor_ar_re], text).and_then(|raw| clean_vendor(&raw));

    let warranty_months = warranty_months(text);

    let total = first_capture(&[total_re, total_ar_re], text);

    Extracted {
        vendor,
        kind: Some(kind),
        purchased_on: find_date(text),
        total,
        warranty_months,
    }
}

/// Keyword weights per document kind. English and Arabic wording both count, and
/// the strongest signal wins instead of the first one in an if-chain: a manual
/// that mentions a warranty stays a manual, a receipt with a warranty line stays
/// a receipt.
fn kind_keywords(kind: DocKind) -> &'static [(u32, &'static str)] {
    match kind {
        DocKind::Invoice => &[
            (3, "invoice"),
            (3, "فاتورة"),
            (2, "amount due"),
            (2, "bill to"),
            (2, "invoice number"),
        ],
        DocKind::Receipt => &[
            (3, "receipt"),
            (3, "إيصال"),
            (2, "thank you for your purchase"),
            (2, "thank you for shopping"),
            (1, "paid"),
        ],
        DocKind::Warranty => &[
            (3, "warranty certificate"),
            (3, "warranty card"),
            (3, "شهادة ضمان"),
            (2, "warranty"),
            (2, "guarantee"),
            (2, "ضمان"),
        ],
        DocKind::Manual => &[
            (3, "manual"),
            (3, "user guide"),
            (3, "دليل"),
            (2, "assembly"),
            (2, "instructions"),
        ],
        DocKind::Contract => &[
            (3, "contract"),
            (3, "agreement"),
            (3, "عقد"),
            (2, "terms and conditions"),
        ],
        DocKind::Other => &[],
    }
}

/// Order used to break ties: the more specific document type wins.
fn tie_rank(kind: DocKind) -> u8 {
    match kind {
        DocKind::Invoice => 5,
        DocKind::Receipt => 4,
        DocKind::Warranty => 3,
        DocKind::Manual => 2,
        DocKind::Contract => 1,
        DocKind::Other => 0,
    }
}

fn classify_kind(text: &str) -> DocKind {
    let lower = text.to_ascii_lowercase();
    let mut best: Option<(DocKind, u32)> = None;
    for kind in [
        DocKind::Invoice,
        DocKind::Receipt,
        DocKind::Warranty,
        DocKind::Manual,
        DocKind::Contract,
    ] {
        let score: u32 = kind_keywords(kind)
            .iter()
            .map(|(weight, needle)| if lower.contains(needle) { *weight } else { 0 })
            .sum();
        if score == 0 {
            continue;
        }
        let better = match best {
            None => true,
            Some((current, current_score)) => {
                score > current_score
                    || (score == current_score && tie_rank(kind) > tie_rank(current))
            }
        };
        if better {
            best = Some((kind, score));
        }
    }
    best.map(|(kind, _)| kind).unwrap_or(DocKind::Other)
}

/// Trim a vendor candidate back to a plausible company name. Reflowed PDF text
/// glues the whole receipt line together, so cut at the first field keyword and
/// cap the length.
pub fn clean_vendor(raw: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let cutters = [
        " receipt",
        " invoice",
        " order",
        " date",
        " item",
        " total",
        " warranty",
        " tax",
        " thank",
        " subtotal",
        " qty",
        " quantity",
        " number",
        "فاتورة",
        "إيصال",
        "التاريخ",
        "الإجمالي",
        "الاجمالي",
        "ضمان",
        "المنتج",
    ];
    let mut end = raw.len();
    for cutter in cutters {
        if let Some(pos) = lower.find(cutter) {
            if pos < end {
                end = pos;
            }
        }
    }
    let head = raw.get(..end).unwrap_or(raw).trim();
    let trimmed = head.trim_end_matches([':', ',', ';', '-', '|']).trim();
    if trimmed.is_empty() || !trimmed.chars().any(char::is_alphabetic) {
        return None;
    }
    Some(
        trimmed
            .chars()
            .take(60)
            .collect::<String>()
            .trim()
            .to_string(),
    )
}

/// First non-empty capture group 1 across the candidate patterns.
fn first_capture(patterns: &[fn() -> Option<&'static Regex>], text: &str) -> Option<String> {
    for pattern in patterns {
        let Some(regex) = pattern() else { continue };
        let Some(caps) = regex.captures(text) else {
            continue;
        };
        let value = caps
            .get(1)
            .map(|m| m.as_str().trim().to_string())
            .unwrap_or_default();
        if !value.is_empty() {
            return Some(value);
        }
    }
    None
}

/// Warranty length in months, English or Arabic wording.
fn warranty_months(text: &str) -> Option<u32> {
    for pattern in [warranty_re, warranty_ar_re] {
        let Some(regex) = pattern() else { continue };
        let Some(caps) = regex.captures(text) else {
            continue;
        };
        let Some(amount) = caps.get(1).and_then(|m| m.as_str().parse::<u32>().ok()) else {
            continue;
        };
        let unit = caps
            .get(2)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();
        let yearly = unit.to_ascii_lowercase().starts_with('y') || unit.starts_with('س');
        return Some(if yearly {
            amount.saturating_mul(12)
        } else {
            amount
        });
    }
    None
}

fn find_date(text: &str) -> Option<NaiveDate> {
    if let Some(caps) = iso_date_re().and_then(|re| re.captures(text)) {
        let y = caps.get(1)?.as_str().parse::<i32>().ok()?;
        let m = caps.get(2)?.as_str().parse::<u32>().ok()?;
        let d = caps.get(3)?.as_str().parse::<u32>().ok()?;
        if let Some(date) = NaiveDate::from_ymd_opt(y, m, d) {
            return Some(date);
        }
    }
    if let Some(caps) = slash_date_re().and_then(|re| re.captures(text)) {
        let d = caps.get(1)?.as_str().parse::<u32>().ok()?;
        let m = caps.get(2)?.as_str().parse::<u32>().ok()?;
        let y = caps.get(3)?.as_str().parse::<i32>().ok()?;
        if let Some(date) = NaiveDate::from_ymd_opt(y, m, d) {
            return Some(date);
        }
    }
    if let Some(caps) = named_date_re().and_then(|re| re.captures(text)) {
        let d = caps.get(1)?.as_str().parse::<u32>().ok()?;
        let m = month_number(caps.get(2)?.as_str())?;
        let y = caps.get(3)?.as_str().parse::<i32>().ok()?;
        if let Some(date) = NaiveDate::from_ymd_opt(y, m, d) {
            return Some(date);
        }
    }
    None
}

#[derive(Debug, Deserialize)]
struct RawFields {
    vendor: Option<String>,
    kind: Option<String>,
    purchased_on: Option<String>,
    total: Option<String>,
    warranty_months: Option<u32>,
}

/// Ask a local Ollama model for the same fields. Any transport, HTTP or parse
/// problem is returned as a short reason string for the fallback record.
pub fn ollama_classify(
    text: &str,
    base_url: &str,
    model: &str,
) -> std::result::Result<Extracted, String> {
    let prompt = format!(
        "You read receipts, invoices and warranty papers. Reply with JSON only, keys: \
         vendor (string), kind (one of receipt, invoice, warranty, manual, contract, other), \
         purchased_on (YYYY-MM-DD or null), total (string or null), warranty_months (integer or null).\n\nDocument:\n{}",
        text.chars().take(6000).collect::<String>()
    );
    let url = format!("{}/api/generate", base_url.trim_end_matches('/'));
    let body = serde_json::json!({
        "model": model,
        "prompt": prompt,
        "stream": false,
        "format": "json",
    });
    let response = ureq::post(&url)
        .timeout(Duration::from_secs(20))
        .send_json(body)
        .map_err(|e| format!("ollama request failed: {e}"))?;
    let payload: serde_json::Value = response
        .into_json()
        .map_err(|e| format!("ollama returned non-JSON: {e}"))?;
    let raw_text = payload
        .get("response")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "ollama response had no response field".to_string())?;
    let raw: RawFields = serde_json::from_str(raw_text)
        .map_err(|e| format!("ollama JSON did not match the schema: {e}"))?;

    Ok(Extracted {
        vendor: raw
            .vendor
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty()),
        kind: raw.kind.as_deref().and_then(|k| k.parse::<DocKind>().ok()),
        purchased_on: raw
            .purchased_on
            .as_deref()
            .and_then(|d| NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d").ok()),
        total: raw
            .total
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty()),
        warranty_months: raw.warranty_months,
    })
}

/// Classify with the model when one is configured and reachable, else regex.
#[must_use]
pub fn classify(text: &str, ollama: Option<(&str, &str)>) -> Classified {
    let fallback = regex_classify(text);
    match ollama {
        Some((url, model)) => match ollama_classify(text, url, model) {
            Ok(mut fields) => {
                // Fill any hole the model left with the regex answer.
                if fields.vendor.is_none() {
                    fields.vendor = fallback.vendor.clone();
                }
                if fields.kind.is_none() {
                    fields.kind = fallback.kind;
                }
                if fields.purchased_on.is_none() {
                    fields.purchased_on = fallback.purchased_on;
                }
                if fields.total.is_none() {
                    fields.total = fallback.total.clone();
                }
                if fields.warranty_months.is_none() {
                    fields.warranty_months = fallback.warranty_months;
                }
                Classified {
                    fields,
                    source: Source::Ollama,
                }
            }
            Err(reason) => Classified {
                fields: fallback,
                source: Source::RegexFallback(reason),
            },
        },
        None => Classified {
            fields: fallback,
            source: Source::RegexFallback("ollama disabled".to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECEIPT: &str = "Vendor: Bosch Power Tools\nReceipt\nDate: 2026-01-31\nTotal: USD 249.00\nWarranty: 24 months\n";

    #[test]
    fn regex_reads_a_plain_receipt() {
        let fields = regex_classify(RECEIPT);
        assert_eq!(fields.vendor.as_deref(), Some("Bosch Power Tools"));
        assert_eq!(fields.kind, Some(DocKind::Receipt));
        assert_eq!(fields.purchased_on, NaiveDate::from_ymd_opt(2026, 1, 31));
        assert_eq!(fields.total.as_deref(), Some("249.00"));
        assert_eq!(fields.warranty_months, Some(24));
    }

    #[test]
    fn years_are_converted_to_months() {
        let fields = regex_classify("Invoice\nWarranty: 3 years\n");
        assert_eq!(fields.warranty_months, Some(36));
        assert_eq!(fields.kind, Some(DocKind::Invoice));
    }

    #[test]
    fn day_month_name_dates_parse() {
        let fields = regex_classify("Receipt\n3 March 2026\nTotal: 12.50\n");
        assert_eq!(fields.purchased_on, NaiveDate::from_ymd_opt(2026, 3, 3));
    }

    #[test]
    fn arabic_text_does_not_break_classification() {
        let text = "متجر النور\nفاتورة\nالتاريخ: 2026-02-02\nالإجمالي: 450.00\nضمان 12 شهر\n";
        let fields = regex_classify(text);
        assert_eq!(fields.purchased_on, NaiveDate::from_ymd_opt(2026, 2, 2));
        assert_eq!(fields.total.as_deref(), Some("450.00"));
        assert_eq!(fields.warranty_months, Some(12));
    }

    #[test]
    fn a_manual_that_mentions_a_warranty_stays_a_manual() {
        let text = "# BEKANT desk assembly manual\n\n1. Attach the legs.\n\nWarranty 10 years on the frame.";
        assert_eq!(regex_classify(text).kind, Some(DocKind::Manual));
    }

    #[test]
    fn arabic_invoice_stays_an_invoice_despite_a_warranty_line() {
        let text = "متجر النور\nفاتورة\nالتاريخ: 2026-02-02\nالإجمالي: 18450.00\nضمان 36 شهر";
        assert_eq!(regex_classify(text).kind, Some(DocKind::Invoice));
    }

    #[test]
    fn arabic_warranty_certificate_is_a_warranty() {
        let text = "شهادة ضمان\nالمنتج: غسالة\nالضمان 24 شهر من تاريخ الشراء";
        assert_eq!(regex_classify(text).kind, Some(DocKind::Warranty));
    }

    #[test]
    fn reflowed_pdf_line_is_cut_back_to_the_vendor() {
        let text = "Vendor: Bosch Power Tools Receipt Order 88231-A Date: 2026-01-31 Item: GSB 18V-55 Total: USD 249.00 Warranty: 24 months";
        let fields = regex_classify(text);
        assert_eq!(fields.vendor.as_deref(), Some("Bosch Power Tools"));
    }

    #[test]
    fn reflowed_arabic_line_is_cut_back_to_the_vendor() {
        let text = "البائع: متجر النور فاتورة التاريخ: 2026-02-02 الإجمالي: 18450.00";
        let fields = regex_classify(text);
        assert_eq!(fields.vendor.as_deref(), Some("متجر النور"));
    }

    #[test]
    fn vendor_without_letters_is_rejected() {
        assert_eq!(clean_vendor("1234 --- 5678"), None);
        assert_eq!(clean_vendor(""), None);
        assert_eq!(clean_vendor("Acme, Inc.;"), Some("Acme, Inc.".to_string()));
    }

    #[test]
    fn long_vendor_names_are_capped() {
        let long = "A".repeat(200);
        let cleaned = clean_vendor(&long).unwrap_or_default();
        assert_eq!(cleaned.chars().count(), 60);
    }

    #[test]
    fn empty_input_yields_other_kind() {
        let fields = regex_classify("");
        assert_eq!(fields.kind, Some(DocKind::Other));
        assert!(fields.vendor.is_none());
    }

    #[test]
    fn unreachable_model_falls_back_and_says_why() {
        let out = classify(RECEIPT, Some(("http://127.0.0.1:9", "llama3.2")));
        assert!(!out.used_model());
        match &out.source {
            Source::RegexFallback(reason) => assert!(reason.contains("ollama request failed")),
            Source::Ollama => panic!("expected the regex fallback"),
        }
        assert_eq!(out.fields.warranty_months, Some(24));
    }

    #[test]
    fn missing_model_configuration_uses_regex() {
        let out = classify(RECEIPT, None);
        assert!(!out.used_model());
        assert_eq!(out.fields.vendor.as_deref(), Some("Bosch Power Tools"));
    }
}
