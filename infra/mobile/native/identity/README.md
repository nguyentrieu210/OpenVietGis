# Native identity links (opt-in candidate)

This Android bridge requires Android 12/API 31 or later and a verified HTTPS App Link. It is deliberately not installed by the standard debug build. The reviewed host must be the same origin as the API identity issuer and web consent page.

After the generated Flutter host's media-provider installer, run:
```sh
python3 infra/mobile/install-identity-links.py /absolute/repo /absolute/generated-host REVIEWED_DNS_HOST
```

The release operator must provision the actual Android application ID and signing certificate SHA-256 in the host's Digital Asset Links association at /.well-known/assetlinks.json. Never use example fingerprints or debug certificates for a production host. The application checks DomainVerificationManager for DOMAIN_STATE_VERIFIED, not merely user-selected link handling. No arbitrary self-host origin, HTTP, custom scheme or manual token paste is supported. The browser grant returns to /mobile/callback using a fragment; the Android Activity clears the received URI, keeps the callback in memory only and requires a pending attempt. Dart validates exact origin, state and one-time consumption. Cold starts intentionally discard the attempt.

The standard app remains locked until platform integration is qualified. iOS requires an actual team ID, bundle ID, associated-domains entitlement and matching AASA on the reviewed host; none is fabricated here. The Android bridge does not implement iOS, credential persistence, project selection, native login UI, or managed sync. No tokens or PKCE verifier should enter logs, analytics, preferences, or browser storage.
