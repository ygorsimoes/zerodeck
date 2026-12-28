"""Decky-compatible JSON settings persistence.

Multiple ``SettingsManager`` instances and processes that share a settings path
coordinate through a per-path in-process lock plus an exclusive POSIX file lock
on a sidecar ``.<name>.json.lock`` latch file. ``commit()`` performs a
delta-based read-modify-write: only keys changed or deleted since this
instance's last synced snapshot are applied to the freshly read disk state, so
concurrent writers do not lose each other's updates and deletions stay deleted.

Corrupt settings files are never discarded silently. ``read()`` still logs the
error and returns defaults, but the next write atomically preserves the
original corrupt bytes in ``<path>.corrupt-<timestamp>.bak`` before replacing
the file.
"""

from __future__ import annotations

import fcntl
import json
import logging
import os
import threading
import time
import uuid
from collections.abc import Generator
from contextlib import contextmanager, suppress
from copy import deepcopy
from pathlib import Path
from typing import Any, cast

_LOG = logging.getLogger("zerodeck.settings")

_PATH_LOCKS: dict[str, Any] = {}
_PATH_LOCKS_GUARD = threading.Lock()


def _in_process_lock(path: Path) -> Any:
    """Returns the process-wide lock shared by every manager for this path."""
    key = os.path.realpath(path)
    with _PATH_LOCKS_GUARD:
        lock = _PATH_LOCKS.get(key)
        if lock is None:
            lock = threading.Lock()
            _PATH_LOCKS[key] = lock
        return lock


def _lock_path(path: Path) -> Path:
    resolved = Path(os.path.realpath(path))
    return resolved.with_name(f".{resolved.name}.lock")


def _values_equal(left: Any, right: Any) -> bool:
    """Recursive type-aware JSON value equality (``bool`` is distinct from ``int``/``float``)."""
    if type(left) is not type(right):
        return False
    if isinstance(left, dict):
        if not isinstance(right, dict):
            return False
        left_dict = cast(dict[Any, Any], left)
        right_dict = cast(dict[Any, Any], right)
        if left_dict.keys() != right_dict.keys():
            return False
        return all(_values_equal(left_dict[key], right_dict[key]) for key in left_dict)
    if isinstance(left, list):
        if not isinstance(right, list):
            return False
        left_list = cast(list[Any], left)
        right_list = cast(list[Any], right)
        if len(left_list) != len(right_list):
            return False
        return all(
            _values_equal(left_list[index], right_list[index]) for index in range(len(left_list))
        )
    return bool(left == right)


@contextmanager
def _file_lock(path: Path) -> Generator[None, None, None]:
    """Holds a blocking exclusive OS file lock on the sidecar latch file."""
    fd = os.open(_lock_path(path), os.O_CREAT | os.O_RDWR, 0o600)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX)
        yield
    finally:
        with suppress(OSError):
            fcntl.flock(fd, fcntl.LOCK_UN)
        os.close(fd)


class SettingsManager:
    """Clean-room JSON settings manager compatible with Decky's `settings.SettingsManager`."""

    def __init__(
        self,
        name: str,
        settings_directory: str | Path | None = None,
        default_settings: dict[str, Any] | None = None,
    ) -> None:
        base_dir = (
            Path(settings_directory)
            if settings_directory is not None
            else Path(os.getenv("DECKY_PLUGIN_SETTINGS_DIR", "."))
        )
        self.name = name
        self.settings_directory = base_dir
        self.path = base_dir / f"{name}.json"
        self._defaults: dict[str, Any] = dict(default_settings) if default_settings else {}
        self.settings: dict[str, Any] = {}
        self._baseline: dict[str, Any] = {}
        self.read()

    def read(self) -> dict[str, Any]:
        """Reads settings from disk, preserving corrupt files without overwriting them."""
        with _in_process_lock(self.path):
            if not self.path.exists():
                self.settings = dict(self._defaults)
                self._baseline = deepcopy(self.settings)
                return self.settings

            try:
                raw = self.path.read_text(encoding="utf-8")
                parsed: Any = json.loads(raw)
            except (OSError, ValueError) as exc:
                _LOG.error("failed to read settings file %s: %s", self.path, exc)
                self.settings = dict(self._defaults)
                self._baseline = deepcopy(self.settings)
                return self.settings

            if not isinstance(parsed, dict):
                _LOG.error("settings file %s must contain a JSON object", self.path)
                self.settings = dict(self._defaults)
                self._baseline = deepcopy(self.settings)
                return self.settings

            merged = dict(self._defaults)
            merged.update(cast(dict[str, Any], parsed))
            self.settings = merged
            self._baseline = deepcopy(self.settings)
            return self.settings

    def commit(self) -> None:
        """Merges local deltas into the current disk state and writes it atomically."""
        with _in_process_lock(self.path):
            self.settings_directory.mkdir(parents=True, exist_ok=True)
            with _file_lock(self.path):
                self._commit_locked()

    def _commit_locked(self) -> None:
        disk_state, corrupt_bytes = self._read_for_merge()
        current = self.settings
        baseline = self._baseline

        removed = [key for key in baseline if key not in current]
        changed = {
            key: value
            for key, value in current.items()
            if key not in baseline or not _values_equal(baseline[key], value)
        }

        merged = disk_state
        for key in removed:
            merged.pop(key, None)
        for key, value in changed.items():
            merged[key] = deepcopy(value)

        payload = (json.dumps(merged, indent=2, ensure_ascii=False) + "\n").encode("utf-8")
        if corrupt_bytes is not None:
            self._backup_corrupt(corrupt_bytes)
        _write_atomic_bytes(self.path, payload)

        # Only advance the synced snapshot after the atomic replace succeeds, so a failed
        # write keeps this delta pending for the next commit and never invents disk state.
        # Update `self.settings` in place so callers holding a cached dict reference keep writing
        # through the same object after commit; `_baseline` stays a detached synced snapshot.
        self.settings.clear()
        self.settings.update(deepcopy(merged))
        self._baseline = deepcopy(merged)

    def _read_for_merge(self) -> tuple[dict[str, Any], bytes | None]:
        try:
            raw = self.path.read_bytes()
        except FileNotFoundError:
            return dict(self._defaults), None

        try:
            parsed: Any = json.loads(raw.decode("utf-8"))
        except (UnicodeDecodeError, ValueError):
            return dict(self._defaults), raw
        if not isinstance(parsed, dict):
            return dict(self._defaults), raw

        merged = dict(self._defaults)
        merged.update(cast(dict[str, Any], parsed))
        return merged, None

    def _backup_corrupt(self, raw: bytes) -> None:
        prefix = f"{self.path.name}.corrupt-"
        for existing in self.path.parent.iterdir():
            if not (existing.name.startswith(prefix) and existing.name.endswith(".bak")):
                continue
            try:
                if existing.read_bytes() == raw:
                    return
            except OSError:
                continue
        stamp = time.time_ns()
        backup_path = Path(f"{self.path}.corrupt-{stamp}.bak")
        while backup_path.exists():
            stamp += 1
            backup_path = Path(f"{self.path}.corrupt-{stamp}.bak")
        _write_atomic_bytes(backup_path, raw)

    def getSetting(self, key: str, default: Any = None) -> Any:
        """Returns this manager's cached in-memory value for `key`, or `default` when absent (does
        not reload from disk)."""
        with _in_process_lock(self.path):
            return self.settings.get(key, default)

    def setSetting(self, key: str, value: Any) -> None:
        """Sets `key` and durably commits the delta under the per-path file lock."""
        with _in_process_lock(self.path):
            self.settings_directory.mkdir(parents=True, exist_ok=True)
            with _file_lock(self.path):
                self.settings[key] = value
                self._commit_locked()


def _write_atomic_bytes(target: Path, payload: bytes) -> None:
    """Writes bytes via sibling temp file, fsync, replace, and best-effort directory fsync."""
    tmp_path = target.parent / f".{target.name}.tmp.{uuid.uuid4().hex}"
    try:
        with open(tmp_path, "wb") as handle:
            handle.write(payload)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(tmp_path, target)
        _fsync_directory(target.parent)
    except BaseException:
        with suppress(OSError):
            tmp_path.unlink(missing_ok=True)
        raise


def _fsync_directory(directory: Path) -> None:
    """Flushes a directory entry change (the rename above) to disk, where the platform allows it."""
    try:
        dir_fd = os.open(directory, os.O_RDONLY)
    except OSError:
        return
    try:
        with suppress(OSError):
            os.fsync(dir_fd)
    finally:
        os.close(dir_fd)
