#!/usr/bin/env bash
# One part of .github/workflows/measure-trading-day.yml (Gate 1): follows every
# live feed with alerts (files only, no database), until 18:00 New York time or
# the stop limit given in minutes, then reports how long after SEC acceptance
# filings were saved and alerts delivered. Output in out/: the report, the
# delivery log (accession numbers, no names) and the follower's progress lines.
#   measure-part.sh <part> <max-minutes>
set -u
part=$1
max=$2

if [ -z "${OE_USER_AGENT:-}" ]; then
  echo "::error::The repository secret OE_USER_AGENT is not set (Settings > Secrets and variables > Actions): your name and email, as the SEC requires."
  exit 1
fi

now=$(date -u +%s)
stop18=$(TZ=America/New_York date -d "today 18:00" +%s)
day=$(TZ=America/New_York date +%F)
if [ "$(TZ=America/New_York date +%u)" -ge 6 ]; then
  echo "It is the weekend in New York: nothing to measure."; exit 0
fi
if [ "$now" -ge "$stop18" ]; then
  echo "It is after 18:00 in New York: nothing left to measure."; exit 0
fi
until=$(( now + max * 60 ))
[ "$until" -gt "$stop18" ] && until=$stop18
until_iso=$(date -u -d "@$until" +%Y-%m-%dT%H:%M:%SZ)
since_iso=$(date -u -d "@$(( now + 120 ))" +%Y-%m-%dT%H:%M:%SZ)

mkdir -p out
echo "part $part: following until $until_iso, counting filings accepted from $since_iso (New York day $day)"
./target/release/oe follow --alert --until "$until_iso" >out/follow-full.log 2>&1
code=$?
echo "follow exit $code"
./target/release/oe alert-delays "$day" --since "$since_iso" >"out/report-$part.txt" 2>&1
cat "out/report-$part.txt"

# Progress lines only: the full log repeats every alert's text.
grep -E '^(poll|alerts:|stopped|Form )' out/follow-full.log >"out/follow-$part.log" || true
rm -f out/follow-full.log
cp data/alerts/delivered.tsv "out/delivered-$part.tsv" 2>/dev/null || true
echo "part $part: follow exit $code, $day" >"out/summary-$part.txt"
exit 0
