---
name: figma-handoff
description: Export authorized Figma frames as a local Moru handoff bundle or validate an existing design-summary.json. Use for design measurements, frame renders and asset handoff.
---

# Figma handoff

Use the installed command or the executable from an extracted [GitHub Release](https://github.com/getmoru/moru-figma-handoff/releases/latest). If neither is available, follow the [download instructions](https://github.com/getmoru/moru-figma-handoff#download) when authorized to download tools. Keep the executable beside its scripts.

Dry-run the supplied URL and node ID. Fetch the requested frames only and use the designated output directory or the local default. For live extraction, read the token from the environment. Never ask for its value in chat or pass it as a command argument.

Run `moru-figma-handoff validate <bundle>/summary/design-summary.json` offline. Use the JSON for exact measurements, the Markdown as an overview and the rendered frames for appearance. Report missing renders, asset warnings and visibility exclusions. Bundle validation does not verify the resulting UI.
