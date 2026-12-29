# Receiver Studio

[![checks](https://github.com/Aim67TQ7/receiver-studio/actions/workflows/ci.yml/badge.svg)](https://github.com/Aim67TQ7/receiver-studio/actions/workflows/ci.yml)

A Rust desktop app for macOS that detects Logitech receivers, reads stored
pairings and pairs compatible devices using native HID++ commands. It uses
eframe/egui for the desktop interface and hidapi for shared macOS HID access.
It does not require Solaar, Python, a web server or Logitech software.

## Scope and status

This is an experimental first version. Compile/test results and actual hardware
verification are separate; see VALIDATION.md. No physical pairing is certified
until exercised with your receiver and device.

| Connection | This version |
| --- | --- |
| Unifying C52B / C532 | Native pairing, up to the capacity reported by the receiver |
| Logi Bolt C548 | Native discovery, device confirmation, secure keyboard/mouse challenge, six pairing slots |
| Direct Bluetooth | Opens macOS Bluetooth settings; macOS performs pairing |
| Nano / Lightspeed / unknown Logitech HID | Identifies vendor HID interfaces; native pairing disabled |

A Bolt device requires a Bolt receiver; a Unifying device requires a Unifying
receiver. A Bluetooth device cannot be converted to an incompatible proprietary
receiver by software. This app changes receiver pairings, not firmware or
Easy-Switch channels. Select the intended channel on the physical device first.
The app never removes existing pairings. Using a single-channel device with a new
receiver can make its previous receiver stop working. Keep another input device
available while changing the mouse or keyboard you are currently using.

## Run the app

Open the supplied `Receiver Studio.app`. The bundled build is for Apple Silicon.
For an Intel Mac, compile from source on that Mac using the commands below.
The app is locally ad-hoc signed, not Apple notarized.

1. Plug in the receiver and click **Refresh USB**.
2. Select its entry. If you have two identical receivers, their HID paths remain
   distinct; unplug one and refresh if you need to identify which is which.
3. Inspect the stored devices. Choose **Pair a device**.
4. For Unifying, turn the device off and on. For Bolt, hold its connect or
   Easy-Switch button for about three seconds until it blinks quickly.
5. For Bolt, confirm the discovered device. Complete the displayed keyboard code
   on the *new keyboard*, or the left/right click sequence on the *new mouse*.
6. Wait for receiver readback verification, then check typing or pointer motion.

Only the selected receiver is opened. Each pairing session has a 60-second
receiver timeout and a 65-second application deadline. Cancel and app close
attempt to close pairing/discovery and restore the prior notification flags.
Unexpected disconnects can prevent cleanup; the app reports this and asks you to
reconnect the receiver. A receiver response alone is not a successful pairing:
the completion event must match a new identity read from its pairing table.

If the receiver cannot be opened, use **Input Monitoring**, enable Receiver Studio
under Privacy & Security, and quit/reopen it. Quit other pairing utilities if
commands time out. No administrator/root access is needed by the app.

The paired-device list reflects stored slots, not live connectivity or battery
level. Refresh is manual. Unsupported or incomplete reads disable pairing instead
of treating an inaccessible receiver as empty. No telemetry, cloud accounts or
network calls are used by the app; help links open your browser only on request.

## Build from source

Install Rust stable and Apple's Xcode Command Line Tools. Then:

```sh
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
./scripts/bundle-macos.sh
open 'dist/Receiver Studio.app'
```

The initial build needs network access to download pinned Cargo.lock dependencies.
The resulting app runs locally. `cargo run --locked` runs the development build.
`cargo run --locked -- --diagnose` prints a read-only HID receiver inventory;
it does not open receivers or send pairing commands.

## Design

- `src/protocol.rs`: bounded HID reports, register request matching, error decoding,
  fixed reply deadlines, preservation of interleaved notifications.
- `src/receiver.rs`: receiver allowlist, distinct HID paths, shared access, pairing
  table/name parsing and independent identity comparison.
- `src/pairing.rs`: serialized pairing, Bolt discovery identity binding, explicit
  device approval, passcode prompts, timeouts, cancellation and cleanup.
- `src/main.rs`: desktop UI, background work, settings links and read-only diagnostics.

## Protocol and compatibility references

The implementation uses published HID++ register/report behavior. Reference
material consulted: [Solaar receiver protocol implementation](https://github.com/pwr-Solaar/Solaar/blob/master/lib/logitech_receiver/receiver.py),
[notification descriptions](https://github.com/pwr-Solaar/Solaar/blob/master/lib/logitech_receiver/notifications.py),
and [receiver USB identifiers](https://github.com/pwr-Solaar/Solaar/blob/master/lib/logitech_receiver/base_usb.py).
Solaar is an independent GPL-2.0-or-later project, not a bundled dependency.
This app is independently implemented in Rust; protocol constants are used for
interoperability. Dependency licenses are distributed in THIRD-PARTY-LICENSES.txt.

[Logitech: receiver family compatibility](https://support.logi.com/hc/en-ch/articles/1500012483162-What-is-the-difference-between-Bolt-and-Unifying-receivers)
· [Logitech: Bolt pairing](https://support.logi.com/hc/en-us/articles/1500007354982-How-to-connect-a-Bolt-device)

Independent software; not affiliated with Logitech.
