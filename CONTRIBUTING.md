# Contributing to s3fast

Thank you for your interest in contributing to **s3fast**!

## Development Setup

1. Install the latest stable Rust toolchain (Edition 2024 / Rust 1.88+).
2. Clone the repository and verify the build and tests:
   ```bash
   cargo test --workspace
   cargo clippy --workspace --all-targets
   ```

## Guidelines

- **Language**: All source code, identifiers, comments, commit messages, and documentation must be in **English**. User-facing UI strings must be added to `crates/s3fast-ui/src/i18n.rs` for all supported locales (`EN`, `PT_BR`, `ES`).
- **Formatting & Lints**: Run `cargo fmt --all` and `cargo clippy --workspace --all-targets` before opening a Pull Request.
- **GPUI Accessibility**: Every `Label` or `Button` created inside a loop or helper function must have a unique `.id(...)` to avoid duplicate accessibility node IDs on Windows.
- **No Plaintext Secrets**: Never log or persist `secret_access_key` or `session_token` into `transfers.json`, `session.json`, or crash logs.
- **Tests**: Add unit tests in `s3fast-core` for any new parsing, persistence, or S3 helper logic.

## Pull Request Process

1. Create a focused feature or bugfix branch.
2. Ensure `cargo fmt --check`, `cargo clippy --workspace --all-targets`, and `cargo test --workspace` pass cleanly.
3. Open a Pull Request describing the motivation, changes, and screenshots for UI updates.
