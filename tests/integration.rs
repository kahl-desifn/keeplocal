//! End-to-end tests over the real fixtures in `fixtures/`.

use std::path::PathBuf;

use keeplocal::db::Store;
use keeplocal::ingest::{all_ok, ingest_paths};
use keeplocal::server::{router, AppState};
use keeplocal::{ics, ingest::IngestReport};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn find<'a>(reports: &'a [IngestReport], needle: &str) -> &'a IngestReport {
    reports
        .iter()
        .find(|r| r.path.contains(needle))
        .unwrap_or_else(|| panic!("no report for {needle}"))
}

fn pdftotext_available() -> bool {
    std::process::Command::new("pdftotext")
        .arg("-v")
        .output()
        .is_ok_and(|out| out.status.success())
}

#[test]
fn imports_real_fixtures_with_expected_fields() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(&dir.path().join("vault.db")).expect("store");
    let reports = ingest_paths(&store, &[fixtures()], None).expect("ingest");

    let bosch = find(&reports, "receipt-bosch-drill.txt");
    assert_eq!(bosch.kind, "receipt");
    assert_eq!(bosch.vendor.as_deref(), Some("Bosch Power Tools"));
    assert_eq!(bosch.total.as_deref(), Some("249.00"));
    assert_eq!(bosch.purchased_on.as_deref(), Some("2026-01-31"));
    assert_eq!(bosch.warranty_expires.as_deref(), Some("2028-01-31"));
    assert!(bosch.engine.starts_with("regex-fallback"));

    let ikea = find(&reports, "invoice-ikea-desk.txt");
    assert_eq!(ikea.kind, "invoice");
    assert_eq!(ikea.total.as_deref(), Some("12,450.00"));
    assert_eq!(ikea.warranty_expires.as_deref(), Some("2036-03-14"));

    let arabic = find(&reports, "invoice-arabic-ac.txt");
    assert_eq!(arabic.vendor.as_deref(), Some("متجر النور"));
    assert_eq!(arabic.total.as_deref(), Some("18450.00"));
    assert_eq!(arabic.warranty_expires.as_deref(), Some("2029-02-02"));

    let arabic_warranty = find(&reports, "warranty-card-arabic.txt");
    assert_eq!(arabic_warranty.kind, "warranty");
    assert_eq!(
        arabic_warranty.warranty_expires.as_deref(),
        Some("2028-06-15")
    );

    let manual = find(&reports, "manual-bekant.md");
    assert_eq!(manual.kind, "manual");

    let notes = find(&reports, "notes.txt");
    assert_eq!(notes.kind, "other");
    assert!(notes.vendor.is_none());

    // A malformed PDF must be reported, not silently swallowed.
    let broken = find(&reports, "broken.pdf");
    assert!(broken.error.is_some());
    assert!(!all_ok(&reports));

    if pdftotext_available() {
        let pdf = find(&reports, "receipt-bosch-drill.pdf");
        assert!(pdf.error.is_none(), "pdf import failed: {:?}", pdf.error);
        assert_eq!(pdf.kind, "receipt");
        assert!(
            pdf.text_chars > 40,
            "pdf text too short: {}",
            pdf.text_chars
        );
    }
}

#[test]
fn search_and_warranty_export_work_on_imported_data() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(&dir.path().join("vault.db")).expect("store");
    ingest_paths(&store, &[fixtures()], None).expect("ingest");

    let hits = store.search("bosch", 10).expect("search");
    let expected_hits = if pdftotext_available() { 2 } else { 1 };
    assert_eq!(hits.len(), expected_hits, "bosch hits: {hits:?}");
    assert!(hits
        .iter()
        .all(|h| h.document.title.to_lowercase().contains("bosch")));

    let arabic_hits = store.search("مكيف", 10).expect("arabic search");
    assert_eq!(arabic_hits.len(), 1);

    let warranties = store.warranties_until(None).expect("warranties");
    let expected_warranties = if pdftotext_available() { 5 } else { 4 };
    assert_eq!(warranties.len(), expected_warranties);

    let body = ics::calendar(&warranties, chrono::Utc::now());
    assert_eq!(body.matches("BEGIN:VEVENT").count(), expected_warranties);
    assert!(body.contains("DTSTART;VALUE=DATE:20280131"));
    assert!(body.contains("BEGIN:VCALENDAR") && body.contains("END:VCALENDAR"));
    let out = dir.path().join("warranties.ics");
    std::fs::write(&out, &body).expect("write ics");
    let written = std::fs::read_to_string(&out).expect("read ics");
    assert_eq!(
        written
            .lines()
            .filter(|l| l.starts_with("BEGIN:VEVENT"))
            .count(),
        expected_warranties
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_api_serves_docs_search_and_calendar() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(&dir.path().join("vault.db")).expect("store");
    ingest_paths(&store, &[fixtures().join("receipt-bosch-drill.txt")], None).expect("ingest");

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let state = AppState {
        store,
        ollama: None,
    };
    tokio::spawn(async move {
        let _ = axum::serve(listener, router(state)).await;
    });

    let base = format!("http://{addr}");
    let index = ureq::get(&base)
        .call()
        .expect("index")
        .into_string()
        .expect("body");
    assert!(index.contains("keeplocal"));

    let docs: serde_json::Value = ureq::get(&format!("{base}/api/docs"))
        .timeout(std::time::Duration::from_secs(10))
        .call()
        .expect("docs")
        .into_json()
        .expect("json");
    assert_eq!(docs["count"], 1);

    let hits: serde_json::Value = ureq::get(&format!("{base}/api/search?q=bosch"))
        .timeout(std::time::Duration::from_secs(10))
        .call()
        .expect("search")
        .into_json()
        .expect("json");
    assert_eq!(hits["count"], 1);

    let ics = ureq::get(&format!("{base}/api/warranties.ics"))
        .timeout(std::time::Duration::from_secs(10))
        .call()
        .expect("ics")
        .into_string()
        .expect("body");
    assert!(ics.starts_with("BEGIN:VCALENDAR"));

    let health = ureq::get(&format!("{base}/healthz"))
        .timeout(std::time::Duration::from_secs(10))
        .call()
        .expect("health")
        .into_string()
        .expect("body");
    assert_eq!(health, "ok");
}
