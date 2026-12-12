# starstar documentation

Index of reference material for the starstar 3D printer management system.

## Reference

- [PrusaLink OpenAPI spec](prusalink-openapi.yaml): the REST API that Prusa printers (MK4, MINI) expose on the local network. Authentication is HTTP Digest. Copied from the upstream [`prusa3d/Prusa-Link-Web`](https://github.com/prusa3d/Prusa-Link-Web/blob/master/spec/openapi.yaml) repository, which is licensed AGPLv3.
- [Grove Vision AI V2 + XIAO ESP32-C6](grove-vision-ai-v2.md): hardware specs, pinout, CSI camera compatibility, SSCMA AT protocol, flashing workflows, and 3D printer failure detection notes.

## Printer-initiated connections

- [Printers push to Starstar](printer-connect/README.md): wire protocol, OpenAPI spec, provisioning and the implementation guide for accepting data from printers instead of polling them.

## Design and plans

- [Printer enclosure sensor](superpowers/plans/2026-11-30-printer-sensor.md) covers bring-up, image delivery to Starstar, and the audio and vision experiment.

- [PostgreSQL and local container handoff](postgres-container-handoff.md): remaining database conversion, Compose, testing and deployment preparation.

- [Design spec](superpowers/specs/2026-11-26-printer-control-auth-mcp-design.md): printer control, built-in auth, MCP, web UI and the CLI skill.
- [Implementation plan](superpowers/plans/2026-11-26-printer-control-auth-mcp.md): how the work is split and sequenced.

## Research

- [Grove Vision AI V2, XIAO ESP32-S3, and Raspberry Pi camera](research/2026-11-30-printer-sensor-hardware.md) covers camera compatibility, wiring, serial throughput, and audio capture.

- [Native slicer characterization](research/2026-12-10-native-slicer-characterization.md): PrusaSlicer 2.9.7 is deterministic, so the Rust slicer can be tested for identical G-code; source map and bit-exactness hazards.
- [Slicer design](superpowers/specs/2026-12-10-starstar-slicer-design.md) and [milestone 0 plan](superpowers/plans/2026-12-10-slicer-conformance-harness.md); [slicer handoff](slicer-handoff.md) for dev agents; [interim plan (wiki)](https://github.com/OpenHATOS/starstar/wiki/Slicer-Plan-Interim-Slice-And-Thumbnails).
- [Conformance harness](../crates/slicer-conformance/README.md): expand the matrix, generate goldens, verify the reference, and check a candidate.
- [Rust slicing crate based on PrusaSlicer](research/2026-11-27-prusaslicer-rust-crate.md): what to copy from PrusaSlicer (profiles, bgcode, thumbnails) and what to keep running as the PrusaSlicer CLI.
- [3D model viewer for STL and STEP](research/2026-11-27-web-model-viewer.md): three.js for STL, occt-import-js for STEP, and server-side options.

## For agents and printing

- [Agent skill](../skills/starstar/SKILL.md): how an agent uses the CLI or MCP to print safely, with a [command reference](../skills/starstar/references/commands.md) and [MCP tool list](../skills/starstar/references/mcp.md).
- [12 mm test cube](../prints/cube-12mm/README.md): model, sliced G-code for MK4, MK4S and MINI.
