"""A project in the editor server of `zap`, with a person in it who accepts whatever an agent proposes."""

import base64
import json
import os
import re
import secrets
import socket
import struct
import subprocess
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]


class SessionError(Exception):
    """The server did not do what the measure needs. It says nothing about the agent."""


def protocol_version():
    text = (REPO / "crates/session/zap-protocol/src/lib.rs").read_text()
    return int(re.search(r"PROTOCOL_VERSION: u32 = (\d+)", text)[1])


class WebSocket:
    """The client half of RFC 6455 for text messages; the standard library has none."""

    def __init__(self, address, path):
        host, port = address.rsplit(":", 1)
        self.sock = socket.create_connection((host, int(port)), timeout=60)
        key = base64.b64encode(secrets.token_bytes(16)).decode()
        self.sock.sendall(
            f"GET {path} HTTP/1.1\r\nHost: {address}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode()
        )
        self.file = self.sock.makefile("rb")
        status = self.file.readline()
        if b" 101 " not in status:
            raise SessionError(f"no WebSocket: {status!r}")
        while self.file.readline().strip():
            pass
        self.sock.settimeout(None)
        self.lock = threading.Lock()

    def frame(self, kind, data):
        size = len(data)
        head = bytes([0x80 | kind])
        if size < 126:
            head += bytes([0x80 | size])
        elif size < 1 << 16:
            head += bytes([0x80 | 126]) + struct.pack(">H", size)
        else:
            head += bytes([0x80 | 127]) + struct.pack(">Q", size)
        mask = secrets.token_bytes(4)
        with self.lock:
            self.sock.sendall(head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

    def send(self, message):
        self.frame(1, json.dumps(message).encode())

    def messages(self):
        """Every message until the server goes."""
        whole = b""
        while True:
            head = self.file.read(2)
            if len(head) < 2:
                return
            size = head[1] & 0x7F
            if size == 126:
                size = struct.unpack(">H", self.file.read(2))[0]
            elif size == 127:
                size = struct.unpack(">Q", self.file.read(8))[0]
            data = self.file.read(size)
            kind = head[0] & 0x0F
            if kind == 8:
                return
            if kind == 9:
                self.frame(10, data)
            if kind in (0, 1, 2):
                whole += data
                if head[0] & 0x80:
                    yield json.loads(whole)
                    whole = b""

    def close(self):
        try:
            self.sock.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self.sock.close()


class Person(threading.Thread):
    """Says yes to every proposal as soon as it comes. What an agent gets done with a person who thinks along is another
    question; this one is the same in every run."""

    def __init__(self, address, token):
        super().__init__(daemon=True)
        self.socket = WebSocket(address, f"/session?token={token}")
        self.accepted, self.refused, self.asked, self.number = [], [], {}, 0
        self.request({"type": "hello", "protocol": protocol_version(), "name": "person", "role": "writer"})
        self.request({"type": "subscribe", "files": False, "findings": False, "views": []})
        self.start()

    def request(self, request):
        self.number += 1
        self.socket.send({"id": self.number, "request": request})
        return self.number

    def run(self):
        done = set()
        try:
            for message in self.socket.messages():
                if message["type"] == "reply" and message["id"] in self.asked:
                    proposal, reply = self.asked.pop(message["id"]), message["reply"]
                    if reply["outcome"] == "failed":
                        self.refused.append({"proposal": proposal, "code": reply["code"], "message": reply["message"]})
                    else:
                        self.accepted.append(proposal)
                state = message.get("snapshot", message)
                for proposal in state.get("proposals") or []:
                    if proposal["id"] not in done:
                        done.add(proposal["id"])
                        asked = self.request({"type": "accept", "proposal": proposal["id"]})
                        self.asked[asked] = proposal["id"]
        except (OSError, ValueError):
            pass

    def idle(self):
        return not self.asked


class Server:
    """`zap edit` on `project`. Its state, with the owner token, is in `state`, which no agent can see."""

    def __init__(self, zap, project, state, log):
        self.zap, self.project = zap, project
        self.env = os.environ | {"ZAP_STATE_DIR": str(state)}
        self.token = secrets.token_hex(24)
        self.log = open(log, "w")
        command = [str(zap), "edit", str(project), "--listen", "127.0.0.1:0", "--token", self.token]
        self.process = subprocess.Popen(command, env=self.env, stdout=self.log, stderr=self.log)
        self.address = self.wait_for_address(Path(log))
        self.person = Person(self.address, self.token)

    def wait_for_address(self, log):
        for _ in range(600):
            if found := re.search(r"at ws://([\d.:]+)/", log.read_text()):
                return found[1]
            if self.process.poll() is not None:
                break
            time.sleep(0.1)
        raise SessionError(f"zap edit did not start: {log.read_text()[-500:]}")

    def http(self, method, path, body=None):
        request = urllib.request.Request(
            f"http://{self.address}{path}",
            method=method,
            data=None if body is None else json.dumps(body).encode(),
            headers={"Authorization": f"Bearer {self.token}", "Content-Type": "application/json"},
        )
        try:
            with urllib.request.urlopen(request, timeout=300) as answer:
                return json.loads(answer.read() or b"null")
        except urllib.error.HTTPError as error:
            raise SessionError(f"{method} {path}: {error.read().decode()[:500]}") from error

    def query(self, name, **args):
        path = f"/q/{name}" + (f"?{urllib.parse.urlencode(args)}" if args else "")
        return self.http("GET", path)

    def items(self, name, **args):
        """What the query `name` answers."""
        return self.query(name, **args)["result"]["items"]

    def token_for(self, name):
        return self.http("POST", "/api/participants", {"name": name, "kind": "agent", "level": "propose"})["token"]

    def settle(self, seconds=300):
        """Waits until nothing is proposed, compiled or checked any more."""
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if self.person.idle():
                answer = self.query("ready")
                ready = answer["result"]["items"]
                if answer["current"] and not ready["checking"]:
                    return ready
            time.sleep(0.2)
        raise SessionError("the session does not settle")

    def command(self, *args):
        """Runs `zap` attached to this session, as the person does."""
        done = subprocess.run([str(self.zap), *args], cwd=self.project, env=self.env, capture_output=True, text=True, timeout=600)
        return done.returncode, done.stdout + done.stderr

    def close(self):
        self.person.socket.close()
        self.process.terminate()
        try:
            self.process.wait(20)
        except subprocess.TimeoutExpired:
            self.process.kill()
        self.log.close()


class Mcp:
    """An MCP client on the standard streams of `command`, for the scripted agents."""

    def __init__(self, command):
        self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        self.number = 0
        client = {"name": "scripted", "version": "1"}
        self.ask("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": client})
        self.process.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n')

    def ask(self, method, params):
        self.number += 1
        message = {"jsonrpc": "2.0", "id": self.number, "method": method, "params": params}
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()
        for line in self.process.stdout:
            answer = json.loads(line)
            if answer.get("id") == self.number:
                return answer
        raise SessionError("the MCP server closed")

    def call(self, tool, **args):
        """Whether it was refused, and the answer: its JSON where it is any, else its text."""
        result = self.ask("tools/call", {"name": tool, "arguments": args}).get("result", {})
        texts = [c.get("text", "") for c in result.get("content", [])]
        try:
            return bool(result.get("isError")), json.loads(texts[-1])
        except (ValueError, IndexError):
            return bool(result.get("isError")), "\n".join(texts)

    def close(self):
        self.process.stdin.close()
        self.process.wait(20)
