"""Thin binding for host-specific QGIS builds. No network or file data in the ABI."""
from __future__ import annotations

import ctypes
import sys
from pathlib import Path

from .client import ApiError


def _load():
    name = {
        "win32": "ovg_qgis_snapshots.dll",
        "darwin": "libovg_qgis_snapshots.dylib",
        "linux": "libovg_qgis_snapshots.so",
    }.get(sys.platform)
    if not name:
        return None
    path = Path(__file__).resolve().with_name(name)
    if path.is_symlink():
        raise ImportError("Refusing a linked QGIS snapshot library")
    if not path.exists():
        return None  # Portable package, including source installs.
    kernel = ctypes.CDLL(str(path)).ovg_snapshot_v1
    kernel.argtypes = [ctypes.POINTER(ctypes.c_ubyte), ctypes.c_size_t, ctypes.c_ubyte, ctypes.c_size_t]
    kernel.restype = ctypes.c_int
    return kernel


_kernel = _load()
AVAILABLE = _kernel is not None


def _run(rows: bytearray, mode: int, limit: int = 0) -> None:
    if not rows:
        return
    buffer = (ctypes.c_ubyte * len(rows)).from_buffer(rows)
    status = _kernel(buffer, len(rows), mode, limit)
    if status == -2:
        raise ApiError("Có đối tượng bị xóa; cần xác nhận trước khi lưu lên Web.")
    if status == -3:
        raise ApiError("Một lần lưu vượt quá 1000 thay đổi; hãy chia nhỏ thao tác.")
    if status != 0:
        raise ApiError("Không thể đối chiếu các bản dữ liệu QGIS.")


def merge(baseline, local, remote):
    missing = object()
    ids = sorted(baseline.keys() | local.keys() | remote.keys())
    flags = bytearray()
    for oid in ids:
        old = baseline.get(oid, missing)
        left = local.get(oid, missing)
        right = remote.get(oid, missing)
        flags.append((left == right) | ((right == old) << 1) | ((left == old) << 2))
    _run(flags, 0)
    merged, conflicts = {}, []
    for oid, decision in zip(ids, flags, strict=True):
        if decision == 3:
            conflicts.append(oid)
        else:
            source = local if decision == 1 else remote
            if oid in source:
                merged[oid] = source[oid]
    return merged, conflicts


def diff(baseline, current, allow_deletes, limit):
    removed = sorted(baseline.keys() - current.keys())
    ids = sorted(current)
    flags = bytearray([1]) * len(removed)
    for oid in ids:
        flags.append(2 if oid not in baseline else 3 | ((current[oid] == baseline[oid]) << 2))
    _run(flags, 2 if allow_deletes else 1, limit)
    changes = [{"op_type": "delete", "feature_id": oid} for oid in removed]
    for oid, decision in zip(ids, memoryview(flags)[len(removed):], strict=True):
        if decision:
            kind = "create" if decision == 2 else "update"
            changes.append({"op_type": kind, "feature_id": oid, **current[oid]})
    return changes
