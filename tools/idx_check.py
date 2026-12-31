#!/usr/bin/env python3
"""Check the exchange with mechanical design (IDX) against the release of the standard.

    cargo build -p zap && tools/idx_check.py [--zap target/debug/zap] [PROJECT ..]

What `zap export --idx` writes of each project (by default the sensor node), and what it writes with `--since` after the
board of an earlier message was changed, must be valid by the EDMD schema 4.5 of ProSTEP iViP (`xmllint`). Every
example of the release must be read by zap as a drawing with an outline.

The release is not in the repository, since its terms do not allow passing it on. It is fetched from prostep.org,
checked against its SHA-256 and kept in ${XDG_CACHE_HOME:-~/.cache}/zap-tools/idx. Needs the network the first time, so
it is not part of tools/gates.sh. Valid by the schema does not mean that a mechanical tool takes the file: none has.
Exit status 1 when a check fails, 2 when something is missing.
"""

import argparse
import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.request
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
URL = "https://www.prostep.org/fileadmin/prod-download/PSI5_IDXv4.5_release.zip"
SHA256 = "a284c4d562753f28fa9c2646ed285a0d7c3bab788ee9732b431ba3ff6574ad7a"
SCHEMA = "PSI5_IDXv4.5_Schema.zip"


def release():
    """The directory with the unpacked schema and examples."""
    root = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "zap-tools" / "idx"
    done = root / SHA256
    if done.exists():
        return done
    request = urllib.request.Request(URL, headers={"User-Agent": "Mozilla/5.0 (X11; Linux x86_64)"})
    with urllib.request.urlopen(request, timeout=300) as response:
        data = response.read()
    found = hashlib.sha256(data).hexdigest()
    if found != SHA256:
        raise OSError(f"{URL} has the SHA-256 {found}, not {SHA256}")
    partial = root / f"{SHA256}.{os.getpid()}.partial"
    partial.mkdir(parents=True)
    with zipfile.ZipFile(io.BytesIO(data)) as outer:
        inner = next(name for name in outer.namelist() if name.endswith(SCHEMA))
        with zipfile.ZipFile(io.BytesIO(outer.read(inner))) as archive:
            archive.extractall(partial)
    partial.rename(done)
    return done


def whole_schema(root, scratch):
    """The release has one file per name space and none that joins them."""
    files = sorted(next(root.rglob("foundation.xsd")).parent.glob("*.xsd"))
    imports = []
    for file in files:
        space = re.search(r'targetNamespace="([^"]+)"', file.read_text(encoding="utf-8")).group(1)
        imports.append(f'<xs:import namespace="{space}" schemaLocation="{file.as_uri()}"/>')
    schema = scratch / "all.xsd"
    schema.write_text(f'<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">{"".join(imports)}</xs:schema>')
    return schema


def zap(binary, *args, cwd):
    done = subprocess.run([binary, *map(str, args)], capture_output=True, text=True, cwd=cwd)
    if done.returncode != 0:
        raise ValueError(f"zap {args[0]} ended with {done.returncode}: {done.stderr.strip()[-600:]}")
    return done.stdout


def invalid(schema, file):
    done = subprocess.run(
        ["xmllint", "--noout", "--schema", schema, file], capture_output=True, text=True, cwd=schema.parent
    )
    return [] if done.returncode == 0 else done.stderr.strip().splitlines()[:8]


def exported(binary, project, schema, scratch):
    """What is wrong with the files of a project."""
    whole, since, changes = (scratch / name for name in ("whole.idx", "since.idx", "changes.idx"))
    zap(binary, "export", project, "--fab", scratch / "fab", "--idx", whole, cwd=REPO)
    wrong = invalid(schema, whole)
    # An earlier board: another thickness, and a first part that stood elsewhere.
    text = whole.read_text()
    text = re.sub(r"(<pdm:tx><property:Value>)", r"\g<1>9", text, count=1)
    text = re.sub(r"(<d2:UpperBound><property:Value>)", r"\g<1>9", text, count=1)
    since.write_text(text)
    zap(binary, "export", project, "--fab", scratch / "fab", "--idx", changes, "--since", since, cwd=REPO)
    if not changes.exists():
        return [*wrong, "no changes were written"]
    if "EDMDProcessInstructionSendChanges" not in changes.read_text():
        wrong.append("the changes are no message of changes")
    return wrong + invalid(schema, changes)


def read(binary, example, scratch):
    project = scratch / "reader"
    (project / "src").mkdir(parents=True, exist_ok=True)
    (project / "zap.toml").write_text('[package]\nname = "reader"\n')
    (project / "src" / "main.zap").write_text("module Main() {}\n")
    (project / "mech").mkdir(exist_ok=True)
    shutil.copy(example, project / "mech" / "example.idx")
    answer = json.loads(zap(binary, "q", "drawing", "--path", "mech/example.idx", "--json", cwd=project))
    info = answer.get("result", answer).get("items", answer)
    layers = [layer["name"] for layer in info["layers"]]
    wrong = [] if "BOARD" in layers else ["no outline"]
    return wrong + ([info["not_closed"]] if info.get("not_closed") else []), layers, info["notes"]


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--zap", default=REPO / "target" / "debug" / "zap", type=Path)
    parser.add_argument("projects", nargs="*", type=Path, default=[REPO / "examples" / "sensor-node"])
    args = parser.parse_args()
    if not shutil.which("xmllint"):
        print("xmllint is missing (libxml2-utils)")
        return 2
    try:
        root = release()
    except OSError as error:
        print(f"the release cannot be fetched: {error}")
        return 2
    failed = 0
    with tempfile.TemporaryDirectory() as directory:
        scratch = Path(directory)
        schema = whole_schema(root, scratch)
        for project in args.projects:
            wrong = exported(args.zap.resolve(), project.resolve(), schema, scratch)
            print(f"{'FAIL' if wrong else 'ok':4}  written  {project.name}", *wrong, sep="\n      " if wrong else "")
            failed += bool(wrong)
        for example in sorted(root.rglob("*.idx")):
            try:
                wrong, layers, notes = read(args.zap.resolve(), example, scratch)
            except ValueError as error:
                wrong, layers, notes = [str(error)], [], []
            print(f"{'FAIL' if wrong else 'ok':4}  read     {example.name}: {len(layers)} layers")
            for line in [*wrong, *notes]:
                print(f"      {line}")
            failed += bool(wrong)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
