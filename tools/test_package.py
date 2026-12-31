#!/usr/bin/env python3
"""Unit tests of tools/package.py."""

import plistlib
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import package


class Package(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.dir = Path(scratch.name)

    def binaries(self, target):
        built = self.dir / target
        built.mkdir()
        for name in package.BINARIES:
            (built / package.binary_name(name, target)).write_bytes(name.encode())
        return built

    def test_linux_archive_holds_executables(self):
        target = "x86_64-unknown-linux-gnu"
        archive = package.package(self.binaries(target), target, "1.2.3", self.dir / "out")
        with tarfile.open(archive) as tar:
            modes = {entry.name: entry.mode for entry in tar.getmembers()}
        self.assertEqual(modes, {f"zapdesigner-1.2.3/{n}": 0o755 for n in package.BINARIES})

    def test_windows_archive_holds_exe_files(self):
        target = "x86_64-pc-windows-msvc"
        archive = package.package(self.binaries(target), target, "1.2.3", self.dir / "out")
        names = zipfile.ZipFile(archive).namelist()
        self.assertEqual(names, sorted(f"zapdesigner-1.2.3/{n}.exe" for n in package.BINARIES))

    @unittest.skipIf(sys.platform == "darwin", "codesign refuses files that are not programs")
    def test_macos_archive_holds_an_app(self):
        target = "aarch64-apple-darwin"
        archive = package.package(self.binaries(target), target, "1.2.3-rc.1", self.dir / "out")
        with zipfile.ZipFile(archive) as bundle:
            plist = plistlib.loads(bundle.read("ZapDesigner.app/Contents/Info.plist"))
            program = bundle.getinfo("ZapDesigner.app/Contents/MacOS/zap-desktop")
        self.assertEqual(plist["CFBundleShortVersionString"], "1.2.3")
        self.assertEqual(plist["CFBundleExecutable"], "zap-desktop")
        self.assertEqual(program.external_attr >> 16 & 0o777, 0o755)

    def test_equal_binaries_give_equal_archives(self):
        target = "x86_64-unknown-linux-gnu"
        built = self.binaries(target)
        first = package.package(built, target, "1.0.0", self.dir / "a")
        second = package.package(built, target, "1.0.0", self.dir / "b")
        self.assertEqual(first.read_bytes(), second.read_bytes())

    def test_a_missing_binary_is_an_error(self):
        (self.dir / "empty").mkdir()
        with self.assertRaises(SystemExit):
            package.package(self.dir / "empty", "x86_64-unknown-linux-gnu", "1.0.0", self.dir / "out")


if __name__ == "__main__":
    unittest.main()
