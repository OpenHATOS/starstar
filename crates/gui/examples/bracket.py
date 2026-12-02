# /// script
# requires-python = ">=3.10,<3.13"
# dependencies = ["cadquery"]
# ///
"""Run with uv run bracket.py, then open bracket.step in starstar-gui."""
from pathlib import Path

import cadquery as cq

base = cq.Workplane("XY").box(32, 20, 4)
post = cq.Workplane("XY").circle(4).extrude(15).translate((8, 0, 2))

# starstar-edit

assembly = cq.Assembly(name="bracket")
assembly.add(base, name="base")
assembly.add(post, name="post")

if __name__ == "__main__":
    out = Path(__file__).resolve().parent
    assembly.export(str(out / "bracket.step"))
    cq.exporters.export(assembly.toCompound(), str(out / "bracket.stl"))
