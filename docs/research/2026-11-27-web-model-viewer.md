# Research: a 3D model viewer for STL and STEP in the web UI

Date: 2026-11-27. Status: research only; nothing is built yet.

## Question

Can the web UI show a part's STL or STEP file as a 3D model that the user can
turn to see all sides?

## Summary

- **STL:** yes, and it is easy. Use three.js with `STLLoader` and
  `OrbitControls` in a client-only Vue component.
- **STEP:** yes, in the browser, with
  [occt-import-js](https://npmjs.com/package/occt-import-js) (OpenCascade
  compiled to WebAssembly). Its output goes straight into three.js. Load it
  only for STEP files, because the WASM file is several MB.
- **Server-side STEP to mesh** in Rust is not reliable yet. For server
  thumbnails, use the part's STL when there is one.

## Current state of the web UI

- Nuxt 4 with Vue 3, built as static files (`nuxt generate`) and served by the
  API from `STARSTAR_WEB_DIR`.
- No 3D library is installed yet (`web/package.json` depends only on `nuxt`,
  `vue` and a font).
- Parts have files with roles (`crates/shared/src/parts.rs`): `.step`,
  `.stp`, `.stl`, `.f3d`, `.scad` and `.py` are `Source`; images are
  `Render`; `.3mf` is `Project3mf`; `.bgcode`/`.gcode` are `Slice`.
- Part files are listed by `web/app/components/PartFiles.vue`.

## STL viewer

Use [three.js](https://threejs.org) with these add-ons:

- `three/examples/jsm/loaders/STLLoader.js`: parses binary and ASCII STL.
- `three/examples/jsm/controls/OrbitControls.js`: drag to rotate, scroll to
  zoom, right-drag to pan.
- 3MF is also possible later with `3MFLoader.js`.

How to build it:

1. Add a `ModelViewer.vue` component inside `<ClientOnly>`, so it is not
   rendered during `nuxt generate`.
2. Import three.js with a dynamic `import()` so it is in its own chunk and
   only loads on pages that show a model.
3. Get the file with `fetch()` from the download link that `PartFiles.vue`
   already uses (`filesPath(file.id, 'download')`), as an `ArrayBuffer`,
   with the user's session.
4. Center the mesh, point the camera at its bounding box, and add a
   grid at Z = 0 the size of the printer bed (MK4: 250 x 210 mm, MINI:
   180 x 180 mm). That shows how large the part is.
5. Use Z-up to match the slicer and the printer
   (`camera.up.set(0, 0, 1)`).
6. Add buttons for standard views (top, front, side, isometric) and a button
   to reset the view.
7. Release the GPU memory (`geometry.dispose()`, `renderer.dispose()`) when
   the component is unmounted.

Limits: set a maximum file size for the viewer and check the triangle count
before rendering. A large STL can use a lot of memory on phones.

## STEP viewer

STEP describes exact surfaces (B-rep), not triangles. It must be tessellated
into a mesh before three.js can draw it.

### Option A: in the browser with occt-import-js (recommended)

- An Emscripten build of OpenCascade that reads BREP, STEP and IGES and
  returns meshes as JSON (positions, normals, indices, colors). Its output is
  designed for three.js.
- [Online 3D Viewer](https://3dviewer.net) and the Obsidian "STEP Viewer"
  plugin both use it with three.js.
- It ships as `occt-import-js.js` plus `occt-import-js.wasm`, and the JS file
  loads the WASM file at run time.
- License: LGPL-2.1. We load it as a separate, unmodified file, which meets the
  LGPL.
- Run it in a web worker so tessellating a large model does not freeze the
  page.
- Serve the `.js`, `.wasm` and any worker files from our own origin, and check
  that the paths are correct after `nuxt generate`. A reported failure
  ("Failed to load occt-import-js") was caused by a missing worker file.
- Content Security Policy: today the web UI pages only get
  `frame-ancestors 'none'` (`security_headers` in
  `crates/api/src/auth/mod.rs`), so WebAssembly is allowed. If we add a
  `script-src` later, it must include `'wasm-unsafe-eval'`. The part file
  download responses use `default-src 'none'; sandbox`. That only applies when
  the file is opened as a page, not when the viewer reads it with `fetch()`.

### Option B: on the server

Convert STEP to a mesh (STL or glTF) once, when the file is uploaded, and
store it with the part. The browser then only needs the STL viewer, and the
server thumbnail renderer gets a mesh too.

The Rust options are not dependable yet:

- [truck-stepio](https://docs.rs/truck-stepio) (now maintained as the
  [monstertruck](https://docs.rs/monstertruck) fork): its docs say STEP input
  is still incomplete.
- [foxtrot](https://github.com/formlabs/foxtrot) (Formlabs): a fast STEP
  parser and triangulator, which its author describes as experimental.
- [step2glb](https://github.com/vegarringdal/step2glb): a hand-written Part 21
  reader and tessellator with no OpenCascade.
- The [meshStep](https://cdn.jsdelivr.net/npm/meshstep@0.1.1/README.md) README
  says foxtrot is abandoned with incomplete NURBS support, and that truck
  twisted trimmed periodic faces in its tests. These are claims by a
  competing project and we have not verified them.

Running OpenCascade on the server (for example the same occt-import-js WASM
in a WASM runtime, or the CadQuery/OCP Python tools) works, but adds a large
dependency to the API image.

### Recommendation for STEP

1. Use Option A for the viewer.
2. For server thumbnails, render from the part's STL when it has one. Our
   parts often have both (for example `prints/cube-12mm/` has
   `cube-12mm.step` and `cube-12mm.stl`).
3. For parts that only have a STEP file, the browser viewer can save the
   canvas as a PNG and upload it to the part as a `render` file. Or it can
   send the tessellated mesh back to the API to use for thumbnails. Choose
   one of these when we design the feature.

## Proposed component

```text
web/app/components/ModelViewer.vue   three.js scene, OrbitControls, view buttons
web/app/composables/useModelLoader.ts   choose a loader by file extension
web/app/workers/occt.worker.ts   occt-import-js in a web worker (STEP only)
web/public/occt/occt-import-js.{js,wasm}   served from our origin
```

`PartFiles.vue` shows a "View in 3D" button for `.stl`, `.step` and `.stp`
files, and the part page shows the viewer in place of the static image when
the user selects that button.

Packages to add: `three` and `@types/three` (dev), and `occt-import-js` (its
files copied to `web/public/occt/` at build time).

## Open questions

- Show the model on the bed with the bed's real shape and logo, or only a grid?
- Show colors from STEP files (occt-import-js returns face colors), or one
  color for every part?
- Should the viewer also show G-code toolpaths? That is a separate, larger
  feature. PrusaSlicer's `libvgcode` is its viewer.

## Sources

- [occt-import-js on npm](https://npmjs.com/package/occt-import-js) and its
  [README](https://cdn.jsdelivr.net/npm/occt-import-js@0.0.23/README.md).
- [WordPress support thread about the missing worker file](https://wordpress.org/support/topic/error-while-using-stp-step-files/).
- [truck-stepio](https://docs.rs/truck-stepio), [monstertruck](https://docs.rs/monstertruck),
  [foxtrot](https://github.com/formlabs/foxtrot), [step2glb](https://github.com/vegarringdal/step2glb),
  [meshStep README](https://cdn.jsdelivr.net/npm/meshstep@0.1.1/README.md).
- [three.js](https://threejs.org).
