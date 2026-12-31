#!/usr/bin/env python3
"""Enforce the crate layer table of AGENTS.md ("Layers: who may depend on whom").

Reads `cargo metadata --format-version 1 --no-deps` and reports every workspace crate that
- is missing from the table,
- depends (normal, build or dev) on a workspace crate outside its row; a dev-dependency on
  zap-test is allowed for every crate,
- depends directly on anyhow or thiserror,
- belongs to the browser bundle and reaches a compiler crate, over any number of edges.

Exit status 1 on any violation. `--metadata FILE` reads the metadata JSON from a file instead.
Keep LAYERS in sync with the table in AGENTS.md.
"""

import argparse
import json
import subprocess
import sys
from pathlib import Path

LAYERS = {
    # Libraries, in build order (docs/20-core-rebuild.typ, "Fewer, coarser crates").
    "zap-base": set(),
    "zap-test": {"zap-base"},
    "zap-guest": {"zap-base"},
    "zap-syntax": {"zap-base"},
    "tree-sitter-zap": {"zap-base", "zap-syntax"},
    "zap-model": {"zap-base"},
    "zap-geom": {"zap-base", "zap-model"},
    "zap-lang": {"zap-base", "zap-syntax", "zap-model", "zap-geom"},
    "zap-rules": {"zap-base", "zap-model", "zap-geom", "zap-lang"},
    "zap-solvers": {"zap-base", "zap-model", "zap-geom", "zap-lang"},
    "zap-io": {"zap-base", "zap-model", "zap-geom"},
    "zap-distributors": {"zap-base"},
    "zap-build": {"zap-base", "zap-syntax", "zap-model", "zap-geom", "zap-lang", "zap-rules", "zap-solvers", "zap-io"},
    "zap-scene": {"zap-base", "zap-model", "zap-geom"},
    "zap-protocol": {"zap-base", "zap-scene"},
    "zap-session": {"zap-base", "zap-syntax", "zap-model", "zap-geom", "zap-lang", "zap-rules", "zap-solvers", "zap-io", "zap-build", "zap-scene", "zap-protocol"},
    "zap-client": {"zap-base", "zap-syntax", "zap-scene", "zap-protocol"},
    "zap-ui": {"zap-base", "zap-syntax", "zap-scene", "zap-protocol", "zap-client"},
    # Adapters, linked only by applications.
    "zap-fs": {"zap-base"},
    "zap-wasm": {"zap-base", "zap-lang", "zap-guest", "zap-example-antenna"},
    "zap-typst": {"zap-base"},
    # Guest modules of the examples: built for wasm32 and committed as `.wasm`, natively only for tests.
    "zap-example-antenna": {"zap-guest"},
    # The parts side (ZapSourcing). Of the crates above only the pure ones are open to it; `zap` is the only one that may
    # use a crate of it.
    "zs-ir": set(),
    "zs-model": set(),
    "zs-schema": {"zs-model"},
    "zs-sexpr": set(),
    "zs-store": {"zs-model"},
    "zs-target": {"zap-base", "zap-io", "zap-syntax", "zs-ir", "zs-sexpr"},
    "zs-terms": {"zs-model"},
    "zs-alternates": {"zs-model", "zs-schema"},
    "zs-derive": {"zs-model", "zs-store", "zs-terms"},
    "zs-identity": {"zs-model", "zs-store"},
    "zs-overlap": {"zs-identity", "zs-model", "zs-schema"},
    "zs-taxonomy": {"zs-model", "zs-schema", "zs-terms"},
    "zs-extract": {"zs-identity", "zs-ir", "zs-model", "zs-schema"},
    "zs-gen": {"zap-base", "zap-geom", "zap-lang", "zs-identity", "zs-ir"},
    "zs-synth": {"zs-extract", "zs-identity", "zs-model"},
    "zs-check": {"zap-base", "zap-build", "zap-geom", "zap-lang", "zs-gen", "zs-identity", "zs-ir", "zs-model", "zs-target"},
    "zs-connect": {"zs-check", "zs-identity", "zs-ir", "zs-model", "zs-schema", "zs-sexpr", "zs-target", "zap-distributors"},
    "zs-eval": {"zs-connect", "zs-extract", "zs-identity", "zs-model", "zs-overlap", "zs-schema", "zs-sexpr"},
    "zs-supply": {"zs-connect", "zs-model", "zs-store"},
    "zs-bom": {"zs-connect", "zs-identity", "zs-supply"},
    "zs-engine": {"zs-alternates", "zs-bom", "zs-check", "zs-connect", "zs-derive", "zs-extract", "zs-gen", "zs-identity", "zs-ir", "zs-model", "zs-overlap", "zs-schema", "zs-store", "zs-supply", "zs-target", "zs-terms"},
    "zs-loop": {"zs-connect", "zs-derive", "zs-engine", "zs-extract", "zs-identity", "zs-ir", "zs-model", "zs-store"},
    "zs-cli": {"zs-alternates", "zs-bom", "zs-check", "zs-connect", "zs-derive", "zs-engine", "zs-loop", "zs-model", "zs-store", "zs-target", "zs-terms"},
    # Applications.
    "zap": {"zap-base", "zap-syntax", "zap-model", "zap-geom", "zap-lang", "zap-rules", "zap-solvers", "zap-io", "zap-build", "zap-scene", "zap-protocol", "zap-session", "zap-client", "zap-fs", "zap-typst", "zap-wasm", "zap-distributors"},
    "zap-desktop": {"zap", "zap-base", "zap-lang", "zap-protocol", "zap-session", "zap-client", "zap-ui"},
    "zap-web": {"zap-protocol", "zap-client", "zap-ui"},
    "zap-control": {"zap-base", "zap-protocol"},
}

# The browser bundle holds no compiler: these crates may not reach a compiler crate over any path of normal and
# build dependencies, whatever the rows above allow.
COMPILER = {"zap-lang", "zap-rules", "zap-solvers", "zap-io", "zap-build", "zap-session", "zap"}
COMPILER_FREE = ("zap-web", "zap-ui")

DEV_FOR_ALL = "zap-test"
BANNED = {"anyhow", "thiserror"}
# Three error enums of the parts side are older than the rule; no other crate of it may start.
BANNED_BUT = {("zs-connect", "thiserror"), ("zs-store", "thiserror"), ("zs-taxonomy", "thiserror")}


def check(metadata, layers=None):
    """Return the violations as sorted, human-readable strings."""
    layers = LAYERS if layers is None else layers
    members = set(metadata.get("workspace_members") or [])
    packages = [p for p in metadata["packages"] if not members or p["id"] in members]
    workspace = {p["name"] for p in packages}
    violations = []
    for package in packages:
        name = package["name"]
        if name not in layers:
            violations.append(f"{name}: not in the layer table (tools/check_layers.py, AGENTS.md)")
            continue
        allowed = layers[name]
        for dep in package.get("dependencies", []):
            dep_name = dep["name"]
            kind = dep.get("kind") or "normal"
            if dep_name in BANNED and (name, dep_name) not in BANNED_BUT:
                violations.append(f"{name}: depends on {dep_name} ({kind}); banned in our crates")
                continue
            if dep_name not in workspace or dep_name in allowed:
                continue
            if kind == "dev" and dep_name == DEV_FOR_ALL:
                continue
            violations.append(f"{name}: may not depend on {dep_name} ({kind})")
    return sorted(violations + compiler_paths(packages))


def compiler_paths(packages):
    """Violations of COMPILER_FREE, each with one shortest dependency path to the compiler crate."""
    edges = {
        p["name"]: sorted({d["name"] for d in p.get("dependencies", []) if d.get("kind") != "dev"})
        for p in packages
    }
    violations = []
    for start in COMPILER_FREE:
        paths = {start: [start]}
        queue = [start] if start in edges else []
        for name in queue:
            for dep in edges[name]:
                if dep in edges and dep not in paths:
                    paths[dep] = [*paths[name], dep]
                    queue.append(dep)
        for name in sorted(COMPILER & paths.keys()):
            violations.append(f"{start}: reaches the compiler crate {name} ({' -> '.join(paths[name])})")
    return violations


def load_metadata(path):
    if path:
        return json.loads(Path(path).read_text())
    root = Path(__file__).resolve().parent.parent
    output = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--no-deps"],
        cwd=root,
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return json.loads(output)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--metadata", help="read cargo metadata JSON from this file")
    args = parser.parse_args(argv)
    violations = check(load_metadata(args.metadata))
    for violation in violations:
        print(violation)
    if violations:
        print(f"{len(violations)} layer violation(s)", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
