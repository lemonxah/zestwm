default:
    @just --list

build:
    cargo build --release --locked

run *command:
    cargo run --locked --bin zestwm -- {{command}}

check:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets --locked -- -D warnings

test:
    cargo test --workspace --locked
