# Format + regenerate the public-API surface snapshots (docs/public-api/).
# The snapshot runner lives in the standalone apidoc/ package, so it is never
# built or run by plain `cargo test` or any CI job.
fmt:
    cargo fmt
    cargo test --manifest-path apidoc/Cargo.toml

# Regenerate the public-API surface snapshots only
api-doc:
    cargo test --manifest-path apidoc/Cargo.toml

# Verify the committed snapshots are current
api-doc-check:
    ZEN_API_DOC=check cargo test --manifest-path apidoc/Cargo.toml

clippy:
    cargo clippy --all-targets --all-features -- -D warnings

test:
    cargo test --all-features

build:
    cargo build --all-features

doc:
    cargo doc --all-features --no-deps

feature-check:
    cargo check --no-default-features
    cargo check --features std
    cargo check --features bmp
    cargo check --features rgb
    cargo check --features imgref
    cargo check --features convert
    cargo test --no-default-features
    cargo test --features bmp
    cargo test --features pnm
    cargo test --features pnm,convert
    cargo test --features farbfeld
    cargo test --features all
    cargo test --all-features

ci: fmt clippy test feature-check

check-no-std:
    cargo check --no-default-features --target wasm32-unknown-unknown

test-i686:
    cross test --all-features --target i686-unknown-linux-gnu

test-armv7:
    cross test --all-features --target armv7-unknown-linux-gnueabihf

test-cross: test-i686 test-armv7

# Six format families, exact encoded bytes and pixels across runtime tiers.
arm-codec-audit filter="":
    CARGO_BUILD_JOBS=4 RAYON_NUM_THREADS=4 OMP_NUM_THREADS=4 TMPDIR="$HOME/tmp" nice -n 19 cargo bench --bench codecs --all-features -- --group="{{filter}}"

# Cross-check the inventories against exiftool and ImageMagick (needs both installed).
inventory-oracle:
    INVENTORY_ORACLE_EXIFTOOL=$(command -v exiftool) INVENTORY_ORACLE_MAGICK=$(command -v magick) \
        cargo test --features all,inventory --test inventory_oracle -- --ignored --nocapture

metadata-check:
    cargo test --features all,inventory --test inventory --test inventory_corpus --test inventory_mem --test inventory_review --test inventory_review2 --test inventory_regression --test inventory_feature
    cargo clippy --features all,inventory --lib --tests -- -D warnings
    cargo check --no-default-features --features inventory

metadata-feature-check:
    cargo test --features all --test inventory_feature
    cargo test --features all,inventory --test inventory_feature

metadata-portability:
    CARGO_TARGET_I686_UNKNOWN_LINUX_GNU_RUNNER=env cargo test --target i686-unknown-linux-gnu --features all,inventory --test inventory --test inventory_corpus --test inventory_review --test inventory_review2 --test inventory_regression --test inventory_feature
    cargo check --manifest-path fuzz/Cargo.toml --bin inventory
    just api-doc

metadata-api-check:
    #!/usr/bin/env bash
    set -euo pipefail
    baseline=$(cargo read zenbitmaps==0.1.5 --path-only)
    RUSTC_BOOTSTRAP=1 cargo rustdoc --lib --features all,inventory -- -Zunstable-options --output-format json
    RUSTC_BOOTSTRAP=1 cargo rustdoc --manifest-path "$baseline/Cargo.toml" --target-dir "$PWD/target/published-api/0.1.5" --lib --all-features -- -Zunstable-options --output-format json
    cargo semver-checks check-release --current-rustdoc target/doc/zenbitmaps.json --baseline-rustdoc target/published-api/0.1.5/doc/zenbitmaps.json --release-type patch

metadata-cancellation-check:
    cargo test --features all,inventory --test inventory_feature

metadata-traversal-stop-check:
    cargo test --features all,inventory --test inventory_review2 long_inventory_walks_retain_one_shot_timeout -- --exact
    just metadata-check

metadata-cross-corpus-check:
    cargo test --features all,inventory --test inventory_corpus -- --test-threads=1
    actionlint

# Native-pixel policy and inventory checks for all six adapters.
shared-contract-check:
    cargo test --features all,inventory --test shared_contracts
    cargo test --features all --test shared_contracts
    cargo test --features all,convert --test shared_contracts
    cargo clippy --features all,inventory --test shared_contracts -- -D warnings

# QOI through zencodec's sans-I/O contract vs the one-shot paths.
# Capped at 2 s per group (27 groups); narrow with `just bench-qoi-sansio GROUP`.
bench-qoi-sansio filter="":
    CARGO_BUILD_JOBS=4 nice -n 19 cargo bench --bench sansio_qoi --features all,std -- --cpu-policy=unrestricted {{ if filter == "" { "" } else { "--group=" + filter } }}

# QOI on real photos at widths 64..2048 and original size. On first use,
# fetches the first two SDR renders of each imazen-26 camera category
# (1000/1200/1400/1600, about 120 MB) using the render index in the
# imazen-26 checkout. Takes a few minutes.
bench-qoi-photos filter="":
    #!/usr/bin/env bash
    set -euo pipefail
    dir="${ZENBITMAPS_PHOTO_DIR:-$HOME/tmp/qoi-photos/src}"
    index="${IMAZEN26:-$HOME/work/zen/imazen-26}/variant-sets/png-v3-index.tsv"
    mkdir -p "$dir"
    if [ -z "$(ls "$dir"/*.png 2>/dev/null)" ]; then
      for c in 10 12 14 16; do
        awk -F'\t' -v c="^$c" 'NR>1 && $1 ~ c && $3 != "" {print $1"\t"$3}' "$index" | head -2
      done | while IFS=$'\t' read -r id url; do
        curl -sSf -o "$dir/$id.png" "$url"
      done
    fi
    ZENBITMAPS_PHOTO_DIR="$dir" CARGO_BUILD_JOBS=4 nice -n 19 cargo bench --bench qoi_photos --features all,std -- --cpu-policy=unrestricted {{ if filter == "" { "" } else { "--group=" + filter } }}

# Development-only Farbfeld profiling worker; production graph is unchanged.
coz-build:
    cargo build --release --locked --manifest-path tools/coz-profile/Cargo.toml

coz-check:
    cargo fmt --manifest-path tools/coz-profile/Cargo.toml -- --check
    cargo clippy --manifest-path tools/coz-profile/Cargo.toml --all-targets --locked

coz-run profile +args:
    test ! -e "{{profile}}"
    {{env_var_or_default("COZ_BIN", "coz")}} run --source-scope '%/zenbitmaps/src/%' --output "{{profile}}" --- ./tools/coz-profile/target/release/zenbitmaps-coz-profile {{args}}

coz-worker +args:
    ./tools/coz-profile/target/release/zenbitmaps-coz-profile {{args}}

# Regression checks for zero-height farbfeld encoding, including native i686.
check-farbfeld-zero-height:
    cargo fmt -p zenbitmaps -- --check
    cargo test --locked --features farbfeld --lib farbfeld
    CARGO_TARGET_I686_UNKNOWN_LINUX_GNU_RUNNER=env cargo test --locked --target i686-unknown-linux-gnu --features farbfeld --lib farbfeld
    CARGO_TARGET_I686_UNKNOWN_LINUX_GNU_RUNNER=env cargo test --locked --release --target i686-unknown-linux-gnu --features farbfeld --lib farbfeld
    cargo clippy --locked --all-targets --all-features -- -D warnings

# Compare immutable source revisions with complete-byte and spec oracles.
[positional-arguments]
farbfeld-parity *args:
    PYTHONDONTWRITEBYTECODE=1 python3 tools/farbfeld-parity/run.py "$@"


# Prepare immutable snapshots and validate the frozen same-binary Confirm plan.
[positional-arguments]
farbfeld-bench-prepare *args:
    PYTHONDONTWRITEBYTECODE=1 python3 tools/ff-bench/run.py "$@"

# Exercise rejected options and controlled verification/dry-run failures.
[positional-arguments]
farbfeld-bench-check *args:
    bash tools/ff-bench/cli-check.sh
    PYTHONDONTWRITEBYTECODE=1 python3 tools/ff-bench/driver-check.py "$@"

# Validate stable compatibility while tool builds select the current SIMD beta.
beta-cohort-check:
    cargo fmt --check
    cargo clippy --locked --lib -- -D warnings
    cargo test --locked --lib

# Retained row declarations and existing TGA format controls.
tga-declared-rows-check:
    cargo test --locked --features tga --test tga_declared_rows --test tga_conformance --test shared_contracts
    cargo clippy --locked --features tga --lib --test tga_declared_rows -- -D warnings

# Independent-reader diagnostic for canonical 16-bit PNM gray values.
pnm-maxval-probe:
    cargo run --locked --features pnm --example pnm_maxval_probe

# Canonical deep PNM, including shared descriptors and independent reader.
pnm-u16-check:
    cargo test --locked --lib --tests --examples --all-features
    cargo clippy --locked --all-targets --all-features -- -D warnings
    cargo run --locked --features pnm --example pnm_maxval_probe

# PNM current-sample evidence and padded native deep-output regressions.
pnm-depth-check:
    cargo test --locked --all-features --test pnm_ascii_16bit_regression

# Independent numeric readback includes native U16 P5/P6/P7 output.
pnm-depth-oracle:
    cargo run --locked --features pnm --example pnm_maxval_probe
