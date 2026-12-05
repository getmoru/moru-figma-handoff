---
name: figma-handoff
description: Export authorized Figma frames as a local Moru handoff bundle or validate an existing design-summary.json. Use for design measurements, frame renders and asset handoff.
---

# Figma handoff

Use the installed command or the source checkout's launcher after building the Rust executable. See the [build and install instructions](https://github.com/getmoru/moru-figma-handoff#build-and-install).

Dry-run the supplied URL and node ID. Fetch the requested frames only and use the designated output directory or the local default. For live extraction, read the token from the environment. Never ask for its value in chat or pass it as a command argument.

Run `moru-figma-handoff validate <bundle>/summary/design-summary.json` offline. Use the JSON for exact measurements, the Markdown as an overview and the rendered frames for appearance. Report missing renders, asset warnings and visibility exclusions. Bundle validation does not verify the resulting UI.
