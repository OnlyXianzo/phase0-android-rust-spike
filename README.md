# Phase 0 Feasibility Spike: React Native (Expo) + Kotlin + UniFFI + Rust + SQLCipher on Android

Repository for proving the end-to-end Android native architecture:
React Native (Expo, TypeScript, Hermes) -> Expo Native Module (Kotlin) -> UniFFI Kotlin bindings -> Rust `financial-core` -> `rusqlite` (`bundled-sqlcipher-vendored-openssl`) + Android Keystore AES-256-GCM.

See [`spikes/android-rust/REPORT.md`](./spikes/android-rust/REPORT.md) and [`spikes/android-rust/README.md`](./spikes/android-rust/README.md) for architecture details, CI setup, local build instructions, and verified test/benchmark results.
