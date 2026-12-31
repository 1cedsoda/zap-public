"""Stands between an agent and `zap mcp` and writes down every tool call, the same way for every agent.

    python3 recorder.py CALLS.jsonl COMMAND [ARG ..]

Both directions pass unchanged. A line of CALLS.jsonl is one answered call: `tool`, `args`, `seconds`, `bytes` of the answer,
and `code` with `message` where it was refused. The size of the tool list is a line with `tools`.
"""

import json
import subprocess
import sys
import threading
import time


def refusal(result):
    """The code and message of a refused call, or `(None, None)`."""
    if "error" in result:
        return str(result["error"].get("code")), result["error"].get("message", "")
    result = result.get("result", {})
    if not result.get("isError"):
        return None, None
    text = " ".join(c.get("text", "") for c in result.get("content", []))
    try:
        said = json.loads(text)
        return said.get("code", "error"), said.get("message", "")
    except (ValueError, AttributeError):
        return "error", text[:500]


def noted(request, answer, seconds, size):
    """The line for `answer` to `request`; `None` for what is no call."""
    if request.get("method") == "tools/list":
        tools = answer.get("result", {}).get("tools", [])
        return {"tools": len(tools), "bytes": size}
    if request.get("method") != "tools/call":
        return None
    params = request.get("params", {})
    code, message = refusal(answer)
    line = {"tool": params.get("name"), "args": params.get("arguments") or {}, "seconds": round(seconds, 3), "bytes": size}
    if code:
        line |= {"code": code, "message": message}
    return line


def main():
    log = open(sys.argv[1], "a", buffering=1)
    server = subprocess.Popen(sys.argv[2:], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    asked = {}

    def inward():
        for line in sys.stdin.buffer:
            try:
                message = json.loads(line)
                if isinstance(message, dict) and "id" in message and "method" in message:
                    asked[message["id"]] = (message, time.monotonic())
            except ValueError:
                pass
            server.stdin.write(line)
            server.stdin.flush()
        server.stdin.close()

    threading.Thread(target=inward, daemon=True).start()
    for line in server.stdout:
        try:
            answer = json.loads(line)
            request, start = asked.pop(answer["id"]) if "method" not in answer else (None, 0)
            told = request and noted(request, answer, time.monotonic() - start, len(line))
            if told:
                log.write(json.dumps(told, ensure_ascii=False) + "\n")
        except (ValueError, KeyError, TypeError):
            pass
        sys.stdout.buffer.write(line)
        sys.stdout.buffer.flush()
    return server.wait()


if __name__ == "__main__":
    sys.exit(main())
