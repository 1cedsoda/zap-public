#!/usr/bin/env python3
"""What agents get done with `zap`: twenty tasks over its MCP server, each checked by a program.

    python3 tools/agent_measure --agent reference                        the scripted agent: costs nothing, has to pass every task
    python3 tools/agent_measure --agent codex --tasks value-led,add-led  one run each of two tasks
    python3 tools/agent_measure --agent codex --agent claude --runs 3    the full measure
    python3 tools/agent_measure --table tmp/agent-measure/RUN            the table of a run that is there

An agent other than `reference` and `nothing` runs with the login of the person who starts this, and spends from it: `--agent` has
no default, and `--runs` is 1.

Every run gets a fresh copy of its project with an editor server of its own, and a person in the session who accepts each proposal at
once. When the agent is done, the person runs `zap lock` and `zap solve`, as before an order. Then a program judges the design: the
check of the task (tasks.py), no errors, `ready`, and that nothing else was changed. What the agent says is stored and never read.

In the output folder: `rows.jsonl` (one line a run), `table.md`, and per run the project, the calls and what the agent printed.
"""

import argparse
import collections
import json
import os
import shutil
import signal
import statistics
import subprocess
import sys
import time
import traceback
from datetime import datetime
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import agents  # noqa: E402
import tasks  # noqa: E402
from design import Design, moved  # noqa: E402
from session import REPO, Server, SessionError  # noqa: E402

HERE = Path(__file__).resolve().parent
BOARDS = REPO / "examples" / "boards"
GUIDE = REPO / "crates" / "app" / "zap" / "src" / "cli" / "new" / "AGENTS.md"
PROMPT = """\
You work on a circuit board: the ZapDesigner project in the current directory. Read AGENTS.md there first, if there is one. Read and \
change the design with the tools of the MCP server `zap`; the files on disk are read-only for you. Nobody answers questions: decide \
yourself. The board has to be one that can be ordered when you are done, and nothing may change that the task does not ask for.

Task: {task}"""


def prepared(task, work, zap, guide):
    """The project of `task` below `work`, with its offers, its seed and the guide."""
    if task.start == "new":
        subprocess.run([str(zap), "new", "board"], cwd=work, check=True, capture_output=True)
        project = work / "board"
    else:
        project = work / task.start
        ignored = shutil.ignore_patterns("out", ".zap")
        shutil.copytree(BOARDS / task.start, project, ignore=ignored)
        shutil.copytree(BOARDS / "shop", work / "shop", ignore=ignored)
    shutil.rmtree(project / "supply", ignore_errors=True)
    offers = tasks.read_offers(HERE / "offers.json")
    offers["parts"] = tasks.snapshot(offers["parts"], task)
    snapshot = project / "supply" / "jlcpcb" / f"{offers['date']}.json"
    snapshot.parent.mkdir(parents=True)
    snapshot.write_text(json.dumps(offers, ensure_ascii=False))
    for file, old, new in task.seed:
        text = (project / file).read_text()
        if text.count(old) != 1:
            raise SessionError(f"the seed of {task.name} does not fit {file}: {old!r}")
        (project / file).write_text(text.replace(old, new))
    for name, text in (("AGENTS.md", GUIDE.read_text() if GUIDE.is_file() else ""), ("CLAUDE.md", "@AGENTS.md\n")):
        if guide and text:
            (project / name).write_text(text)
        else:
            (project / name).unlink(missing_ok=True)
    return project


def played(command, cwd, log, limit):
    """Runs the agent; the seconds it took and whether it had to be stopped."""
    start = time.monotonic()
    with open(log / "said.jsonl", "w") as out, open(log / "errors.log", "w") as errors:
        process = subprocess.Popen(command, cwd=cwd, stdin=subprocess.DEVNULL, stdout=out, stderr=errors, start_new_session=True)
        try:
            code = process.wait(limit)
        except subprocess.TimeoutExpired:
            code = None
        finally:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.wait()
    return time.monotonic() - start, code


def locked(server, task):
    """The parts are chosen from the offers of the measure, so that the agent finds no reason in `ready` that is not its task's."""
    try:
        there = server.items("contexts")["contexts"]
    except SessionError:
        return  # Source that does not compile.
    for context in [c for c in task.contexts if c in there]:
        server.command("lock", "--context", context)
        server.settle()


def finished(server, task, log):
    """What a person does before an order: `zap lock` and `zap solve`, for every context the task is about."""
    there = server.items("contexts")["contexts"]
    said = []
    for context in task.contexts:
        if context in there:
            for step in ("lock", "solve"):
                code, text = server.command(step, "--context", context)
                said.append(f"$ zap {step} --context {context}\n{text}exit {code}\n")
                server.settle()
    (log / "finish.log").write_text("".join(said))


def other(server, context):
    code, text = server.command("ready", "--context", context, "--message-format", "json")
    ready = json.loads(text[text.index("{"):])
    code, text = server.command("q", "bom", "--context", context, "--json")
    bom = json.loads(text[text.index("{"):])["result"]["items"]
    return {"ready": ready["ready"], "blocks": [r["finding"]["code"] for r in ready["blocks"]], "bom": bom}


def judged(server, task, before, log):
    """Everything that is wrong with the design, and whether it could be ordered before the person did their part."""
    alone = server.settle()["ready"]
    finished(server, task, log)
    try:
        after = Design(server)
    except SessionError as error:
        return [f"there is no design: {error}"], alone
    after.other = {c: other(server, c) for c in task.contexts[1:] if c in after.contexts["contexts"]}
    wrong = list(task.check(before, after))
    if before and task.compared:
        wrong += moved(before, after, task.touches)
    wrong += [f"error {code}" for code in sorted(set(after.errors()))]
    if not after.ready["ready"]:
        wrong += [f"not ready: {r['what']}: {r['finding']['code']}" for r in after.ready["blocks"]] or ["not ready"]
    return wrong, alone


def calls_of(log):
    file = log / "calls.jsonl"
    return [json.loads(line) for line in file.read_text().splitlines()] if file.is_file() else []


def once(name, task, number, options, out):
    """One run: the row of it."""
    folder = out / name / task.name / str(number)
    work, log = folder / "work", folder / "log"
    work.mkdir(parents=True)
    log.mkdir()
    agent = agents.agents(task.name)[name]
    row = {"agent": name, "model": options.model, "task": task.name, "kind": task.kind, "run": number}
    server = None
    try:
        project = prepared(task, work, options.zap, not options.no_guide)
        server = Server(options.zap, project, folder / "state", log / "server.log")
        try:
            before = Design(server)
        except SessionError:
            before = None  # A task that starts from source that does not compile.
        locked(server, task)
        mcp = agents.server(agent, options.zap, project, server.address, server.token_for(name), log)
        command = agent.command(PROMPT.format(task=task.prompt), mcp, options.model)
        command = agents.sandboxed(agent, command, options.zap, work, project.name, log)
        seconds, code = played(command, project, log, options.limit)
        calls = calls_of(log)
        tools = [c for c in calls if "tool" in c]
        row |= {"seconds": round(seconds, 1), "exit": code, **agent.usage((log / "said.jsonl").read_text())}
        row |= {
            "calls": len(tools),
            "tools": dict(collections.Counter(c["tool"] for c in tools)),
            "refused": dict(collections.Counter(f"{c['tool']} {c['code']}" for c in tools if "code" in c)),
            "proposals": len(server.person.accepted),
            "not_accepted": server.person.refused,
        }
        if others := agents.strangers((log / "said.jsonl").read_text(), (log / "errors.log").read_text()):
            raise SessionError(f"the agent had other MCP servers: {', '.join(others)}")
        if not agent.scripted and not row["output"]:
            why = (log / "errors.log").read_text() or agents.last_words((log / "said.jsonl").read_text())
            raise SessionError(f"the agent did not work: {why[-600:]}")
        wrong, alone = judged(server, task, before, log)
        wrong += ["stopped at the time limit"] if code is None else []
        row |= {"passed": not wrong, "wrong": wrong, "ready_alone": alone}
    except Exception as error:  # A fault of the measure must not count against the agent, nor end the other runs.
        (log / "broken.log").write_text(traceback.format_exc())
        row |= {"broken": f"{type(error).__name__}: {error}"[:600]}
    finally:
        if server:
            server.close()
    return row


def middle(rows, key):
    values = [r[key] for r in rows if key in r]
    return statistics.median(values) if values else None


def thousands(value):
    return "" if value is None else f"{value / 1000:.0f}k"


def table(rows):
    """The runs as Markdown: per agent a line for every task, a sum, and what went wrong most often."""
    text = []
    for name in dict.fromkeys(r["agent"] for r in rows):
        mine = [r for r in rows if r["agent"] == name]
        good = [r for r in mine if "broken" not in r]
        model = next((r["model"] for r in mine if r.get("model")), None)
        text += [f"## {name}{f' ({model})' if model else ''}", "", "| Task | Kind | Passed | Time | Input | of it cached | Output | Calls | Refused |"]
        text += ["|---|---|---|---|---|---|---|---|---|"]
        for task in dict.fromkeys(r["task"] for r in mine):
            runs = [r for r in good if r["task"] == task]
            kind = next(r["kind"] for r in mine if r["task"] == task)
            if not runs:
                text.append(f"| `{task}` | {kind} | broken | | | | | | |")
                continue
            refused = statistics.median(sum(r["refused"].values()) for r in runs)
            text.append(
                f"| `{task}` | {kind} | {sum(r['passed'] for r in runs)} of {len(runs)} | {middle(runs, 'seconds'):.0f} s "
                f"| {thousands(middle(runs, 'input'))} | {thousands(middle(runs, 'cached'))} | {thousands(middle(runs, 'output'))} "
                f"| {middle(runs, 'calls'):.0f} | {refused:.0f} |"
            )
        if good:
            total = lambda key: sum(r.get(key, 0) for r in good)
            text.append(
                f"| all {len(good)} runs | | {sum(r['passed'] for r in good)} of {len(good)} | {total('seconds'):.0f} s | {thousands(total('input'))} "
                f"| {thousands(total('cached'))} | {thousands(total('output'))} | {total('calls')} | {sum(sum(r['refused'].values()) for r in good)} |"
            )
            if usd := total("usd"):
                text += ["", f"Cost as the agent states it: {usd:.2f} USD."]
        if broken := [r for r in mine if "broken" in r]:
            text += ["", f"{len(broken)} runs broke in the measure itself and count for nothing:"]
            text += [f"- `{r['task']}` {r['run']}: {r['broken'].splitlines()[0]}" for r in broken]
        for title, found in (
            ("What was wrong", collections.Counter((r["task"], w) for r in good for w in r["wrong"])),
            ("What was refused", collections.Counter(key for r in good for key, n in r["refused"].items() for _ in range(n))),
        ):
            if found:
                text += ["", f"{title}:", ""]
                text += [f"- {count} x {': '.join(what) if isinstance(what, tuple) else what}" for what, count in found.most_common(15)]
        text.append("")
    text.append("Time, tokens, calls: the median of the runs; the last line has the sums. Refused: calls the server answered with an error.")
    return "\n".join(text) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--agent", action="append", choices=agents.NAMES, help="repeatable")
    parser.add_argument("--tasks", default="", help="names with commas; all by default")
    parser.add_argument("--runs", type=int, default=1)
    parser.add_argument("--model", help="the model of the agent; its usual one by default")
    parser.add_argument("--limit", type=int, default=1200, help="seconds an agent has for a task")
    parser.add_argument("--no-guide", action="store_true", help="without AGENTS.md in the project, to see what it is worth")
    parser.add_argument("--zap", type=Path, default=REPO / "target" / "release" / "zap", help="a release build: the times count")
    parser.add_argument("--out", type=Path, help="tmp/agent-measure/<time> by default")
    parser.add_argument("--table", type=Path, metavar="DIR", help="only write the table of the run in DIR")
    parser.add_argument("--list", action="store_true", help="name the tasks")
    options = parser.parse_args()
    chosen = tasks.by_name([n for n in options.tasks.split(",") if n])
    if options.list:
        print("\n".join(f"{t.name:16} {t.kind:8} {t.start:12} {t.prompt}" for t in chosen))
        return 0
    if options.table:
        rows = [json.loads(line) for line in (options.table / "rows.jsonl").read_text().splitlines()]
    else:
        if not options.agent:
            parser.error("--agent is missing (`reference` costs nothing)")
        options.zap = options.zap.resolve()

        if not options.zap.is_file():
            parser.error(f"{options.zap} is missing: `cargo build --release -p zap --bin zap`")
        out = (options.out or REPO / "tmp" / "agent-measure" / datetime.now().strftime("%Y-%m-%d-%H%M%S")).resolve()
        out.mkdir(parents=True)
        options.table, rows = out, []
        # One at a time: runs beside each other would measure the machine.
        for name in dict.fromkeys(options.agent):
            for task in chosen:
                for number in range(1, options.runs + 1):
                    row = once(name, task, number, options, out)
                    rows.append(row)
                    with open(out / "rows.jsonl", "a") as file:
                        file.write(json.dumps(row, ensure_ascii=False) + "\n")
                    said = "broken: " + row["broken"].splitlines()[0] if "broken" in row else "passed" if row["passed"] else "; ".join(row["wrong"])
                    print(f"{name} {task.name} {number}: {row.get('seconds', 0):.0f} s, {row.get('calls', 0)} calls, {said}", flush=True)
    text = table(rows)
    (options.table / "table.md").write_text(text)
    print(f"\n{text}\n{options.table}")
    return 1 if any("broken" in r for r in rows) else 0


if __name__ == "__main__":
    sys.exit(main())
