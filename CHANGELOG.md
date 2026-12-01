# Changelog

## 0.3.0 — Internet hosting and Linux desktop preview

- Create an Internet network and join by invitation on Windows, macOS, Linux and Android. The host can be reached by public identity, with direct UDP path upgrades and encrypted relay fallback.
- Repair a saved network with no reachable endpoint and share a new invitation. Local-only and custom endpoint modes remain available.
- Add an Ubuntu x64 desktop package with Secret Service storage and a polkit prompt for the network helper.
- Display measured latency and test round-trip time and packet loss across direct and relayed paths.

## 0.2.2 — Android preview and VPN route coexistence

- Shipped a real Android app: in-process JNI engine, VpnService tun0, EncryptedSharedPreferences, no separate elevated helper.
- Verified two Android 15 ARM64 emulators: create/join, clipboard invitations, VPN consent/deny, direct and forced-relay TCP/UDP, direct-only isolation, notification disconnect, system VPN revoke, background traffic, and local forget.
- Permitted a more-specific private overlay /24 alongside Internet VPN capture routes such as `8.0.0.0/5` and `128.0.0.0/1`, while still rejecting private LAN/VPN overlaps.
- New networks can leave the subnet blank to choose a free private /24. Create and Join start connecting immediately; failures appear on the network page. Empty endpoint creation is disabled.
- Android combined APK is GPL-3.0-only. Desktop remains a separate Apache-2.0 UI plus GPL engine. This is not a signed Play Store or physical-device release.

## 0.2.0 — native networking preview

- Bundled a separate elevated networking engine with authenticated local IPC, real adapters, live peer state and supervised cleanup.
- Enforced private-subnet traffic, no implicit public assistance, no unrelated forwarding and direct-only application traffic.
- Passed real bidirectional TCP/UDP, forced relay, wrong credential, restart and direct-link-loss tests in isolated Linux stacks.
- Added explicit TCP application-port checks, stale-peer handling and a local host endpoint picker.
- Removed known vulnerability findings from the selected engine lock; preserved upstream licenses and added exact corresponding-source packaging.
- Native DMG/EXE package verification runs the embedded/installed helper. Physical device pairs, interactive permission acceptance and signed distribution remain unverified.


## 0.1.0 — draft engineering preview

- Added Rust domain model, versioned invitations, explicit preview consent, OS credential storage, bounded diagnostics, lifecycle and route validation.
- Added Tauri desktop create/import/invite/rename/forget/replacement/settings flows, preferences, help and honest unavailable connection state.
- Pinned EasyTier 2.6.4 and verified Apple Silicon, Intel Mac and Windows x64 artifacts.
- Exercised actual TCP/UDP core payload exchanges in an isolated local userspace lab.
- Added adverse-input tests, UI automation, design evidence, native CI configuration and release documentation.
- Published source and staged native DMG/EXE release assets, build metadata, checksums and license materials.
- Passed Windows credential and installer smoke checks and both native Mac builds.
- Passed Linux real-TUN bidirectional TCP/UDP, abrupt stop/restart and cleanup feasibility tests.
- System virtual networking, protected helper installation, strict connection policies and public beta remain incomplete.
