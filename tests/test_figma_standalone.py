from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts" / "figma-handoff"))

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from figma_api import USER_AGENT
from figma_native_probe import request
from figma_summary import build_summary


TOOL_DIR = Path(__file__).resolve().parents[1] / "scripts" / "figma-handoff"
CLI = TOOL_DIR / "figma-handoff.py"
LIVE_SMOKE = TOOL_DIR / "live_smoke.py"
ROOT = TOOL_DIR.parent.parent
NATIVE = ROOT / "target/debug/moru-figma-handoff-native"


def _load_cli_module():
    import importlib.util

    spec = importlib.util.spec_from_file_location("figma_handoff_cli", CLI)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"Cannot load {CLI}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class StandaloneCliTests(unittest.TestCase):
    @unittest.skipUnless(NATIVE.is_file(), "run cargo test first to build the standalone native CLI")
    def test_public_launcher_uses_native_validation_and_plan(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            python = root / "python3"
            python.write_text("#!/bin/sh\nexit 99\n", encoding="utf-8")
            python.chmod(0o700)
            env = {**os.environ, "PATH": f"{root}:/usr/bin:/bin"}
            args = ["--url", "https://www.figma.com/design/FILE/Example?node-id=1-2",
                    "--name", "Portable screen", "--dry-run"]
            reference = subprocess.run([sys.executable, str(CLI), *args], cwd=root, capture_output=True, check=True)
            native = subprocess.run([str(ROOT / "moru-figma-handoff"), "extract", *args], cwd=root, env=env,
                                    capture_output=True, check=True)
            self.assertEqual(reference.stdout, native.stdout)

            summary = root / "summary.json"
            summary.write_text('{"schemaVersion":0}', encoding="utf-8")
            reference = subprocess.run([sys.executable, str(TOOL_DIR / "figma_validate.py"), str(summary)],
                                       capture_output=True)
            native = subprocess.run([str(ROOT / "moru-figma-handoff"), "validate", str(summary)], env=env,
                                    capture_output=True)
            self.assertEqual((reference.returncode, reference.stdout, reference.stderr),
                             (native.returncode, native.stdout, native.stderr))

    @unittest.skipUnless(NATIVE.is_file(), "run cargo test first to build the standalone native CLI")
    def test_live_smoke_projection_matches_python_on_an_existing_bundle(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            (root / "summary").mkdir()
            (root / "frames").mkdir()
            (root / "frames/fixture.png").write_bytes(
                b"\x89PNG\r\n\x1a\n" + bytes(8) + (4).to_bytes(4, "big") + (3).to_bytes(4, "big")
            )
            summary = build_summary(
                file_key="fixture", start_node_id="1:2", source_url=None,
                node_documents={"1:2": {"id": "1:2", "name": "Frame", "type": "FRAME",
                                        "absoluteBoundingBox": {"x": 0, "y": 0, "width": 4, "height": 3}}},
                flow_edges=[], image_paths={"1:2": "frames/fixture.png"}, named_styles={},
                style_node_details={}, variables={}, file_styles={}, warnings=[],
            )
            (root / "summary/design-summary.json").write_text(json.dumps(summary), encoding="utf-8")
            reference = subprocess.run(
                [sys.executable, str(LIVE_SMOKE), "--moru-inspect-bundle", str(root), "1", "1.0"],
                capture_output=True, check=True,
            )
            native = request("figma-smoke-file-result", {
                "bundle_root": str(root), "quick": True, "scale": 1.0,
            }, str(LIVE_SMOKE))
            self.assertIsNotNone(native)
            self.assertEqual(json.loads(reference.stdout), native)

    def test_dry_run_works_from_an_unrelated_working_directory(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            result = subprocess.run(
                [
                    sys.executable,
                    str(CLI),
                    "--url",
                    "https://www.figma.com/design/FILE_KEY/Example?node-id=1-2",
                    "--name",
                    "Portable Screen",
                    "--dry-run",
                ],
                cwd=tmp,
                capture_output=True,
                text=True,
                check=False,
            )

            self.assertEqual(result.returncode, 0, result.stderr)
            plan = json.loads(result.stdout)
            self.assertEqual(plan["fileKey"], "FILE_KEY")
            self.assertEqual(plan["startNodeId"], "1:2")
            self.assertEqual(plan["maxFlowDepth"], 4)
            self.assertEqual(
                Path(plan["outputDir"]).resolve(),
                (Path(tmp) / ".figma-handoff-work" / "portable-screen").resolve(),
            )

    def test_dry_run_works_in_python_isolated_mode(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            result = subprocess.run(
                [
                    sys.executable,
                    "-I",
                    str(CLI),
                    "--url",
                    "https://www.figma.com/design/FILE_KEY/Example?node-id=1-2",
                    "--name",
                    "Isolated Screen",
                    "--dry-run",
                ],
                cwd=tmp,
                capture_output=True,
                text=True,
                check=False,
            )

            self.assertEqual(result.returncode, 0, result.stderr)
            plan = json.loads(result.stdout)
            self.assertEqual(plan["fileKey"], "FILE_KEY")
            self.assertEqual(plan["startNodeId"], "1:2")
            self.assertEqual(
                Path(plan["outputDir"]).resolve(),
                (Path(tmp) / ".figma-handoff-work" / "isolated-screen").resolve(),
            )

    def test_live_smoke_skips_without_a_token_or_default_team_url(self) -> None:
        env = os.environ.copy()
        env.pop("FIGMA_TOKEN", None)
        env.pop("FIGMA_SMOKE_URL", None)
        result = subprocess.run(
            [sys.executable, str(LIVE_SMOKE)],
            cwd=tempfile.gettempdir(),
            env=env,
            capture_output=True,
            text=True,
            check=False,
        )

        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("SKIP", result.stdout)

    def test_http_identity_is_moru_agent_os_owned(self) -> None:
        self.assertEqual(USER_AGENT, "moru-core-figma-handoff/1.0")

    def test_generated_paths_are_bundle_relative(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            bundle = Path(tmp) / "bundle"
            frame = bundle / "frames" / "screen.png"
            frame.parent.mkdir(parents=True)
            frame.write_bytes(b"png")

            result = _load_cli_module().FigmaHandoffCli.portable_paths(
                {"1:2": str(frame)}, bundle
            )

        self.assertEqual(result, {"1:2": "frames/screen.png"})

    def test_generated_paths_cannot_escape_the_bundle(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            bundle = Path(tmp) / "bundle"
            bundle.mkdir()
            outside = Path(tmp) / "outside.png"
            outside.write_bytes(b"png")

            with self.assertRaises(RuntimeError):
                _load_cli_module().FigmaHandoffCli.portable_paths(
                    {"1:2": str(outside)}, bundle
                )

    def test_dry_run_rejects_invalid_operational_bounds(self) -> None:
        cases = (
            ("--scale", "-1"),
            ("--timeout", "0"),
            ("--max-flow-depth", "-2"),
            ("--max-assets", "-5"),
        )
        for flag, value in cases:
            with self.subTest(flag=flag):
                result = subprocess.run(
                    [
                        sys.executable,
                        str(CLI),
                        "--file-key",
                        "FILE_KEY",
                        "--node-id",
                        "1:2",
                        flag,
                        value,
                        "--dry-run",
                    ],
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertEqual(result.returncode, 2)
                self.assertIn("ERROR:", result.stderr)

    def test_dry_run_plan_includes_every_operational_bound(self) -> None:
        result = subprocess.run(
            [
                sys.executable,
                str(CLI),
                "--file-key",
                "FILE_KEY",
                "--node-id",
                "1:2",
                "--timeout",
                "12",
                "--max-assets",
                "7",
                "--max-flow-depth",
                "0",
                "--dry-run",
            ],
            capture_output=True,
            text=True,
            check=False,
        )

        self.assertEqual(result.returncode, 0, result.stderr)
        plan = json.loads(result.stdout)
        self.assertEqual(plan["timeout"], 12)
        self.assertEqual(plan["maxAssets"], 7)
        self.assertEqual(plan["maxFlowDepth"], 0)


if __name__ == "__main__":
    unittest.main()
