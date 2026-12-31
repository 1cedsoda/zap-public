#!/usr/bin/env python3
"""How long a paused session takes to come back (docs/11, "Performance": 2 s): from the first request until the client
has the whole message with the first view, sheet and board.

    deploy/resume.py local                                   child processes, what is ours alone
    E2B_API_KEY=... deploy/resume.py e2b                     sandboxes, the budget for real
    deploy/resume.py running http://127.0.0.1:8080 <repo>    through a gateway that runs already (`--auth none`)

`local` and `e2b` start `zap-control api` and `gateway` for themselves, on free ports and with their data in a directory
that is removed, and measure examples/sensor-node and the board of 5,000 parts. They need the release builds:

    cargo gc build --release -p zap -p zap-control
    (cd crates/app/zap-web && trunk build --release)         local
    deploy/build.sh zap                                      e2b, for the template

`e2b` takes the service from E2B_API_URL and E2B_SANDBOX_URL, as its SDKs do (the one of deploy/compose.yaml:
http://127.0.0.1:3000 for both), and the key from E2B_API_KEY or `--e2b-key-file`. With neither address it is E2B's own
cloud, which costs money. It builds the template `zap-editor-resume` first unless `--no-template`.

What the backend `local` measures is not what a sandbox does: `local` ends the editor and starts it again, a sandbox
keeps its memory and goes on. The row "awake" is the same request to an editor that is there: what is left of ours when
a sandbox has come back.

E2B answers a pause before the snapshot is stored, and a resume until then waits for it, for as long as 40 s on a loaded
machine. People come back later than that, so the session sleeps for `--asleep` seconds first. Python's standard library
only.
"""

import argparse
import base64
import contextlib
import json
import os
import re
import secrets
import shutil
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BUDGET = 2.0
# In a snapshot or delta while layout and rules run on.
CHECKING = b'"checking":true'
TEMPLATE = "zap-editor-resume"


def ask(base, method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(base + path, data=data, method=method)
    if data is not None:
        request.add_header("content-type", "application/json")
    try:
        with urllib.request.urlopen(request, timeout=300) as answer:
            return answer.read()
    except urllib.error.HTTPError as error:
        raise SystemExit(f"{method} {path}: {error.code} {error.read()[:500]!r}") from None


class WebSocket:
    """As much of RFC 6455 as a client of the editor needs."""

    def __init__(self, base, path):
        address = urllib.parse.urlsplit(base)
        self.stream = socket.create_connection((address.hostname, address.port), timeout=300)
        self.stream.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.file = self.stream.makefile("rb", buffering=1 << 20)
        key = base64.b64encode(os.urandom(16)).decode()
        self.stream.sendall(
            f"GET {path} HTTP/1.1\r\nHost: {address.netloc}\r\nOrigin: {base}\r\nConnection: Upgrade\r\n"
            f"Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {key}\r\n\r\n".encode()
        )
        status = self.file.readline().decode()
        while self.file.readline() not in (b"\r\n", b""):
            pass
        if " 101 " not in status:
            raise SystemExit(f"the WebSocket does not open: {status.strip()}")

    def frame(self, opcode, data):
        mask = os.urandom(4)
        length = len(data)
        head = bytes([0x80 | opcode])
        if length < 126:
            head += bytes([0x80 | length])
        else:
            head += bytes([0x80 | 126]) + length.to_bytes(2, "big")
        self.stream.sendall(head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

    def send(self, number, request):
        self.frame(1, json.dumps({"id": number, "request": request}).encode())

    def message(self):
        """The bytes of the next message; of a packed one (zap_protocol::packed), what its binary frames hold."""
        whole = b""
        pieces = []
        while True:
            first, second = self.file.read(2)
            length = second & 0x7F
            if length > 125:
                length = int.from_bytes(self.file.read(2 if length == 126 else 8), "big")
            data = self.file.read(length)
            opcode = first & 0x0F
            if opcode == 8:
                raise SystemExit(f"the editor closed the connection: {data!r}")
            if opcode == 9:
                self.frame(10, data)
            elif opcode == 2:
                if not data:
                    return b"".join(pieces)
                pieces.append(data)
            elif opcode in (0, 1):
                whole = whole + data if whole else data
                if first & 0x80:
                    return whole

    def read_on(self, checked):
        """Takes what comes until the connection ends; sets `checked` when the editor is done with board and rules."""
        with contextlib.suppress(OSError, ValueError, SystemExit):
            while True:
                data = self.message()
                if data[:1] != b"{":
                    data = unpacked(data)
                if b'"delta"' in data[:30] and CHECKING not in data:
                    checked.set()

    def close(self):
        self.file.close()
        self.stream.close()


def unpacked(frame):
    """The JSON texts in a packed message, one after the other."""
    texts = []
    while frame:
        stream = zlib.decompressobj()
        texts.append(stream.decompress(frame))
        frame = stream.unused_data
    return b"\n".join(texts)

def protocol():
    text = (ROOT / "crates/session/zap-protocol/src/lib.rs").read_text()
    return int(re.search(r"PROTOCOL_VERSION: u32 = (\d+)", text)[1])


def first_view(base, session, stay=0.0):
    """The seconds until the editor answered at all, until it welcomed, and until the first view was here; its bytes;
    then the seconds until what 3D shows was here when a client asks for it next, and its bytes.
    With `stay` the client stays until board and rules are done and for so many seconds more, as a page left open."""
    views = [{"view": "schematic", "sheet": ""}, {"view": "board"}]
    start = time.monotonic()
    ask(base, "GET", f"/s/{session}/")
    page = time.monotonic() - start
    socket_ = WebSocket(base, f"/s/{session}/session")
    hello = {"type": "hello", "protocol": protocol(), "name": "resume", "role": "viewer", "packed": True}
    socket_.send(1, hello)
    socket_.send(2, {"type": "subscribe", "files": True, "findings": True, "views": views})
    welcome = None
    while True:
        data = socket_.message()
        size = len(data)
        if data[:1] != b"{":
            data = unpacked(data)
        # The type of a message is among its first bytes; reading 100 MB of JSON here is no part of the measurement,
        # but unpacking it is.
        kind = data[:200]
        if b'"welcome"' in kind:
            welcome = time.monotonic() - start
        elif b'"snapshot"' in kind:
            view = time.monotonic() - start
            break
        elif b'"fault"' in kind or b'"failed"' in kind:
            raise SystemExit(f"the editor refuses: {data[:500]!r}")
    if b'"board"' not in data or b'"schematic"' not in data:
        raise SystemExit("the first view lacks the sheet or the board")
    start = time.monotonic()
    socket_.send(3, {"type": "solids"})
    while True:
        solids = socket_.message()
        more = len(solids)
        if solids[:1] != b"{":
            solids = unpacked(solids)
        if b'"solids"' in solids[:200]:
            break
        if b'"delta"' in solids[:30]:
            data = solids
    solid = time.monotonic() - start
    if stay:
        checked = threading.Event()
        if CHECKING not in data:
            checked.set()
        reader = threading.Thread(target=socket_.read_on, args=[checked], daemon=True)
        reader.start()
        if not checked.wait(600):
            raise SystemExit("the editor still lays out the board or checks it after 600 s")
        time.sleep(stay)
        socket_.stream.shutdown(socket.SHUT_RDWR)
        reader.join()
    socket_.close()
    return page, welcome, view, size, solid, more


def load():
    return os.getloadavg()[0]


def spread(values):
    ordered = sorted(values)
    p95 = ordered[-(-len(ordered) * 95 // 100) - 1]
    return f"{statistics.median(values):6.2f} {p95:6.2f} {ordered[-1]:6.2f}"


def place_of(log, session):
    """The seconds the last resume waited for the place alone, which is the sandbox service's part; None without a log."""
    said = re.findall(rf"{session}: awake after \d+ ms, (\d+) of them", log.read_text()) if log else []
    return int(said[-1]) / 1e3 if said else None


def measure(base, name, repo, directory, options, log=None):
    start = time.monotonic()
    made = json.loads(ask(base, "POST", "/sessions", {"repo": str(repo), "dir": directory}))
    session = made["session"]["id"]
    left = "a client looked until the pause" if options.watched else "nobody looked when the board was ready"
    print(f"\n{name}, {left}: made in {time.monotonic() - start:.1f} s, load {load():.0f}", flush=True)
    result = {"name": name, "watched": options.watched, "load": [load()], "rounds": []}
    # Layout and rules run on after the start, on a large board for seconds: what is paused is an idle editor.
    stay, wait = (options.settle, 0) if options.watched else (0, options.settle)
    try:
        first_view(base, session, stay)
        time.sleep(wait)
        for _ in range(options.rounds):
            start = time.monotonic()
            paused = json.loads(ask(base, "POST", f"/sessions/{session}/pause"))
            pause = time.monotonic() - start
            if paused["state"] != "paused" or paused["trouble"]:
                raise SystemExit(f"the session does not pause: {paused}")
            time.sleep(options.asleep)
            told = log.stat().st_size if log else 0
            page, welcome, view, size, solid, more = first_view(base, session, stay)
            place = place_of(log, session)
            time.sleep(wait)
            awake = first_view(base, session)
            result["rounds"].append(
                {
                    "pause": pause,
                    "answer": page,
                    "place": place,
                    "ours": view - (place or 0),
                    "welcome": welcome,
                    "view": view,
                    "awake_answer": awake[0],
                    "awake_view": awake[2],
                    "bytes": size,
                    "solids": solid,
                    "awake_solids": awake[4],
                    "solids_bytes": more,
                    "log": log.read_text()[told:].splitlines() if log else [],
                }
            )
        result["load"].append(load())
    except BaseException:
        # What went wrong first is what counts, not that the session cannot be removed either.
        with contextlib.suppress(Exception, SystemExit):
            ask(base, "DELETE", f"/sessions/{session}?force=true")
        raise
    ask(base, "DELETE", f"/sessions/{session}?force=true")
    column = lambda key: [r[key] for r in result["rounds"]]
    print(f"  {'seconds, ' + str(options.rounds) + ' rounds':<44} median    p95    max")
    print(f"  {'pause, with commit and push':<44} {spread(column('pause'))}")
    print(f"  {'resume: the first request is answered':<44} {spread(column('answer'))}")
    print(f"  {'resume: the client has the first view':<44} {spread(column('view'))}")
    if None not in column("place"):
        print(f"  {'  of it the sandbox service':<44} {spread(column('place'))}")
        print(f"  {'  of it ours':<44} {spread(column('ours'))}")
    print(f"  {'awake: a request is answered':<44} {spread(column('awake_answer'))}")
    print(f"  {'awake: the client has the first view':<44} {spread(column('awake_view'))}")
    print(f"  {'resume: then the client opens 3D':<44} {spread(column('solids'))}")
    print(f"  {'awake: a client opens 3D':<44} {spread(column('awake_solids'))}")
    slowest = max(column("view"))
    met = "met" if slowest <= BUDGET else "MISSED by the slowest"
    sizes = [f"{result['rounds'][-1][key] / 1e6:.2f} MB" for key in ("bytes", "solids_bytes")]
    print(f"  first view {sizes[0]}, 3D {sizes[1]}; load {load():.0f}; budget {BUDGET:.0f} s: {met}")
    sys.stdout.flush()
    return result


def repository(work, name, source):
    """A bare repository with the project at `source`, as sessions are made from one."""
    tree = work / f"{name}-tree"
    shutil.copytree(source, tree, ignore=shutil.ignore_patterns(".zap", "target"))
    git = ["git", "-c", "user.name=Resume", "-c", "user.email=resume@example.com"]
    for command in (["init", "--quiet", "-b", "main"], ["add", "--all"], ["commit", "--quiet", "-m", "start"]):
        subprocess.run(git + command, cwd=tree, check=True)
    bare = work / f"{name}.git"
    subprocess.run(["git", "clone", "--quiet", "--bare", tree, bare], check=True)
    return bare


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def until_listens(port, process, log):
    end = time.monotonic() + 60
    while time.monotonic() < end:
        if process.poll() is not None:
            break
        with socket.socket() as s:
            if s.connect_ex(("127.0.0.1", port)) == 0:
                return
        time.sleep(0.05)
    raise SystemExit(f"zap-control does not start:\n{log.read_text()}")


def build_template(control, work, options):
    zap = ROOT / "deploy/bin/zap"
    if not zap.exists():
        raise SystemExit("deploy/bin/zap is missing: deploy/build.sh zap")
    directory = work / "template"
    directory.mkdir()
    shutil.copy(ROOT / "templates/zap-editor/Dockerfile", directory)
    shutil.copy(zap, directory)
    command = [control, "template", "build", directory, "--name", options.template_name]
    command += ["--memory-mb", str(options.memory_mb)]
    subprocess.run(command + key_file(options), check=True)


def key_file(options):
    return ["--e2b-key-file", options.e2b_key_file] if options.e2b_key_file else []


def with_services(options, work):
    control = options.programs / "zap-control"
    zap = options.programs / "zap"
    for program in (control, zap):
        if not program.exists():
            raise SystemExit(f"{program} is missing: cargo gc build --release -p zap -p zap-control")
    if options.backend == "e2b" and not (options.e2b_key_file or os.environ.get("E2B_API_KEY")):
        raise SystemExit("neither E2B_API_KEY nor --e2b-key-file: no sandboxes")
    if options.backend == "e2b" and options.template:
        build_template(control, work, options)
    big = work / "board-5000"
    write = ["cargo", "gc", "run", "--release", "-q", "-p", "zap-test", "--example", "design", "--", big]
    subprocess.run(write, cwd=ROOT, check=True)
    boards = {"sensor-node": ROOT / "examples/sensor-node", "5,000 parts": big}
    if options.board:
        boards = {options.board: boards[options.board]}
    repos = {name: repository(work, f"r{n}", source) for n, (name, source) in enumerate(boards.items())}

    token = work / "control-token"
    token.touch(mode=0o600)
    token.write_text(secrets.token_hex(32) + "\n")
    api, front = free_port(), free_port()
    backend = ["--backend", options.backend]
    if options.backend == "local":
        backend += ["--zap", zap, "--ui", ROOT / "crates/app/zap-web/dist", "--sessions", work / "sessions"]
    else:
        backend += ["--template", options.template_name, *key_file(options)]
    log = work / "api.log"
    services = []
    try:
        with log.open("w") as out:
            command = [control, "api", "--listen", f"127.0.0.1:{api}", "--token-file", token, "--data", work / "data"]
            services.append(subprocess.Popen([*command, "--repo", f"{work}/", *backend], stderr=out))
        until_listens(api, services[-1], log)
        gateway_log = work / "gateway.log"
        with gateway_log.open("w") as out:
            command = [control, "gateway", "--listen", f"127.0.0.1:{front}", "--control", f"http://127.0.0.1:{api}"]
            command += ["--token-file", token, "--person", "Ada Lovelace <ada@example.com>"]
            services.append(subprocess.Popen(command, stderr=out))
        until_listens(front, services[-1], gateway_log)
        base = f"http://127.0.0.1:{front}"
        return [measure(base, name, repo, "", options, log) for name, repo in repos.items()]
    finally:
        for service in reversed(services):
            service.terminate()
            service.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("backend", choices=["local", "e2b", "running"])
    parser.add_argument("url", nargs="?", help="the gateway (running)")
    parser.add_argument("repo", nargs="?", help="a repository its `--repo` covers (running)")
    parser.add_argument("dir", nargs="?", default="", help="the project's directory in it (running)")
    parser.add_argument("--rounds", type=int, default=10)
    parser.add_argument("--settle", type=float, default=10, help="seconds an editor that is done is left alone")
    asleep = "seconds between pause and resume (60 for e2b, else 0): a resume waits for the snapshot to be stored"
    parser.add_argument("--asleep", type=float, help=asleep)
    parser.add_argument("--json", type=Path, help="writes every round there")
    unwatched = "no client is there while the board is laid out, so the next one waits for its drawing"
    parser.add_argument("--unwatched", dest="watched", action="store_false", help=unwatched)
    parser.add_argument("--board", choices=["sensor-node", "5,000 parts"], help="only this one")
    programs = ROOT / "target/release"
    parser.add_argument("--programs", type=Path, default=programs, help="where zap and zap-control are")
    parser.add_argument("--e2b-key-file", type=Path)
    parser.add_argument("--memory-mb", type=int, default=2048, help="of the template (e2b)")
    parser.add_argument("--no-template", dest="template", action="store_false", help="it is built already (e2b)")
    parser.add_argument("--template-name", default=TEMPLATE, help="to compare two editors (e2b)")
    options = parser.parse_args()
    if options.asleep is None:
        options.asleep = 60 if options.backend == "e2b" else 0
    if options.backend == "running":
        if not (options.url and options.repo):
            parser.error("`running` needs the address of the gateway and a repository")
        results = [measure(options.url.rstrip("/"), options.repo, options.repo, options.dir, options)]
    else:
        # Not in /tmp, which may be memory: what is measured reads and writes these files.
        (ROOT / "target").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="resume-", dir=ROOT / "target") as work:
            results = with_services(options, Path(work))
    if options.json:
        options.json.write_text(json.dumps(results, indent=2) + "\n")


if __name__ == "__main__":
    main()
