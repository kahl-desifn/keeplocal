#!/usr/bin/env bash
# End-to-end acceptance test: runs the real release binary against the real
# fixtures in fixtures/ and asserts exact outcomes.
set -uo pipefail
cd "$(dirname "$0")/.."

BIN="${KEEPLOCAL_BIN:-target/release/keeplocal}"
if [ ! -x "$BIN" ]; then
  echo "building release binary..."
  cargo build --release || exit 1
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
DB="$WORK/vault.db"
PASS=0
FAIL=0

ok()   { echo "PASS  $1"; PASS=$((PASS + 1)); }
bad()  { echo "FAIL  $1"; FAIL=$((FAIL + 1)); }
check() { local name="$1"; shift; if "$@" >/dev/null 2>&1; then ok "$name"; else bad "$name"; fi; }
contains() { grep -qF -- "$2" "$1"; }

echo "== import fixtures"
"$BIN" --db "$DB" --no-ollama import fixtures > "$WORK/import.jsonl" 2> "$WORK/import.err"
IMPORT_RC=$?
[ "$IMPORT_RC" -eq 1 ] && ok "import exits 1 when one fixture is broken" || bad "import exit code was $IMPORT_RC, expected 1"
[ "$(wc -l < "$WORK/import.jsonl")" -eq 8 ] && ok "eight reports, one per fixture file" || bad "expected 8 report lines, got $(wc -l < "$WORK/import.jsonl")"
contains "$WORK/import.jsonl" '"warranty_expires":"2028-01-31"' && ok "Bosch warranty expiry computed as 2028-01-31" || bad "Bosch warranty expiry missing"
contains "$WORK/import.jsonl" '"kind":"warranty"' && ok "Arabic warranty certificate classified as warranty" || bad "warranty certificate misclassified"
contains "$WORK/import.jsonl" '"kind":"invoice"' && ok "IKEA invoice classified" || bad "IKEA invoice not classified"
contains "$WORK/import.jsonl" 'متجر النور' && ok "Arabic vendor extracted" || bad "Arabic vendor missing"
contains "$WORK/import.jsonl" 'regex-fallback' && ok "regex fallback recorded when Ollama is off" || bad "no fallback provenance"
contains "$WORK/import.jsonl" '"error":"pdf text extraction failed' && ok "broken.pdf reported as an error" || bad "broken.pdf was not reported"

echo "== missing path"
"$BIN" --db "$DB" --no-ollama import "$WORK/does-not-exist" >/dev/null 2>&1
[ $? -ne 0 ] && ok "missing path exits non-zero" || bad "missing path exited 0"

echo "== search"
"$BIN" --db "$DB" --no-ollama search bosch > "$WORK/search.txt" 2>&1
grep -qi "bosch drill" "$WORK/search.txt" && ok "search finds the Bosch receipt" || bad "search missed Bosch"
contains "$WORK/search.txt" "hit(s)" && ok "search prints a hit count" || bad "no hit count line"
"$BIN" --db "$DB" --no-ollama search "مكيف" > "$WORK/search-ar.txt" 2>&1
contains "$WORK/search-ar.txt" "1 hit(s)" && ok "Arabic search finds the AC warranty" || bad "Arabic search failed"
"$BIN" --db "$DB" --no-ollama search 'zzz-no-such-term' > "$WORK/search-none.txt" 2>&1
contains "$WORK/search-none.txt" "0 hit(s)" && ok "unknown term returns zero hits" || bad "unknown term handling"

echo "== list and stats"
"$BIN" --db "$DB" --no-ollama list > "$WORK/list.txt" 2>&1
contains "$WORK/list.txt" "document(s)" && ok "list prints documents" || bad "list output missing"
"$BIN" --db "$DB" --no-ollama stats > "$WORK/stats.txt" 2>&1
contains "$WORK/stats.txt" "documents: 7" && ok "stats counts the seven imported documents" || bad "stats count wrong: $(cat "$WORK/stats.txt")"

echo "== ics export"
"$BIN" --db "$DB" --no-ollama export-ics --out "$WORK/warranties.ics" > "$WORK/ics.txt" 2>&1
contains "$WORK/warranties.ics" "BEGIN:VCALENDAR" && ok "ics has VCALENDAR" || bad "ics missing VCALENDAR"
contains "$WORK/warranties.ics" "DTSTART;VALUE=DATE:20280131" && ok "ics has the Bosch expiry" || bad "ics missing Bosch event"
contains "$WORK/warranties.ics" "DTSTART;VALUE=DATE:20290202" && ok "ics has the Arabic receipt expiry" || bad "ics missing Arabic event"
[ "$(grep -c $'\r$' "$WORK/warranties.ics")" -eq "$(wc -l < "$WORK/warranties.ics")" ] && ok "ics uses CRLF line endings" || bad "ics line endings are not CRLF"
awk '{ sub(/\r$/, ""); if (length($0) > 75) { print "long line: " length($0); exit 1 } }' "$WORK/warranties.ics" && ok "ics lines fold at 75 octets" || bad "ics has an over-long line"
[ "$(grep -c 'BEGIN:VEVENT' "$WORK/warranties.ics")" -eq 5 ] && ok "five warranty events" || bad "wrong event count"

echo "== ics parsed by a real library"
if python3 -c "import icalendar" >/dev/null 2>&1; then
  python3 - "$WORK/warranties.ics" <<'PY'
import sys, icalendar
cal = icalendar.Calendar.from_ical(open(sys.argv[1], "rb").read())
events = [c for c in cal.walk("VEVENT")]
starts = sorted(str(e["DTSTART"].dt) for e in events)
print("parsed events:", len(events), starts)
assert len(events) == 5, events
assert "2028-01-31" in starts
assert "2029-02-02" in starts
PY
  [ $? -eq 0 ] && ok "icalendar parses the export" || bad "icalendar could not parse the export"
else
  echo "SKIP  python icalendar not installed (structure checked above)"
fi

echo "== http api"
PORT=18787
"$BIN" --db "$DB" --no-ollama serve --addr "127.0.0.1:$PORT" > "$WORK/serve.log" 2>&1 &
SERVER_PID=$!
for _ in $(seq 1 40); do
  curl -sf "http://127.0.0.1:$PORT/healthz" >/dev/null 2>&1 && break
  sleep 0.25
done
curl -sf "http://127.0.0.1:$PORT/healthz" | grep -qx ok && ok "healthz answers ok" || bad "healthz failed"
curl -sf "http://127.0.0.1:$PORT/" | grep -q "keeplocal" && ok "embedded UI is served" || bad "UI not served"
curl -sf "http://127.0.0.1:$PORT/api/docs" | grep -q '"count":7' && ok "api/docs returns seven documents" || bad "api/docs wrong"
curl -sf "http://127.0.0.1:$PORT/api/search?q=bosch" | grep -q '"count":2' && ok "api/search finds both Bosch files" || bad "api/search wrong"
curl -sf "http://127.0.0.1:$PORT/api/warranties.ics" | grep -q "BEGIN:VCALENDAR" && ok "api serves the calendar" || bad "api calendar missing"
kill "$SERVER_PID" 2>/dev/null
wait "$SERVER_PID" 2>/dev/null

echo
echo "passed: $PASS  failed: $FAIL"
[ "$FAIL" -eq 0 ] || exit 1
