# TGA declared row contract

`EncodeJob::row_encoder(&declaration)` validates the declared canvas and
descriptor before accepting rows. The row plan retains the full frame and
reports `OutputTiming::AT_FINISH`. Each strip must match the declared width
and descriptor, and the total row count must match the declared height at
finish. A failed push ends the session. Start a new row encoder to retry
with a corrected strip.

The accumulator reserves fallibly, checks the accumulated pixel payload
against the configured limits, and copies active row bytes from strided
input. Encoded output and vector capacity are separate from the retained
payload. Admission, row pushes, and finish honor the retained Pulse and
preserve its cancellation reason.

## Qualification, 2026-10-29

Isolated ARM64 export of base `595949e0`, unchanged Cargo.lock and dependency
pins (core feb09f9f). `run-heavy --mem 3G --jobs 2 -- timeout 900 just
tga-declared-rows-check`, with external CARGO_TARGET_DIR and dev debug disabled.
Full logs retained under `~/tmp/tga-declared-rows-20261029/`.

Baseline: two of three controls fail: one-shot after begin is accepted, and an
unrepresentable canvas is accepted. Shared conformance alone passes. rc101,
45s, peak RSS 0.40GiB, minimum available 14390MiB.

Repair: three controls, 46 existing TGA conformance tests and the shared
contract test pass, plus strict library/regression Clippy. rc0, 21s, peak RSS
0.35GiB, minimum available 14421MiB. Final run adds a fourth control that checks
TimedOut at all three row boundaries; all prior tests and Clippy rerun unchanged:
rc0, 1s, peak RSS 0.16GiB, minimum available 15008MiB.

The row controls compare output to the existing one-shot path, including padded
input, invalid-strip recovery and missing/excess rows. They are protocol and
same-native byte-parity evidence, not a new independent TGA decoder oracle or
codec-performance measurement. No existing assertion was changed. No broad
consumer repin or cross-platform qualification follows from this focused run.

Source SHA256: `ec62e5b158066c5545a83e7425af400a68d25c6a8eea4b4e7d957779615b7ee2`.
Test SHA256: `09fea9da5b9eeb44d29fc7a89aae9be51df7e3cc894f345e4d5315dda65728e2`.
Lock SHA256: `c8159848c9381d5468f5a06bb8dc9d004cf263b20c8837265255bd2fd2d87c00`.
