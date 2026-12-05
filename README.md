# Moru Figma Handoff

Export Figma frames, assets and implementation measurements into a bundle your team can share and validate.

## Build and install

```sh
cargo build --release --locked
install -m 755 target/release/moru-figma-handoff-native /path/to/bin/moru-figma-handoff
```

The executable contains all three commands and can be copied to a compatible
machine. From a source checkout, `./moru-figma-handoff` runs the compiled
executable. Building, installing and running it require no Python. The Rust
transport connects directly to approved HTTPS destinations without environment
proxies.

## Download

[GitHub Releases](https://github.com/getmoru/moru-figma-handoff/releases) lists
published archives. The initial `v0.1.0` archive uses the legacy Python launcher.
Build from this checkout to use the Rust-only CLI.

## Export and validate

```sh
./moru-figma-handoff extract --url '<FIGMA_URL_WITH_NODE_ID>' --name screen --dry-run
./moru-figma-handoff extract --url '<FIGMA_URL_WITH_NODE_ID>' --name screen --export-assets
./moru-figma-handoff validate .figma-handoff-work/screen/summary/design-summary.json
./moru-figma-handoff smoke --url '<FIGMA_URL_WITH_NODE_ID>' --quick
```

Dry runs and validation work offline without a token. Live extraction needs a Figma token with read access to the requested file. See [token setup and CLI options](scripts/figma-handoff/README.md#requirements-and-token-setup). Keep generated bundles local unless the design owner authorizes sharing.

Bundles contain an implementation JSON summary, Markdown overview, manifest, and available rendered frames and assets. See the [artifact schema](scripts/figma-handoff/docs/design-summary-schema.md) and [fidelity limits](scripts/figma-handoff/docs/fidelity-and-limits.md).

The optional [agent skill](skills/figma-handoff/SKILL.md) uses the installed CLI.
Run `cargo test --locked` for the Rust checks, including an offline installation
fixture with an empty executable search path. The Python reference suite is
optional and can be run with `python3 -B -m unittest discover -s tests -p 'test_figma_*.py'`.

Releases use SemVer tags such as `v0.1.0`. Each archive is built from the tagged commit.
