"""What a check reads of a design: the answers of the session's queries, never a word of the agent."""

import math
import re
import tomllib

SCALE = {"p": 1e-12, "n": 1e-9, "µ": 1e-6, "u": 1e-6, "m": 1e-3, "": 1.0, "k": 1e3, "M": 1e6, "G": 1e9}


def number(text):
    """The nominal value of `2.2kΩ ± 1%` or `900nF .. 1.1µF (nominal 1µF)` in base units; `None` for anything else."""
    if text is None:
        return None
    text = found[1] if (found := re.search(r"nominal ([^)]+)\)", text)) else text
    found = re.match(r"\s*(?:[<>]=\s*)?(-?[\d.]+)\s*([pnµumkMG]?)(?:Ω|F|H|Hz|V|A|W)\b", text)
    return float(found[1]) * SCALE[found[2]] if found else None


class Design:
    """The design in the session of `server` as it is now."""

    def __init__(self, server):
        self.ready = server.settle()
        self.parts = {i["path"]: i for i in server.items("instances")}
        self.nets = {n["name"]: set(n["pins"]) for n in server.items("nets")}
        self.bom = server.items("bom")
        self.places = {p["path"]: p for p in server.items("positions")}
        self.findings = server.items("findings")["findings"]
        self.contexts = server.items("contexts")
        self.lock = server.project / "zap.lock"

    def of(self, component):
        """The paths of the parts that are a `component`."""
        return sorted(p for p, i in self.parts.items() if i["component"] == component)

    def param(self, path, name):
        return self.parts.get(path, {}).get("params", {}).get(name)

    def value(self, path):
        return number(self.param(path, "value"))

    def net(self, pin):
        """The name of the net on `pin` (or with that name); `None` when nothing is there."""
        return pin if pin in self.nets else next((n for n, pins in self.nets.items() if pin in pins), None)

    def joined(self, *pins):
        """Whether all pins are on one net. A net's name counts as a pin of it."""
        nets = {self.net(p) for p in pins}
        return len(nets) == 1 and None not in nets

    def between(self, component, a, b):
        """The parts with two ends that lie between the nets of `a` and `b`."""
        ends = {self.net(a), self.net(b)}
        return [p for p in self.of(component) if None not in ends and {self.net(f"{p}.a"), self.net(f"{p}.b")} == ends]

    def at(self, path):
        """Where the part lies, in millimeters."""
        place = self.places.get(path)
        return place and (place["x_nm"] / 1e6, place["y_nm"] / 1e6)

    def apart(self, a, b):
        a, b = self.at(a), self.at(b)
        return math.dist(a, b) if a and b else math.inf

    def errors(self):
        return [f["code"] for f in self.findings if f["severity"] == "error"]

    def tracks(self):
        """The routes that are pinned: `a -> b` with the widths of the pieces, in millimeters."""
        found = {}
        for file in sorted((self.lock / "route").glob("*.toml")):
            for pinned in tomllib.loads(file.read_text()).get("pinned", []):
                for name, item in pinned.get("items", {}).items():
                    widths = [float(w) for piece in item.get("result", []) for w in re.findall(r"^L\d+: ([\d.]+) ", piece)]
                    found[name] = widths
        return found


def moved(before, after, but=()):
    """What changed of the parts and wires the task did not ask about. `but` names the parts it did ask about; new parts are free."""
    mine = lambda path: any(path == b or path.startswith((f"{b}[", f"{b}.")) for b in but)
    said = []
    for path, part in before.parts.items():
        if mine(path):
            continue
        now = after.parts.get(path)
        if now is None:
            said.append(f"`{path}` is gone")
        elif (now["component"], now["params"]) != (part["component"], part["params"]):
            said.append(f"`{path}` is another part")
    old = {pin for pins in before.nets.values() for pin in pins if not mine(pin)}
    group = lambda design: {frozenset(kept) for pins in design.nets.values() if len(kept := pins & old) > 1}
    if group(before) != group(after):
        said.append("wires were changed that nobody asked about")
    return said
