---
name: starstar-gui
description: Open a local STL or STEP model in the Starstar desktop preview for someone to inspect.
---

# Starstar desktop preview

Use `starstar-gui <MODEL>` with the local path to the file. Quote paths that contain spaces. The viewer needs a graphical desktop and runs locally without a server or sign-in. It stays running until the window closes. When opening a preview for someone to use, leave the window open.

```sh
starstar-gui "/path/to/model.stl"
starstar-gui "/path/to/part.step"
```

- Left-drag in the preview to orbit. Hold the scroll wheel and drag to pan. Scroll or pinch to zoom. With the preview focused, arrow keys orbit and **+** or **−** zoom.
- Select **Reset view** to fit and recenter the model.
- Saving the file refreshes the mesh while preserving the current rotation and zoom. If a reload fails, the previous mesh stays visible while the viewer waits for the next change.
- Open ASCII or binary STL and STEP parts or assemblies (`.step` or `.stp`), including KiCad PCB exports. The preview uses STEP component placements and embedded surface colors when present.
- **Incomplete STEP preview** means one or more faces could not be drawn. Hover over the notice for details.

## Editing models

Select a shape in **Objects** to change color, opacity or triangle wireframe. The checkbox beside its name controls visibility. These settings apply to the open view.

Enter the trusted Python generator path and select **Open / reload source**. For a CadQuery transform, place `# starstar-edit` on a line after the part is defined and before it is added to an assembly or exported. Expand **Transform**, enter the part’s Python variable, set its translation or Z rotation, and select **Insert transform in Python**. Review the code and select **Save and rebuild**. The GUI runs `uv run --script` in the script directory, falling back to `python3` if uv is unavailable. The script controls the STEP and STL output paths. Open the generated model to see subsequent rebuilds refresh automatically.

## Exit codes

- **0** means the preview closed successfully or an information flag printed its output.
- **1** means the window could not open or no mesh could be loaded.
- **2** means the arguments are invalid.

Run `starstar-gui --help` for the command syntax or `starstar-gui --skill` to print this guide. Both flags work without a graphical desktop.
