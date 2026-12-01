# QuickLAN

QuickLAN creates a private virtual network for friends. Create a network, send an invitation privately, and use your friend's virtual IP in a game or application that supports direct IP connections.

[Download installers and release notes](https://github.com/BenjaminD2023/QuickLAN/releases) · [Feature status](docs/FEATURES.md) · [Test evidence](docs/TEST_MATRIX.md)

## Connect with friends in 0.3

1. Install the same 0.3 release on both devices. Choose the Windows x64 EXE, the DMG matching your Mac's processor, the Ubuntu x64 DEB, or the 64-bit Android APK.
2. On the device that will host, choose **Create network** and **Over the internet**. Enter a name, review the n0 public-service permission, and create the network. Approve your operating system's networking prompt. Keep QuickLAN connected on this device.
3. Select **Invite** and send the invitation privately. On the other device, open **Join network**, paste the invitation, review it and choose **Join and connect**. This mode handles discovery and encrypted relay fallback automatically.
4. When the host appears in **Devices**, copy its virtual IP into the game's direct-connect screen. Start the host application on that address and allow its port through the host firewall if required. A peer's path and measured latency appear in its details when available.

**Upgrading an existing network.** If you see “Connection unavailable” with “Manual endpoints,” open the network on the device you want to host it, select **Set up connection**, choose **Over the internet**, review the permission, then **Save and connect**. Share a fresh invitation. Friends on 0.3 can import it to update their saved network.

**On the same router.** Choose **On the same Wi-Fi or LAN** on the host and select its Wi-Fi or Ethernet address. Local-only mode works without the n0 service. Advanced users can specify an operator-approved endpoint in **Custom connection**. [Troubleshooting](docs/TROUBLESHOOTING.md) · [Custom node setup](docs/NODE_SETUP.md)

## Internet connections and latency

The hosting device keeps a private endpoint key in its OS credential store. Its public endpoint ID travels in the invitation along with the separate group membership credential. QuickLAN uses iroh to reach the host, then authenticates group membership with EasyTier. It can establish a direct UDP path or carry encrypted traffic through a public n0 relay. The hosting device can forward packets between members of its group. It must stay connected while friends rely on it.

The n0 service can observe endpoint IDs, internet addresses, timing and traffic volume. Its public infrastructure is rate-limited. Distance, Wi-Fi quality, congestion, routing and relay location affect round-trip time. Check the measured latency to the device hosting your game. A stable sub-50 or sub-100 ms connection depends on both devices' networks. [n0 service terms and limits](https://www.iroh.computer/services/hosting)

QuickLAN uses Tauri, React and Rust with a separately packaged, modified EasyTier 2.6.4 engine on desktop. Android links the engine in-process through JNI. Users need no account or subscription. QuickLAN is independent of EasyTier.

## Develop and package

Verified toolchain: Rust 1.96.0, Node 22.22.3, Python 3.9+, protobuf compiler and native [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). Builds are tested on macOS 15 ARM64/Intel and Windows Server 2022 x64 CI. macOS 13+ and Windows 11 x64 are candidate end-user baselines, not verified minimum-version claims.

```sh
python3 scripts/prepare-engine.py
cargo build --manifest-path engine/Cargo.toml --release --locked
python3 scripts/stage-engine.py
npm ci
npm run desktop:dev
```

To package on a native Mac use `npm run tauri -- build --bundles app,dmg -- --locked`; on Windows use `npm run tauri -- build --bundles nsis -- --locked`, and on Ubuntu use `npm run tauri -- build --bundles deb -- --locked`. Output: `src-tauri/target/release/bundle/`. macOS helper and app are ad-hoc signed for integrity only; Windows app/installer are unsigned. No Developer ID, Authenticode or notarization credentials are configured.

Android APK (JDK 17, Android SDK 35, NDK 27.2.12479018, Rust Android targets):

```sh
rustup target add aarch64-linux-android x86_64-linux-android
npm ci
npm run android:build
adb install -r artifacts/android/QuickLAN-0.3.0-android-debug.apk
```

```sh
npm run check
cargo fmt --all --check
cargo clippy --workspace --all-features --all-targets --locked -- -D warnings
cargo clippy --manifest-path src-tauri/Cargo.toml --locked -- -D warnings
npx playwright install chromium --only-shell
npm run test:e2e
```

`npm run dev` is a browser interface with no native storage/networking. Playwright uses an explicitly labeled test adapter; it does not prove VPN connectivity. Native and isolated networking acceptance procedures are in [TEST_MATRIX.md](docs/TEST_MATRIX.md) and `.github/workflows/networking.yml`.

## Trust and scope

An invitation is a bearer credential. Anyone possessing it may join. Names, peer IDs and addresses are not verified personal identities. Forget is local; replacement credentials create a new network and do not revoke communication on the old one. Trusted peers may reach services allowed by your firewall. This is not an anonymity tool.

One active network per device. No automatic connection, background tray networking, telemetry, automatic updates, DNS/default-route changes, internet exit node, subnet proxy or LAN broadcast bridging. On desktop, closing the window or choosing Quit disconnects. On Android, leaving the app keeps the VPN under a notification until Disconnect, Quit, the notification action, or Android VPN settings. Internet hosts keep the first address in the group's /24 across reconnects. A guest's virtual address may change on reconnect. Rebind applications that use the old address. Relay use requires explicit configuration and consent. No unlimited bandwidth, universal LAN discovery or unmeasured performance claim is made.

[Architecture](docs/ARCHITECTURE.md) · [Native helper](docs/NATIVE_ENGINE.md) · [Threat model](docs/THREAT_MODEL.md) · [Security review](docs/SECURITY_REVIEW.md) · [Release procedure](docs/RELEASING.md)

## License

Original desktop/domain/IPC/runtime code: Apache-2.0. The separate `quicklan-engine` program: GPL-3.0-only with an explicit Wintun linking permission. The combined Android APK: GPL-3.0-only. Modified EasyTier retains LGPL-3.0. Wintun's official binary has its own redistribution license and is not included in Android. See [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES), `licenses/`, and the corresponding-source archive supplied with each networking binary release. No independent security audit is claimed.
