#!/usr/bin/env bash
# Pilot (never merged): names the XCTest classes and selectors that decide "App animations complete".
set -uo pipefail
platform="$DEVELOPER_DIR/Platforms/iPhoneSimulator.platform/Developer"
pattern='quiesc|AnimationsIdle|animationsHaveFinished|isAnimationInProgress|animationDidSt|IdleNotifier|interactionOptions|skipP(re|ost)Event'
find "$platform/Library" "$platform/usr/lib" -type d -name 'XC*.framework' -prune -print 2>/dev/null | sort -u | while read -r framework; do
  binary="$framework/$(basename "$framework" .framework)"
  [ -e "$binary" ] || continue
  xcrun dyld_info -objc "$binary" > "$RUNNER_TEMP/objc.txt" 2>"$RUNNER_TEMP/objc.err"
  echo "FRAMEWORK ${framework#"$platform"} lines=$(wc -l < "$RUNNER_TEMP/objc.txt" | tr -d ' ') error=$(head -c 120 "$RUNNER_TEMP/objc.err")"
  awk -v pattern="$pattern" '
    /@interface|@protocol/ { owner = $0 }
    tolower($0) ~ tolower(pattern) { if (owner != shown) { print "  " owner; shown = owner } if ($0 != owner) print "      " $0 }
  ' "$RUNNER_TEMP/objc.txt"
done
echo "STRINGS that name an environment or defaults switch"
for name in XCTAutomationSupport XCUIAutomation XCTestCore; do
  binary=$(find "$platform/Library" -path "*$name.framework/$name" | head -1)
  [ -n "$binary" ] && strings -a "$binary" | grep -iE 'quiescence|animations? (complete|idle)|WaitForAnim|DisableAnim|IdleTimeout' | sort -u | sed "s/^/  $name: /" | head -60
done
xcrun simctl list runtimes | tail -5
which heap lldb leaks sample
