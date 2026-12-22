# Instructions for agents implementing Scripture

- This is a Rust workspace (`crates/*`), edition 2024. Keep `cargo fmt`, `cargo clippy -D warnings` clean.
- `scripture-core` must stay free of network, agent and UI code.
- Prefer small, well-named functions with unit tests next to the code (`#[cfg(test)]`).
- The desktop UI has image snapshots; update snapshots intentionally, never blindly.
