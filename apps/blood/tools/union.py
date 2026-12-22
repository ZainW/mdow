"""Settles a conflict in workspace.blood's list of members: every member either side names, once."""
import re, sys

path = sys.argv[1]
members, default = open(path).read().split("    default:", 1)
if "<<<<<<<" in default:
    sys.exit("more than the members differ")
names = list(dict.fromkeys(re.findall(r'"([^"]+)"', members)))
lines = "".join(f'        "{name}",\n' for name in names)
open(path, "w").write(f"Workspace {{\n    members: [\n{lines}    ]\n    default:{default}")
