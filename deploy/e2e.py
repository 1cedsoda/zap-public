#!/usr/bin/env python3
"""One session through a running gateway with the real editor: made, edited by a person and by an agent, paused with a
commit and a push, resumed with its open proposal, removed.

    deploy/e2e.py http://127.0.0.1:8080 /srv/git/board.git [directory of the project] [--git "ssh host git"]

The gateway must run with `--auth none`, and `--repo` must cover the repository, whose branches are looked at with
`git -C <repository>`, or with the command after `--git`. Python's standard library only.
"""

import argparse
import base64
import json
import os
import shlex
import socket
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request

arguments = argparse.ArgumentParser()
arguments.add_argument("url")
arguments.add_argument("repo")
arguments.add_argument("dir", nargs="?", default="")
arguments.add_argument("--git", default="git")
arguments.add_argument("--keep", action="store_true", help="leave the session there")
options = arguments.parse_args()
base = options.url.rstrip("/")


def ask(method, path, body=None, headers=None):
    """The status, the headers and the body (JSON if it is)."""
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(base + path, data=data, method=method, headers=headers or {})
    if data is not None:
        request.add_header("content-type", "application/json")
    try:
        with urllib.request.urlopen(request, timeout=300) as answer:
            status, head, text = answer.status, answer.headers, answer.read()
    except urllib.error.HTTPError as error:
        status, head, text = error.code, error.headers, error.read()
    try:
        return status, head, json.loads(text)
    except ValueError:
        return status, head, text


def check(what, condition, detail=""):
    print(("ok      " if condition else "FAILED  ") + what + (f"  {detail}" if detail != "" else ""), flush=True)
    if not condition:
        raise SystemExit(1)


def git(*args):
    command = shlex.split(options.git) + ["-C", options.repo, *args]
    if options.git.startswith("ssh") or "ssh" in shlex.split(options.git)[0]:
        command = shlex.split(options.git)[:-1] + [shlex.join(["git", "-C", options.repo, *args])]
    return subprocess.run(command, check=True, capture_output=True, text=True).stdout


def websocket(path, origin):
    """Opens the editor protocol and returns the status line and the start of what comes."""
    address = urllib.parse.urlsplit(base)
    with socket.create_connection((address.hostname, address.port), timeout=30) as stream:
        key = base64.b64encode(os.urandom(16)).decode()
        stream.sendall(
            f"GET {path} HTTP/1.1\r\nHost: {address.netloc}\r\nOrigin: {origin}\r\nConnection: Upgrade\r\n"
            f"Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {key}\r\n\r\n".encode()
        )
        data = b""
        while b"\r\n\r\n" not in data:
            chunk = stream.recv(4096)
            if not chunk:
                break
            data += chunk
        return data.split(b"\r\n", 1)[0].decode()


started = time.monotonic()
status, _, made = ask("POST", "/sessions", {"repo": options.repo, "dir": options.dir})
check("a session is made", status == 200, f"{time.monotonic() - started:.1f} s, {made if status != 200 else made['url']}")
session = made["session"]["id"]
here = f"/s/{session}"
branch = f"zap/{session}"

status, _, page = ask("GET", here + "/")
check("the web client comes from the editor", status == 200 and b"zap-web" in page, status)
script = page.decode().split("import init, * as bindings from '", 1)[1].split("'", 1)[0]
status, _, body = ask("GET", f"{here}/{script.removeprefix('./')}")
check("its files come under the session's path", status == 200 and len(body) > 10_000, status)
status, _, project = ask("GET", here + "/api/project")
check("the project is open", status == 200, project if status != 200 else project.get("name", ""))
line = websocket(here + "/session", base)
check("the WebSocket opens", " 101 " in line, line)
line = websocket(here + "/session", "http://evil.example")
check("a page of another origin does not get in", " 403 " in line, line)
status, _, _ = ask("POST", here + "/api/checkpoint")
check("a person has no owner token", status in (401, 403), status)

status, _, agent = ask("POST", f"/sessions/{session}/agents", {"name": "claude", "expires_in": 3600})
check("an agent gets a token", status == 200, status)
claude = {"authorization": f"Bearer {agent['token']}"}
edit = {"path": "src/note_ada.zap", "text": "// from ada\n", "intent": "leave a note"}
status, _, body = ask("POST", here + "/api/edit", edit)
check("a person's change is committed to the session", status == 200, body if status != 200 else "")
edit = {"path": "src/note_claude.zap", "text": "// from claude\n", "intent": "leave another note"}
status, _, body = ask("POST", here + "/api/edit", edit, claude)
check("an agent's change is taken", status == 200, body if status != 200 else "")
status, _, body = ask("GET", here + "/api/proposals")
check("as a proposal", status == 200 and "claude" in json.dumps(body), "")
status, _, _ = ask("GET", here + "/api/project", headers={"authorization": "Bearer nonsense"})
check("a wrong token is no person", status == 401, status)

started = time.monotonic()
status, _, paused = ask("POST", f"/sessions/{session}/pause")
check("the session pauses", status == 200 and paused["state"] == "paused", f"{time.monotonic() - started:.1f} s")
check("without trouble", paused["trouble"] is None, paused["trouble"] or "")
log = git("log", "-1", "--format=%an <%ae>|%s|%b", branch)
print("        " + log.strip().replace("\n", "\n        "))
files = git("ls-tree", "-r", "--name-only", branch)
check("its commit is at the Git host", "note_ada.zap" in files and "note_claude.zap" not in files)
check("and nothing of the editor's own files", ".zap/" not in files)

started = time.monotonic()
status, _, body = ask("GET", here + "/api/proposals")
check("the next request resumes it", status == 200, f"{time.monotonic() - started:.1f} s")
check("with the open proposal", "claude" in json.dumps(body))
status, _, _ = ask("GET", here + "/api/project", headers=claude)
check("the agent's token still works", status == 200, status)

if not options.keep:
    status, _, body = ask("DELETE", f"/sessions/{session}")
    check("the session is removed", status == 200, body if status != 200 else "")
    status, _, _ = ask("GET", here + "/")
    check("and gone", status == 404, status)
else:
    print(f"        {base}{here}/")
