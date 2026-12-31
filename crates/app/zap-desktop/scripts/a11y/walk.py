#!/usr/bin/env python3
"""Uses the desktop app by keyboard alone and reads it as a screen reader does, through AT-SPI.

Run inside session.sh:  session.sh <work dir> python3 walk.py <app binary> <project dir> <output dir>
Writes tree-*.txt (what a screen reader sees), walk.txt (each step with what had the focus) and screenshots.
Exits with 1 if a step failed.
"""
import os
import shutil
import subprocess
import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi

# xdotool finds the F-keys on a level that adds Alt; their X keycodes work.
KEYCODES = {"F2": "68", "F6": "72", "F7": "73"}

binary, project, out = sys.argv[1:4]
os.makedirs(out, exist_ok=True)
copy = os.path.join(out, "project")
shutil.rmtree(copy, ignore_errors=True)
shutil.copytree(project, copy)
log = open(os.path.join(out, "walk.txt"), "w")
failed = 0


def say(line):
    print(line, flush=True)
    log.write(line + "\n")
    log.flush()


def find_app():
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if app and "zap" in (app.get_name() or "").lower():
            return app
    return None


def nodes(root):
    """Every node with its depth; a node that goes away while reading is skipped."""
    stack = [(root, 0)]
    while stack:
        node, depth = stack.pop()
        try:
            yield node, depth
            children = [node.get_child_at_index(i) for i in range(node.get_child_count())]
        except gi.repository.GLib.Error:
            continue
        stack.extend((c, depth + 1) for c in reversed(children) if c)


def states(node):
    return {s.value_nick for s in node.get_state_set().get_states()}


def text(node):
    return f"{node.get_role_name()} {node.get_name()!r}"


def focused():
    for node, _ in nodes(app):
        try:
            if "focused" in states(node):
                return text(node)
        except gi.repository.GLib.Error:
            continue
    return "nothing"


def names():
    found = []
    for node, _ in nodes(app):
        try:
            found.append(text(node))
        except gi.repository.GLib.Error:
            continue
    return found


def key(*keys):
    for k in keys:
        subprocess.run(["xdotool", "key", *("+".join(KEYCODES.get(p, p) for p in k.split("+")).split())])
        time.sleep(0.15)


def typed(words):
    subprocess.run(["xdotool", "type", "--delay", "40", words])
    time.sleep(0.3)


def until(what, seconds=8.0):
    end = time.time() + seconds
    while True:
        value = what()
        if value or time.time() > end:
            return value
        time.sleep(0.2)


def check(step, what, seconds=8.0):
    global failed
    ok = bool(until(what, seconds))
    failed += not ok
    say(f"{'ok  ' if ok else 'FAIL'} {step}  [{focused()}]")


def on(*parts):
    return lambda: all(p in focused() for p in parts)


def there(part):
    return lambda: any(part in n for n in names())


def shot(name):
    size = os.environ.get("SCREEN", "1400x900")
    path = os.path.join(out, name)
    subprocess.run(
        ["ffmpeg", "-loglevel", "error", "-y", "-f", "x11grab", "-video_size", size]
        + ["-i", os.environ["DISPLAY"] + "+0,0", "-frames:v", "1", path]
    )


def to(part, step="F6", limit=8):
    """Presses `step` until what has the focus contains `part`."""
    for _ in range(limit):
        if part in focused():
            return True
        key(step)
        time.sleep(0.3)
    return part in focused()


def write_tree(name):
    """Writes the whole tree; returns the roles of the nodes that take the focus and have no name."""
    unnamed = []
    kept = {"focused", "focusable", "selected", "checked", "expanded", "pressed"}
    with open(os.path.join(out, name), "w") as tree:
        for node, depth in nodes(app):
            held = sorted(states(node) & kept)
            tree.write(f"{'  ' * depth}{text(node)} {' '.join(held)} | {node.get_description()}\n")
            if "focusable" in held and not node.get_name():
                unnamed.append(node.get_role_name())
    return unnamed


with open(os.path.join(out, "app.log"), "w") as app_log:
    process = subprocess.Popen(
        [binary, copy, "--listen", "127.0.0.1:0"],
        stdout=app_log,
        stderr=subprocess.STDOUT,
        env={**os.environ, "RUST_BACKTRACE": "1"},
    )
try:
    Atspi.init()
    app = until(find_app, 30)
    if not app:
        sys.exit("the app is not on the accessibility bus")
    window = until(
        lambda: subprocess.run(
            ["xdotool", "search", "--name", "ZapDesigner"], capture_output=True, text=True
        ).stdout.split(),
        20,
    )
    subprocess.run(["xdotool", "windowfocus", window[0]])
    until(there("revision"), 20)
    time.sleep(2)

    say("# Start")
    check("the schematic canvas has the focus", on("canvas 'Schematic canvas'"))

    say("# F6 goes through the regions")
    seen = []
    for _ in range(5):
        key("F6")
        time.sleep(0.4)
        seen.append(focused())
    for part in ["Schematic canvas", "Inspector", "toggle button 'Project'", "toggle button 'Schematic'"]:
        check(f"reached {part}", lambda: any(part in s for s in seen))
    say("     " + " -> ".join(seen))

    say("# Tools")
    check("back in the toolbar", lambda: to("toggle button 'Schematic'"))
    key("Right")
    check("right goes to the next tool", on("toggle button 'Board'"))
    key("Return")
    check("enter shows the board", there("canvas 'Board canvas'"))
    key("alt+1")
    check("alt-1 shows the schematic", there("canvas 'Schematic canvas'"))

    say("# Canvas")
    check("F6 reaches the canvas", lambda: to("Schematic canvas"))
    for name in ["tool bar 'View tools'", "tool bar 'Pointer tools'", "toggle button 'Draw Wires"]:
        check(f"named: {name}", there(name))
    key("bracketright")
    check("] takes the crosshair to a part and says it", there("'part "))
    key("space")
    check("space selects it, the inspector shows it", there("'Inspector: Instance"))
    check("and it is announced", there("'selected "))
    shot("canvas.png")
    key("g")
    check("g takes hold of it", there("'Holding"))
    key("Right", "Right", "Right")
    key("Return")
    check("enter drops it three steps further", there("'Dropped'"))
    # One edit is more than one revision when the solvers pin something after it.
    check("which is an edit", lambda: there("'revision ")() and not there("'revision 0'")(), 60)
    key("Menu")
    check("the menu key opens its menu", on("menu item"))
    key("Escape")
    check("escape gives the canvas the focus back", on("Schematic canvas"))

    say("# Project")
    key("ctrl+shift+e")
    check("the tree has the focus", on("Project files"))
    key("End")
    check("arrows go through the files", lambda: to("tree item 'README.md'", "Up", 30))
    check("without opening them", lambda: not there("page tab 'README.md")())
    key("Return")
    check("enter opens the file", there("page tab 'README.md"))

    say("# Outline")
    key("ctrl+shift+o")
    check("the tree has the focus", lambda: "Design outline" in focused() or "tree item" in focused())
    key("Home", "Down", "Down")
    check("arrows select in the design", on("tree item"))
    check("the inspector follows", there("'Inspector: "))

    say("# Search")
    key("ctrl+shift+f")
    check("the search field has the focus", on("Search in the project"))
    typed("Rp2040")
    check("the number of lines is announced", there(" line"))
    key("Tab", "Down")
    check("the lines found", on("list item", "Rp2040"))
    key("Return")
    check("enter goes to the source", on("main"))
    shot("search.png")

    def strip(panel):
        """Opens a panel from the status bar."""
        check(f"F6 and tab reach the button {panel}", lambda: to("toggle button 'Project'") and to(f"toggle button '{panel}'", "Tab", 24))
        key("Return")

    say("# Library")
    strip("Library")
    check("the filter has the focus", on("Filter the library"))
    typed("resistor")
    key("Tab", "Down")
    check("the components", on("list item"))
    key("Return")
    check("enter opens the insert dialog", there("dialog 'Insert part'"))
    shot("library.png")
    key("Escape")
    check("escape closes it", lambda: "dialog 'Insert part'" not in names())

    say("# Inspector")
    key("ctrl+shift+o", "Home")
    check("mcu selected in the outline", lambda: to("tree item 'mcu'", "Down", 60))
    check("the inspector is named after it", there("tree 'Inspector: Instance mcu'"))
    check("F6 reaches the inspector", lambda: to("tree item 'Designator: "))
    key("End")
    check("end goes to its last value", on("tree item"))
    check("up to the position", lambda: to("tree item 'X:", "Up", 12))
    key("Return")
    check("enter edits the value", on("X of mcu"))
    key("ctrl+a")
    typed("36mm")
    key("Return")
    check("enter commits it", there("tree item 'X: 36mm'"))
    check("the field keeps the keyboard", on("X of mcu"))
    key("Escape")
    check("escape goes back to the rows", on("tree item 'X:"))
    check("up to a port", lambda: to("tree item 'xin", "Up", 90))
    key("Right")
    check("right opens it", there("tree item 'Net: "))
    check("down to its net", lambda: to("tree item 'Net: ", "Down", 20))
    key("ctrl+shift+o", "Home")
    check("bar selected in the outline", lambda: to("tree item 'bar'", "Down", 60))
    check("the inspector follows to bar", there("tree 'Inspector: Instance bar'"))
    check("F6 reaches its rows", lambda: to("tree item 'Path: "))
    check("down to a result", lambda: to("tree item 'i_total", "Down", 60))
    key("Return")
    # The editor server lays the board out again after the move, which takes a debug build a while.
    check("enter shows how it got its value", there("tree item 'Could be: "), 90)
    shot("inspector.png")
    unnamed = write_tree("tree-inspector.txt")

    say("# Findings")
    key("ctrl+shift+m")
    check("the list has the focus", on("list item"))
    key("Return")
    check("enter shows the place in the source", there("page tab 'main.zap'"))
    shot("findings.png")

    say("# Findings as a table")
    key("ctrl+shift+p")
    typed("findings as a table")
    key("Return")
    check("the palette opens it", there("page tab 'Findings'"))
    check("F6 reaches the table", lambda: to("table 'Findings'", "F6", 10))
    key("Down")
    check("down goes to a row", on("row"))
    shot("findings-table.png")

    say("# A file as a form")
    key("ctrl+shift+e")
    key("End")
    check("the last file is zap.toml", on("tree item 'zap.toml'"))
    key("Return")
    check("enter opens its form", there("'zap.toml'"))
    check("F6 reaches the form", lambda: to("form 'zap.toml'", "F6", 10))
    check("tab reaches a section", lambda: to("button 'package, ", "Tab", 12))
    before = len(names())
    key("Return")
    check("enter opens or closes it", lambda: len(names()) != before)
    key("Return")
    check("and back", lambda: len(names()) == before)
    check("tab reaches a field", lambda: to("entry '", "Tab", 40))
    shot("form.png")
    unnamed += write_tree("tree-form.txt")

    say("# Layers")
    strip("Layers")
    check("the layers have the focus", on("list item", "shown"))
    key("Return")
    check("enter hides the layer", on("hidden"))
    shot("layers.png")
    key("Return")
    check("and shows it", on("shown"))

    say("# Session")
    strip("Session")
    check("the log has the focus", on("Log"))
    key("Down")
    check("its lines", on("list item"))

    say("# Palette")
    key("ctrl+shift+p")
    check("the palette has the focus", lambda: "dialog" in " ".join(names()) and "nothing" != focused())
    key("Escape")
    check("escape gives the focus back", on("list item"))

    say("# Names")
    unnamed += write_tree("tree-session.txt")
    check(f"everything that takes the focus has a name {unnamed}", lambda: not unnamed)
    for name in ["tool bar 'Tools'", "landmark 'Session'", "button 'Undo'"]:
        check(f"named: {name}", there(name))
    check("the app still runs", lambda: process.poll() is None)
finally:
    process.terminate()
    process.wait()
    shutil.rmtree(copy, ignore_errors=True)
say(f"{failed} failed")
sys.exit(1 if failed else 0)
