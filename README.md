# Phase 0 Feasibility Spike: React Native (Expo) + Kotlin + UniFFI + Rust + SQLCipher on Android

Repository proving the end-to-end Android native architecture:

```text
React Native (Expo SDK 58, TypeScript, Hermes)
  -> Expo Native Module (Kotlin + Android Keystore AES-256-GCM)
  -> UniFFI Kotlin Bindings (0.33.0 + JNA 5.19.1@aar)
  -> Rust financial-core
  -> rusqlite 0.44.0 (bundled-sqlcipher-vendored-openssl)
```

## Key Documents

- **Full Spike Report & GO / NO-GO Recommendation:** [`spikes/android-rust/REPORT.md`](./spikes/android-rust/REPORT.md)
- **Local Build, Physical Device Run, & Log Collection Guide:** [`spikes/android-rust/README.md`](./spikes/android-rust/README.md)
- **Benchmark Raw Data:** [`spikes/android-rust/benchmarks/emulator-api34-benchmarks.json`](./spikes/android-rust/benchmarks/emulator-api34-benchmarks.json)
- **CI Workflow:** [`.github/workflows/phase0.yml`](./.github/workflows/phase0.yml)
