from __future__ import annotations

import fcntl
import json
import multiprocessing
import os
import tempfile
import threading
import unittest
from pathlib import Path
from typing import Any, cast
from unittest.mock import patch

from zerodeck_py_host.settings import SettingsManager

_LOCK_SUFFIX = ".lock"


def _lock_path(settings_directory: Path, name: str = "settings") -> Path:
    return settings_directory / f".{name}.json{_LOCK_SUFFIX}"


def _write_keys_after_barrier(
    settings_directory: str,
    name: str,
    keys: list[str],
    ready: Any,
    go: Any,
) -> None:
    manager = SettingsManager(name, settings_directory=settings_directory)
    ready.set()
    go.wait(10)
    for key in keys:
        manager.setSetting(key, key)


def _write_key_after_ready(
    settings_directory: str,
    name: str,
    key: str,
    ready: Any,
) -> None:
    manager = SettingsManager(name, settings_directory=settings_directory)
    ready.set()
    manager.setSetting(key, key)


class SettingsConcurrencyTests(unittest.TestCase):
    def test_two_instances_merge_distinct_keys(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            settings_dir = Path(tmp)
            path = settings_dir / "settings.json"
            path.write_text(json.dumps({"seed": 1}), encoding="utf-8")

            first = SettingsManager("settings", settings_directory=settings_dir)
            second = SettingsManager("settings", settings_directory=settings_dir)

            first.setSetting("volume", 42)
            second.setSetting("theme", "dark")

            self.assertEqual(
                json.loads(path.read_text(encoding="utf-8")),
                {"seed": 1, "volume": 42, "theme": "dark"},
            )
            self.assertEqual(first.settings, {"seed": 1, "volume": 42})
            self.assertEqual(second.settings, {"seed": 1, "volume": 42, "theme": "dark"})

    def test_direct_settings_dict_mutation_merges_across_instances(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            settings_dir = Path(tmp)
            path = settings_dir / "settings.json"
            path.write_text(json.dumps({"seed": 1}), encoding="utf-8")

            first = SettingsManager("settings", settings_directory=settings_dir)
            second = SettingsManager("settings", settings_directory=settings_dir)

            first.settings["volume"] = 42
            first.commit()
            second.settings["theme"] = "dark"
            second.commit()

            self.assertEqual(
                json.loads(path.read_text(encoding="utf-8")),
                {"seed": 1, "volume": 42, "theme": "dark"},
            )

    def test_key_deletion_is_not_resurrected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            settings_dir = Path(tmp)
            path = settings_dir / "settings.json"
            path.write_text(json.dumps({"keep": 1, "drop": 2}), encoding="utf-8")

            deleter = SettingsManager("settings", settings_directory=settings_dir)
            writer = SettingsManager("settings", settings_directory=settings_dir)

            del deleter.settings["drop"]
            deleter.commit()
            writer.setSetting("theme", "dark")

            self.assertEqual(
                json.loads(path.read_text(encoding="utf-8")),
                {"keep": 1, "theme": "dark"},
            )

    def test_threads_two_instances_no_lost_updates(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            settings_dir = Path(tmp)
            path = settings_dir / "settings.json"
            instances = [
                SettingsManager("settings", settings_directory=settings_dir),
                SettingsManager("settings", settings_directory=settings_dir),
            ]
            count = 32
            start = threading.Barrier(count)

            def worker(index: int) -> None:
                start.wait(timeout=10)
                instances[index % 2].setSetting(f"key{index}", index)

            threads = [threading.Thread(target=worker, args=(i,)) for i in range(count)]
            for thread in threads:
                thread.start()
            for thread in threads:
                thread.join(timeout=10)

            on_disk = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(on_disk, {f"key{i}": i for i in range(count)})

    def test_processes_share_lock(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            settings_dir = Path(tmp)
            path = settings_dir / "settings.json"
            context = multiprocessing.get_context("spawn")
            first_ready = context.Event()
            second_ready = context.Event()
            go = context.Event()

            first_keys = [f"a{i}" for i in range(5)]
            second_keys = [f"b{i}" for i in range(5)]
            first_proc = context.Process(
                target=_write_keys_after_barrier,
                args=(str(settings_dir), "settings", first_keys, first_ready, go),
            )
            second_proc = context.Process(
                target=_write_keys_after_barrier,
                args=(str(settings_dir), "settings", second_keys, second_ready, go),
            )
            first_proc.start()
            second_proc.start()
            try:
                self.assertTrue(first_ready.wait(10))
                self.assertTrue(second_ready.wait(10))
                go.set()
                first_proc.join(20)
                second_proc.join(20)
                self.assertEqual(first_proc.exitcode, 0)
                self.assertEqual(second_proc.exitcode, 0)

                on_disk = json.loads(path.read_text(encoding="utf-8"))
                expected = {key: key for key in first_keys + second_keys}
                self.assertEqual(on_disk, expected)
                self.assertTrue(_lock_path(settings_dir).exists())
            finally:
                for proc in (first_proc, second_proc):
                    if proc.is_alive():
                        proc.kill()
                    proc.join(5)

    def test_process_write_blocks_on_file_lock(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            settings_dir = Path(tmp)
            path = settings_dir / "settings.json"
            lock_path = _lock_path(settings_dir)
            context = multiprocessing.get_context("spawn")
            ready = context.Event()
            proc = context.Process(
                target=_write_key_after_ready,
                args=(str(settings_dir), "settings", "blocked", ready),
            )
            lock_fd = os.open(lock_path, os.O_CREAT | os.O_RDWR, 0o600)
            try:
                fcntl.flock(lock_fd, fcntl.LOCK_EX)
                proc.start()
                self.assertTrue(ready.wait(10))
                proc.join(1.0)
                self.assertTrue(proc.is_alive(), "writer did not block on the file lock")
                self.assertFalse(path.exists())
            finally:
                fcntl.flock(lock_fd, fcntl.LOCK_UN)
                os.close(lock_fd)
            try:
                proc.join(20)
                self.assertEqual(proc.exitcode, 0)
            finally:
                if proc.is_alive():
                    proc.kill()
                proc.join(5)
            self.assertEqual(
                json.loads(path.read_text(encoding="utf-8")),
                {"blocked": "blocked"},
            )


class SettingsCorruptionTests(unittest.TestCase):
    def test_corrupt_file_backed_up_before_write(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            settings_dir = Path(tmp)
            path = settings_dir / "settings.json"
            original = b"{broken json"
            path.write_bytes(original)

            manager = SettingsManager("settings", settings_directory=settings_dir)
            self.assertEqual(manager.settings, {})
            self.assertEqual(path.read_bytes(), original)

            manager.commit()

            backups = list(settings_dir.glob("settings.json.corrupt-*.bak"))
            self.assertEqual(len(backups), 1)
            self.assertEqual(backups[0].read_bytes(), original)
            fresh = SettingsManager("settings", settings_directory=settings_dir)
            self.assertEqual(fresh.settings, {})

    def test_corrupt_file_backed_up_before_set_setting(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            settings_dir = Path(tmp)
            path = settings_dir / "settings.json"
            original = b'["not", "an", "object"]'
            path.write_bytes(original)

            manager = SettingsManager("settings", settings_directory=settings_dir)
            self.assertEqual(manager.settings, {})
            manager.setSetting("written", 1)

            backups = list(settings_dir.glob("settings.json.corrupt-*.bak"))
            self.assertEqual(len(backups), 1)
            self.assertEqual(backups[0].read_bytes(), original)
            self.assertEqual(json.loads(path.read_text(encoding="utf-8")), {"written": 1})

    def test_corrupt_backup_failure_leaves_original_file_intact(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            settings_dir = Path(tmp)
            path = settings_dir / "settings.json"
            original = b"{broken json"
            path.write_bytes(original)
            manager = SettingsManager("settings", settings_directory=settings_dir)

            with (
                patch("os.replace", side_effect=OSError("replace failed")),
                self.assertRaises(OSError),
            ):
                manager.setSetting("written", 1)

            self.assertEqual(path.read_bytes(), original)
            self.assertEqual(list(settings_dir.glob("*.bak")), [])
            self.assertEqual(list(settings_dir.glob("*.tmp.*")), [])

            manager.commit()
            self.assertEqual(json.loads(path.read_text(encoding="utf-8")), {"written": 1})
            backups = list(settings_dir.glob("settings.json.corrupt-*.bak"))
            self.assertEqual(len(backups), 1)
            self.assertEqual(backups[0].read_bytes(), original)


class SettingsIoErrorTests(unittest.TestCase):
    def test_io_error_leaves_previous_file_and_recovers(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            settings_dir = Path(tmp)
            path = settings_dir / "settings.json"
            manager = SettingsManager("settings", settings_directory=settings_dir)
            manager.setSetting("a", 1)
            previous = path.read_bytes()

            with patch("os.replace", side_effect=OSError("disk full")), self.assertRaises(OSError):
                manager.setSetting("b", 2)

            self.assertEqual(path.read_bytes(), previous)
            self.assertEqual(list(settings_dir.glob("*.tmp.*")), [])

            with patch("os.fsync", side_effect=OSError("fsync failed")), self.assertRaises(OSError):
                manager.setSetting("c", 3)

            self.assertEqual(path.read_bytes(), previous)
            self.assertEqual(list(settings_dir.glob("*.tmp.*")), [])

            manager.commit()
            self.assertEqual(
                json.loads(path.read_text(encoding="utf-8")),
                {"a": 1, "b": 2, "c": 3},
            )

            manager.setSetting("d", 4)
            self.assertEqual(
                json.loads(path.read_text(encoding="utf-8")),
                {"a": 1, "b": 2, "c": 3, "d": 4},
            )


class SettingsDeltaTests(unittest.TestCase):
    def test_cached_settings_dict_reference_survives_commit(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            settings_dir = Path(tmp)
            path = settings_dir / "settings.json"
            manager = SettingsManager("settings", settings_directory=settings_dir)
            cached = manager.settings
            self.assertIs(cached, manager.settings)

            cached["a"] = 1
            manager.commit()
            cached["b"] = 2
            manager.commit()

            self.assertIs(cached, manager.settings)
            self.assertEqual(cached, {"a": 1, "b": 2})
            self.assertEqual(json.loads(path.read_text(encoding="utf-8")), {"a": 1, "b": 2})

    def test_bool_int_delta_is_written_nested_and_top_level(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            settings_dir = Path(tmp)
            path = settings_dir / "settings.json"
            manager = SettingsManager("settings", settings_directory=settings_dir)

            manager.setSetting("flag", 0)
            manager.setSetting("flag", False)
            on_disk = json.loads(path.read_text(encoding="utf-8"))
            self.assertIs(on_disk["flag"], False)

            manager.setSetting("nested", {"count": 1, "items": [0, True]})
            manager.setSetting("nested", {"count": True, "items": [False, 1]})
            on_disk = json.loads(path.read_text(encoding="utf-8"))
            self.assertIs(on_disk["nested"]["count"], True)
            self.assertIs(cast(type[Any], type(on_disk["nested"]["count"])), bool)
            self.assertIs(on_disk["nested"]["items"][0], False)
            self.assertIs(cast(type[Any], type(on_disk["nested"]["items"][0])), bool)
            self.assertIs(cast(type[Any], type(on_disk["nested"]["items"][1])), int)


class SettingsSymlinkAliasTests(unittest.TestCase):
    def test_symlink_alias_shares_canonical_lock_file(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            real_dir = root / "real"
            alias_dir = root / "alias"
            real_dir.mkdir()
            alias_dir.mkdir()
            real_path = real_dir / "settings.json"
            real_path.write_text(json.dumps({"seed": 1}), encoding="utf-8")
            alias_path = alias_dir / "alias.json"
            alias_path.symlink_to(real_path)

            lock_path = real_dir / ".settings.json.lock"
            context = multiprocessing.get_context("spawn")
            ready = context.Event()
            proc = context.Process(
                target=_write_key_after_ready,
                args=(str(alias_dir), "alias", "from_alias", ready),
            )
            lock_fd = os.open(lock_path, os.O_CREAT | os.O_RDWR, 0o600)
            try:
                fcntl.flock(lock_fd, fcntl.LOCK_EX)
                proc.start()
                self.assertTrue(ready.wait(10))
                proc.join(1.0)
                self.assertTrue(
                    proc.is_alive(),
                    "alias manager did not block on the canonical file lock",
                )
                self.assertEqual(json.loads(real_path.read_text(encoding="utf-8")), {"seed": 1})
            finally:
                fcntl.flock(lock_fd, fcntl.LOCK_UN)
                os.close(lock_fd)
            try:
                proc.join(20)
                self.assertEqual(proc.exitcode, 0)
            finally:
                if proc.is_alive():
                    proc.kill()
                proc.join(5)

            self.assertFalse((alias_dir / ".alias.json.lock").exists())
            self.assertEqual(
                json.loads(alias_path.read_text(encoding="utf-8")),
                {"seed": 1, "from_alias": "from_alias"},
            )


class SettingsCorruptBackupDedupeTests(unittest.TestCase):
    def test_retry_after_failed_write_reuses_identical_corrupt_backup(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            settings_dir = Path(tmp)
            path = settings_dir / "settings.json"
            original = b"{broken json"
            path.write_bytes(original)
            manager = SettingsManager("settings", settings_directory=settings_dir)
            real_replace = os.replace

            def fail_main_replace(
                src: str | os.PathLike[str], dst: str | os.PathLike[str]
            ) -> None:
                if Path(str(dst)) == path:
                    raise OSError("disk full")
                real_replace(src, dst)

            with (
                patch("os.replace", side_effect=fail_main_replace),
                self.assertRaises(OSError),
            ):
                manager.setSetting("written", 1)

            backups = list(settings_dir.glob("settings.json.corrupt-*.bak"))
            self.assertEqual(len(backups), 1)
            self.assertEqual(backups[0].read_bytes(), original)
            self.assertEqual(path.read_bytes(), original)

            manager.commit()
            backups = list(settings_dir.glob("settings.json.corrupt-*.bak"))
            self.assertEqual(len(backups), 1)
            self.assertEqual(backups[0].read_bytes(), original)
            self.assertEqual(json.loads(path.read_text(encoding="utf-8")), {"written": 1})


if __name__ == "__main__":
    unittest.main()
