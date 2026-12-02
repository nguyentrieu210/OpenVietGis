# Native identity links (opt-in candidate)

This Android bridge requires Android 12/API 31 or later and a verified HTTPS App Link. It is deliberately not installed by the standard debug build. The reviewed host must be the same origin as the API identity issuer and web consent page.

Run the installer commands from the repository root, which pins Rust 1.89.0. The standalone mobile build tool requires Rust 1.88 or newer. The platform package build and its Android and iOS workflows use Rust 1.100.1.

After the generated Flutter host's media-provider installer, run:
```sh
cargo run --quiet --locked --manifest-path infra/mobile/build-tools/Cargo.toml -- android-identity-links /absolute/generated-host REVIEWED_DNS_HOST
```

The release operator must provision the actual Android application ID and signing certificate SHA-256 in the host's Digital Asset Links association at /.well-known/assetlinks.json. Never use example fingerprints or debug certificates for a production host. The application checks DomainVerificationManager for DOMAIN_STATE_VERIFIED, not merely user-selected link handling. No arbitrary self-host origin, HTTP, custom scheme or manual token paste is supported. The browser grant returns to /mobile/callback using a fragment; the Android Activity clears the received URI, keeps the callback in memory only and requires a pending attempt. Dart validates exact origin, state and one-time consumption. Cold starts intentionally discard the attempt.

The standard app remains locked until platform integration is qualified. iOS requires an actual team ID, bundle ID, associated-domains entitlement and matching AASA on the reviewed host; none is fabricated here. The Android bridge does not implement iOS, credential persistence, project selection, native login UI, or managed sync. No tokens or PKCE verifier should enter logs, analytics, preferences, or browser storage.

## iOS candidate

The iOS adapter accepts an OS-delivered browsing-web NSUserActivity while a single authorization attempt is pending. It does not use custom URL schemes or clipboard input. iOS has no public API comparable to Android's verified-domain status; the bridge reports a configured origin separately and never reports a verified origin. Dart's iOS candidate switch defaults to false.

For a reviewed legacy AppDelegate host, after installing the media provider, configure the Runner target's real associated-domains entitlement and signing profile, and publish matching AASA for the actual team/bundle identifier and /mobile/callback path. Then run:

```sh
cargo run --quiet --locked --manifest-path infra/mobile/build-tools/Cargo.toml -- ios-identity-links /absolute/generated-host REVIEWED_DNS_HOST /absolute/generated-host/ios/Runner/Runner.entitlements
```

The installer refuses unconfigured signing entitlements or scene-based templates. Xcode signing, the AASA association, OS delivery of a fragment callback, and background/foreground behavior must be verified on a real iOS device. The opt-in installer is not part of the default build, and no authentication UI or persisted token store is enabled.


## Explicit session restore candidate

The Flutter build flag `OVG_MOBILE_IDENTITY_RESTORE_CANDIDATE=true` is separate from `OVG_MOBILE_IDENTITY_CANDIDATE`. Both default to false. Enable only with the reviewed OS vault and verified app-link host. The user must opt in. SharedPreferences contains the non-secret scope descriptor (origin, account, organization, project, session and device UUIDs); the refresh credential is stored only in the platform vault. A restore consumes that credential once, rotates it online, verifies the exact session and persists only the replacement. Uncertain rotation requires new sign-in. No automatic request replay.

Leaving the Cloud screen closes the native cache and the in-memory identity; explicit sign-out removes local restore data and attempts server revocation. Forgetting an inactive saved descriptor removes local restore data only. A new process cannot reconstruct the previous offline lease clock: it must obtain a fresh signed package for the same project, device and session. No cross-session cache migration is authorized. Retained outbox operations remain subject to current permission, revision and receipt checks. This remains a candidate until platform build and real-device lifecycle testing have passed.
