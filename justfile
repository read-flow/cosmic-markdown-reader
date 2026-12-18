# Build the workspace
build *args:
    cargo build --workspace {{args}}

# Run the workspace tests
test *args:
    cargo nextest run --workspace {{args}}

# Format code (requires nightly)
fmt:
    cargo +nightly fmt

# Check formatting without changing files (requires nightly)
fmt-check:
    cargo +nightly fmt --check

# Run clippy on all targets
check *args:
    cargo clippy --workspace --all-targets {{args}}
