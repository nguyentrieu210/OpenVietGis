"""QGIS event listeners. Notifications wake the dialog, which owns data refreshes."""

from __future__ import annotations

import contextlib
import time
import urllib.error
import urllib.request
from typing import Any

from qgis.PyQt.QtCore import QThread, pyqtSignal
from qgis.PyQt.QtWidgets import QWidget

from .client import (
    USER_AGENT,
    ApiError,
    OpenVietGisConfig,
    build_integration_events_url,
)
from .managed_client import (
    build_managed_events_url,
    iter_managed_events,
    managed_reconnect_delay,
)


class _EventStream(QThread):
    spatial_changed = pyqtSignal()
    status_changed = pyqtSignal(str)

    def __init__(self, config: OpenVietGisConfig, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self._config = config
        self._stop_requested = False
        self._active_response: Any = None

    def stop(self) -> None:
        self._stop_requested = True
        self._close_response()

    def _close_response(self) -> None:
        resp = self._active_response
        self._active_response = None
        if resp is not None:
            with contextlib.suppress(OSError, ValueError):
                resp.close()

    def _connect(self, url: str) -> Any:
        req = urllib.request.Request(
            url,
            headers={
                "Authorization": f"Bearer {self._config.bearer_token}",
                "Accept": "text/event-stream",
                "Cache-Control": "no-cache",
                "User-Agent": USER_AGENT,
            },
            method="GET",
        )
        self._active_response = urllib.request.urlopen(req, timeout=65.0)
        return self._active_response

    def _wait_to_retry(self, seconds: float) -> None:
        for _ in range(int(seconds * 10)):
            if self._stop_requested:
                break
            time.sleep(0.1)


class _RealtimeEventWorker(_EventStream):
    """Background SSE listener receiving PostgreSQL NOTIFY spatial_change events."""

    def run(self) -> None:
        url = build_integration_events_url(self._config)
        while not self._stop_requested:
            try:
                resp = self._connect(url)
                self.status_changed.emit("🟢 Realtime: Đã kết nối (chờ thay đổi từ Web/nhóm)")
                current_event = ""
                while not self._stop_requested:
                    raw_line = resp.readline()
                    if not raw_line:
                        break
                    line = raw_line.decode("utf-8", errors="ignore").strip()
                    if line.startswith("event:"):
                        current_event = line.split(":", 1)[1].strip()
                    elif line.startswith("data:") and current_event == "spatial_change":
                        self.spatial_changed.emit()
                        current_event = ""
                    elif not line:
                        current_event = ""
            except urllib.error.HTTPError as exc:
                if exc.code in (401, 403):
                    self.status_changed.emit("🔴 Realtime: Hết phiên hoặc không đủ quyền.")
                    break
                self.status_changed.emit("🟡 Realtime: Đang kết nối lại...")
            except (urllib.error.URLError, OSError, TimeoutError):
                if not self._stop_requested:
                    self.status_changed.emit("🟡 Realtime: Mất kết nối, đang thử lại...")
            finally:
                self._close_response()
            if not self._stop_requested:
                self._wait_to_retry(3.0)


class _ManagedRealtimeWorker(_EventStream):
    """R029 SSE listener: delta wakeups, session revocation, and AI desktop commands."""

    session_revoked = pyqtSignal()
    desktop_command = pyqtSignal()

    def __init__(
        self,
        config: OpenVietGisConfig,
        session_id: str,
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(config, parent)
        self._session_id = session_id

    def run(self) -> None:
        url = build_managed_events_url(self._config, self._session_id)
        failures = 0
        while not self._stop_requested:
            try:
                resp = self._connect(url)
                self.status_changed.emit("🟢 Đã kết nối · Đang nhận cập nhật từ Web")
                # Catch changes missed while disconnected; polling remains a fallback.
                self.spatial_changed.emit()
                self.desktop_command.emit()
                connected_at = time.monotonic()
                for event in iter_managed_events(resp, lambda: self._stop_requested):
                    if self._stop_requested:
                        return
                    failures = 0
                    if event == "spatial_change":
                        self.spatial_changed.emit()
                    elif event == "session_revoked":
                        self.session_revoked.emit()
                        return
                    elif event == "desktop_command":
                        self.desktop_command.emit()
                if time.monotonic() - connected_at >= 30:
                    failures = 0
            except urllib.error.HTTPError as exc:
                if exc.code in (401, 403, 410):
                    self.session_revoked.emit()
                    break
                self.status_changed.emit("🟡 Đang kết nối lại...")
            except (urllib.error.URLError, OSError, TimeoutError, ApiError, ValueError):
                if not self._stop_requested:
                    self.status_changed.emit("🟡 Mất kết nối · Đang thử lại...")
            finally:
                self._close_response()
            if not self._stop_requested:
                failures += 1
                self._wait_to_retry(managed_reconnect_delay(failures))
