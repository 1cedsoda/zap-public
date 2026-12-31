"""The agent `reference`: plays the solution of a task over MCP. The agent `nothing` plays none.

    python3 scripted.py TASK|- COMMAND [ARG ..]
"""

import sys
import time

from session import Mcp
from tasks import by_name


def main():
    task, command = sys.argv[1], sys.argv[2:]
    mcp = Mcp(command)
    mcp.call("get_project")
    if task != "-":
        refused, said = mcp.call("edit_text", changes=by_name([task])[0].solution)
        if refused:
            print(f"edit_text was refused: {said}", file=sys.stderr)
            return 1
        while mcp.call("get_project")[1]["proposals"]:
            time.sleep(0.1)
    mcp.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
