# OpenVietGIS Frontend Lab

Local-only, clean-slate React / Vite / MapLibre experiment for a future shared Web + Desktop frontend. It does not replace apps/web-next or the packaged Studio.

## Run

From the repository root:

```sh
pnpm --filter @openvietgis/frontend-lab dev
```

Open http://localhost:8080. Vite uses strict port 8080 and binds only to loopback. The API proxy targets a separate local backend at 127.0.0.1:8000, which is not started by this lab. No production session, data, or remote map service is used by the starter.

The entry is src/App.tsx. Components and styles may be redesigned without altering the existing frontend. Desktop Tauri packaging and API integration are deliberately not yet wired.
