"""The agents that can be measured, and the sandbox they run in.

An agent sees the project read-only below /mnt/work, `zap mcp` behind the recorder as its only tools, and of the home directory only what
its program and its login need. It has no shell and no search, and none of the apps, instructions and skills of the user; it cannot
reach this repository or the state of the editor with the owner token. What it changes goes over MCP or nowhere.
"""

import json
import os
import re
import shutil
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

HERE = Path(__file__).resolve().parent
HOME = Path.home()


@dataclass
class Agent:
    name: str
    # The command line for a prompt, the command of the MCP server and a model (or `None` for the usual one).
    command: Callable
    # Reads what it printed: tokens as `input`, `cached`, `output`, and `usd` where it says so.
    usage: Callable
    # Paths below the home directory: read-only, and those its login writes.
    reads: tuple = ()
    writes: tuple = ()
    scripted: bool = False


def lines(text):
    for line in text.splitlines():
        try:
            said = json.loads(line)
        except ValueError:
            continue
        if isinstance(said, dict):
            yield said


# What Codex has beside the MCP server, the apps and plugins of the person's account among it. A shell would need a sandbox inside
# this one, which the kernel refuses, and could write where the login does.
CODEX_OFF = (
    "apps", "browser_use", "browser_use_external", "computer_use", "goals", "hooks", "image_generation", "in_app_browser", "multi_agent",
    "plugins", "remote_plugin", "shell_tool", "sleep_tool", "tool_suggest", "unified_exec", "view_image",
)  # fmt: skip

def codex(prompt, server, model):
    settings = {
        "mcp_servers.zap.command": server[0],
        "mcp_servers.zap.args": server[1:],
        "mcp_servers.zap.default_tools_approval_mode": "approve",
        "mcp_servers.zap.tool_timeout_sec": 300,
        "web_search": "disabled",
    }
    flags = [part for key, value in settings.items() for part in ("-c", f"{key}={json.dumps(value)}")]
    flags += [part for name in CODEX_OFF for part in ("--disable", name)]
    named = ["-m", model] if model else []
    alone = ["--ignore-user-config", "--ignore-rules", "--ephemeral", "--skip-git-repo-check", "-s", "read-only"]
    return ["codex", "exec", "--json", *alone, *flags, *named, prompt]


def codex_usage(text):
    total = {"input": 0, "cached": 0, "output": 0}
    for said in lines(text):
        if said.get("type") == "turn.completed":
            usage = said.get("usage", {})
            total["input"] += usage.get("input_tokens", 0)
            total["cached"] += usage.get("cached_input_tokens", 0)
            total["output"] += usage.get("output_tokens", 0)
    return total


def claude(prompt, server, model):
    servers = json.dumps({"mcpServers": {"zap": {"command": server[0], "args": server[1:]}}})
    named = ["--model", model] if model else []
    alone = ["--setting-sources", "project", "--strict-mcp-config", "--mcp-config", servers, "--no-session-persistence"]
    return ["claude", "-p", "--output-format", "stream-json", "--verbose", *alone, *named, "--tools", "", "--allowedTools", "mcp__zap", "--", prompt]


def claude_usage(text):
    for said in lines(text):
        if said.get("type") == "result":
            usage = said.get("usage", {})
            cached = usage.get("cache_read_input_tokens", 0)
            fresh = usage.get("input_tokens", 0) + usage.get("cache_creation_input_tokens", 0)
            total = {"input": fresh + cached, "cached": cached, "output": usage.get("output_tokens", 0)}
            return total | ({"usd": said["total_cost_usd"]} if "total_cost_usd" in said else {})
    return {"input": 0, "cached": 0, "output": 0}


def scripted(task):
    return lambda _prompt, server, _model: [sys.executable, str(HERE / "scripted.py"), task, *server]


def strangers(said, errors):
    """MCP servers beside `zap` that the agent had or looked for: then it was not alone with the project, and its run says nothing."""
    names = set(re.findall(r'"type":"mcp_tool_call","server":"([^"]+)"', said)) | set(re.findall(r'server_name="([^"]+)"', errors))
    for line in lines(said):
        if line.get("type") == "system" and line.get("subtype") == "init":
            names |= {server.get("name") for server in line.get("mcp_servers", [])}
    return sorted(names - {"zap"})


def last_words(said):
    """What the agent said at the end, such as that its login has expired: some print that beside their answers and not as an error."""
    for line in reversed(list(lines(said))):
        text = line.get("result") or line.get("message")
        if isinstance(text, str):
            return text
    return ""


def none_used(_text):
    return {"input": 0, "cached": 0, "output": 0}


def agents(task):
    """The agents by name; the scripted ones play `task`."""
    return {
        "reference": Agent("reference", scripted(task), none_used, scripted=True),
        "nothing": Agent("nothing", scripted("-"), none_used, scripted=True),
        "codex": Agent("codex", codex, codex_usage, reads=(".bun",), writes=(".codex/auth.json",)),
        "claude": Agent("claude", claude, claude_usage, reads=(".bun", ".local/share/claude"), writes=(".claude", ".claude.json")),
    }


NAMES = tuple(agents("-"))


def sandboxed(agent, command, zap, work, project, log):
    """`command` in the sandbox, with the folder `work` at /mnt/work."""
    if agent.scripted:
        return command
    if not shutil.which("bwrap"):
        raise SystemExit("bwrap (bubblewrap) is missing: an agent runs only in a sandbox")
    if not shutil.which(command[0]):
        raise SystemExit(f"`{command[0]}` is not in PATH")
    bind = lambda how, paths: [part for p in paths if (HOME / p).exists() for part in (how, str(HOME / p), str(HOME / p))]
    return [
        "bwrap", "--die-with-parent", "--unshare-pid", "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc",
        "--tmpfs", "/tmp", "--tmpfs", "/home", "--dir", str(HOME), *(part for path in ("/root", "/etc/codex", "/etc/claude-code") if os.path.isdir(path) for part in ("--tmpfs", path)),
        *bind("--ro-bind", agent.reads), *bind("--bind", agent.writes),
        "--tmpfs", "/mnt", "--dir", "/mnt/work", "--ro-bind", str(work), "/mnt/work",
        "--dir", "/mnt/measure", "--ro-bind", str(zap), "/mnt/measure/zap",
        "--ro-bind", str(HERE / "recorder.py"), "/mnt/measure/recorder.py", "--bind", str(log), "/mnt/measure/log",
        "--chdir", f"/mnt/work/{project}", "--", *command,
    ]


def server(agent, zap, project, address, token, log):
    """The command of the MCP server as the agent has to start it."""
    if agent.scripted:
        paths = [str(HERE / "recorder.py"), str(log / "calls.jsonl"), str(zap), "mcp", str(project)]
    else:
        paths = ["/mnt/measure/recorder.py", "/mnt/measure/log/calls.jsonl", "/mnt/measure/zap", "mcp", f"/mnt/work/{project.name}"]
    return ["python3", *paths, "--attach", address, "--token", token]
