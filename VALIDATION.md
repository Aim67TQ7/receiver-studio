# Validation — December 11, 2026

Built on macOS for Apple Silicon (aarch64-apple-darwin).

- `cargo test --locked`: 11 passed, 0 failed.
- `cargo clippy --all-targets --locked -- -D warnings`: passed.
- `cargo fmt --check`: passed before final packaging; final source formatted.
- Release build and macOS .app bundle: passed.
- Ad-hoc code-signature verification and Info.plist lint: passed.
- Final packaged app launched through the native desktop interface.
- Refresh USB clicked successfully; app remained responsive and reported zero
  Logitech vendor HID interfaces. Empty-state instructions and controls were
  visible; final text rendering was checked.
- Read-only `--diagnose` inventory: zero Logitech vendor HID interfaces.

## Automated protocol coverage

Tests exercise bounded report encoding, HID++ errors, subregister reply matching,
interleaved notifications, receiver-family allowlisting, bounds-checked names,
identity-based readback, keyboard/mouse authentication challenge formatting,
discovery identity isolation, cancellation cleanup and notification restoration,
simulated Unifying pairing with/without persistent readback, and simulated Bolt
discovery/approval/authentication followed by receiver readback.

## Still requires physical hardware

No receiver was detected. The following remain unverified on real hardware:
Unifying/Bolt pairing, macOS receiver access permissions, keyboard/mouse input
following pairing, physical unplug/replug during each phase, cancellation with a
live receiver, same-model receiver selection, and Intel Mac execution. Simulated
protocol results are not evidence of hardware success. Native pairing is labeled
experimental in the app and README.

Direct Bluetooth pairing is intentionally handled by macOS Bluetooth settings.
Nano, Lightspeed and unrecognized receiver native pairing are disabled.
