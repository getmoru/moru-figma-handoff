# Moru Figma Handoff

Export Figma frames, assets and implementation measurements into a bundle your team can share and validate. Requires Python 3.9+ and a shell on macOS or Linux.

## Download

Download `moru-figma-handoff-v0.1.0.tar.gz` and its checksum from [GitHub Releases](https://github.com/getmoru/moru-figma-handoff/releases/latest).

```sh
shasum -a 256 -c moru-figma-handoff-v0.1.0.tar.gz.sha256
tar -xzf moru-figma-handoff-v0.1.0.tar.gz
cd moru-figma-handoff-v0.1.0
./moru-figma-handoff --version
```

Keep the executable beside its extracted `scripts/` directory. Run it by its path from any working directory.

## Export and validate

```sh
./moru-figma-handoff extract --url '<FIGMA_URL_WITH_NODE_ID>' --name screen --dry-run
./moru-figma-handoff extract --url '<FIGMA_URL_WITH_NODE_ID>' --name screen --export-assets
./moru-figma-handoff validate .figma-handoff-work/screen/summary/design-summary.json
```

Dry runs and validation work offline without a token. Live extraction needs a Figma token with read access to the requested file. See [token setup and CLI options](scripts/figma-handoff/README.md#requirements-and-token-setup). Keep generated bundles local unless the design owner authorizes sharing.

Bundles contain an implementation JSON summary, Markdown overview, manifest, and available rendered frames and assets. See the [artifact schema](scripts/figma-handoff/docs/design-summary-schema.md) and [fidelity limits](scripts/figma-handoff/docs/fidelity-and-limits.md).

The optional [agent skill](skills/figma-handoff/SKILL.md) uses the downloaded CLI. Run `python3 -B -m unittest discover -s tests -p 'test_figma_*.py'` to verify a source checkout.

Releases use SemVer tags such as `v0.1.0`; each archive is built from the tagged commit. The initial release uses the standalone Python engine.
