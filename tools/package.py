#!/usr/bin/env python3
"""Pack the release binaries of one target into the archive people download.

    cargo build --release --locked --target <triple> -p zap -p zap-desktop
    tools/package.py --target <triple> --version 0.4.0 [--binaries DIR] [--out dist]

Contents: the editor (`zap-desktop`), the command line (`zap`) and the language server (`zap-lsp`).
- Linux:   zapdesigner-<version>-<triple>.tar.gz
- Windows: zapdesigner-<version>-<triple>.zip
- macOS:   zapdesigner-<version>-<triple>.zip with ZapDesigner.app, the two tools beside the editor inside it.
  On a Mac the app gets an ad-hoc signature, which Apple silicon needs to run it at all. It is neither signed
  with a developer certificate nor notarized: a downloaded copy has to be allowed once in System Settings.

Each archive gets a `.sha256` beside it. Entries are sorted and carry a fixed time, so equal binaries give equal
archives.
"""

import argparse
import gzip
import hashlib
import io
import plistlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
BINARIES = ["zap-desktop", "zap", "zap-lsp"]
APP = "ZapDesigner.app"
IDENTIFIER = "dev.zapdesigner.desktop"
# What wgpu's Metal backend and the toolchain's default deployment target support.
MACOS_MINIMUM = "11.0"
ZIP_TIME = (1980, 1, 1, 0, 0, 0)


def binary_name(name: str, target: str) -> str:
    return f"{name}.exe" if "windows" in target else name


def info_plist(version: str) -> bytes:
    # CFBundle versions are numbers and dots only; `0.4.0-rc.1` keeps its full text in the archive's name.
    number = re.match(r"\d+(\.\d+)*", version)
    if number is None:
        sys.exit(f"package.py: version {version!r} does not start with a number")
    return plistlib.dumps(
        {
            "CFBundleName": "ZapDesigner",
            "CFBundleDisplayName": "ZapDesigner",
            "CFBundleIdentifier": IDENTIFIER,
            "CFBundleExecutable": "zap-desktop",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": number.group(),
            "CFBundleVersion": number.group(),
            "LSMinimumSystemVersion": MACOS_MINIMUM,
            "LSApplicationCategoryType": "public.app-category.developer-tools",
            "NSHighResolutionCapable": True,
            "NSSupportsAutomaticGraphicsSwitching": True,
        }
    )


def stage(binaries: Path, target: str, version: str, root: Path) -> None:
    """Lays out what the archive holds below `root`."""
    if "apple" in target:
        contents = root / APP / "Contents"
        programs = contents / "MacOS"
        programs.mkdir(parents=True)
        (contents / "Info.plist").write_bytes(info_plist(version))
    else:
        programs = root / f"zapdesigner-{version}"
        programs.mkdir(parents=True)
    for name in BINARIES:
        file = binaries / binary_name(name, target)
        if not file.is_file():
            sys.exit(f"package.py: {file} is missing; build it first")
        shutil.copyfile(file, programs / file.name)
        (programs / file.name).chmod(0o755)
    if "apple" in target:
        if sys.platform == "darwin":
            sign = ["codesign", "--force", "--deep", "--sign", "-", str(root / APP)]
            subprocess.run(sign, check=True)
        else:
            print("package.py: not on a Mac, the app is not signed", file=sys.stderr)


def files_below(root: Path) -> list[Path]:
    return sorted(p for p in root.rglob("*") if p.is_file())


def mode_of(file: Path, target: str) -> int:
    executable = file.name in {binary_name(name, target) for name in BINARIES}
    return 0o755 if executable else 0o644


def write_tar(root: Path, target: str, out: Path) -> None:
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w") as tar:
        for file in files_below(root):
            entry = tarfile.TarInfo(file.relative_to(root).as_posix())
            entry.size = file.stat().st_size
            entry.mode = mode_of(file, target)
            with file.open("rb") as data:
                tar.addfile(entry, data)
    out.write_bytes(gzip.compress(raw.getvalue(), mtime=0))


def write_zip(root: Path, target: str, out: Path) -> None:
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as archive:
        for file in files_below(root):
            entry = zipfile.ZipInfo(file.relative_to(root).as_posix(), ZIP_TIME)
            entry.compress_type = zipfile.ZIP_DEFLATED
            entry.create_system = 3  # Unix, so that the mode below is read
            entry.external_attr = (0o100000 | mode_of(file, target)) << 16
            archive.writestr(entry, file.read_bytes())


def package(binaries: Path, target: str, version: str, out: Path) -> Path:
    out.mkdir(parents=True, exist_ok=True)
    suffix = "tar.gz" if "linux" in target else "zip"
    archive = out / f"zapdesigner-{version}-{target}.{suffix}"
    with tempfile.TemporaryDirectory(dir=out) as scratch:
        root = Path(scratch)
        stage(binaries, target, version, root)
        write = write_tar if suffix == "tar.gz" else write_zip
        write(root, target, archive)
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    Path(f"{archive}.sha256").write_text(f"{digest}  {archive.name}\n", encoding="utf-8")
    return archive


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--target", required=True, help="target triple the binaries were built for")
    parser.add_argument("--version", required=True)
    parser.add_argument("--binaries", type=Path, help="default: target/<triple>/release")
    parser.add_argument("--out", type=Path, default=REPO / "dist")
    args = parser.parse_args()
    binaries = args.binaries or REPO / "target" / args.target / "release"
    archive = package(binaries, args.target, args.version.removeprefix("v"), args.out)
    print(f"{archive} ({archive.stat().st_size / 1e6:.1f} MB)")


if __name__ == "__main__":
    main()
