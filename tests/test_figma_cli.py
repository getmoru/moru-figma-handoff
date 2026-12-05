from __future__ import annotations

import contextlib
import io
import json
import os
import sys
import tempfile
import unittest
import urllib.error
from pathlib import Path
from unittest import mock


TOOL_DIR = Path(__file__).resolve().parents[1] / "scripts" / "figma-handoff"
sys.path.insert(0, str(TOOL_DIR))

from figma_cli import FigmaHandoffCli


class FigmaCliFailureTests(unittest.TestCase):
    def test_live_extract_uses_native_flow_and_metadata_and_still_writes_bundle(self) -> None:
        calls = []

        def request(client, mode, url, fields):
            calls.append(mode)
            if mode == "flow":
                self.assertEqual(fields["startNodeId"], "1:2")
                return {"flow": {
                    "raw": [{"nodes": {}}], "edges": [], "styles": {},
                    "warnings": ["fixture flow warning"],
                    "componentIndex": {"components": {}, "componentSets": {}},
                    "documents": {"1:2": {"id": "1:2", "type": "FRAME", "name": "Fixture",
                        "absoluteBoundingBox": {"x": 0, "y": 0, "width": 12, "height": 9}}},
                }}
            self.assertEqual(mode, "metadata")
            self.assertEqual(fields["knownNodeIds"], ["1:2"])
            return {"metadata": {
                "fills": None, "variables": {}, "styles": {}, "knownStyleNodeIds": ["1:2"],
                "styleDetails": {}, "warnings": ["fixture metadata warning"],
            }}

        with tempfile.TemporaryDirectory() as tmp, mock.patch.dict(os.environ, {
            "FIGMA_TOKEN": "synthetic-token", "MORU_FIGMA_USE_RUST_HTTP": "1", "MORU_LAUNCHER_BACKEND": "native",
        }), mock.patch("figma_api.standalone_binary", return_value=Path("/fixture/native")), mock.patch(
            "figma_api._request_native", autospec=True, side_effect=request
        ), contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            code = FigmaHandoffCli().run([
                "--file-key", "fixture", "--node-id", "1-2", "--name", "fixture", "--out", tmp, "--no-images",
            ])
            root = Path(tmp) / "fixture"
            summary = json.loads((root / "summary/design-summary.json").read_text())
            styles = json.loads((root / "raw/style-nodes.json").read_text())
        self.assertEqual(code, 0)
        self.assertEqual(calls, ["flow", "metadata"])
        self.assertEqual(styles["1:2"]["name"], "Fixture")
        self.assertEqual(summary["screens"][0]["id"], "1:2")
        self.assertIn("fixture flow warning", summary["warnings"])
        self.assertIn("fixture metadata warning", summary["warnings"])

    def test_failed_authenticated_fetch_reports_safe_cause(self) -> None:
        cases = (
            (
                urllib.error.HTTPError(
                    "https://api.figma.com/v1/files/FILE/nodes",
                    403,
                    "Forbidden",
                    {},
                    io.BytesIO(b"private-response-body"),
                ),
                "Figma API failed (403).",
            ),
            (
                urllib.error.URLError("private-network-detail"),
                "Figma API request failed (network error).",
            ),
        )
        for error, expected_cause in cases:
            with self.subTest(cause=expected_cause), tempfile.TemporaryDirectory() as temporary:
                stderr = io.StringIO()
                opener = mock.Mock()
                opener.open.side_effect = error
                with mock.patch.dict(os.environ, {"FIGMA_TOKEN": "synthetic-token"}), mock.patch(
                    "figma_api.urllib.request.build_opener", return_value=opener
                ), mock.patch("figma_api.time.sleep"), contextlib.redirect_stderr(stderr):
                    exit_code = FigmaHandoffCli().run([
                        "--url", "https://www.figma.com/design/FILE/Example?node-id=1-2",
                        "--out", temporary,
                        "--name", "failed-node",
                        "--max-flow-depth", "0",
                    ])

                self.assertEqual(exit_code, 1)
                self.assertIn(expected_cause, stderr.getvalue())
                self.assertIn("Figma start node 1:2 was not fetched", stderr.getvalue())
                for private_value in ("synthetic-token", "private-response-body", "private-network-detail"):
                    self.assertNotIn(private_value, stderr.getvalue())
                request = opener.open.call_args.args[0]
                self.assertEqual(request.full_url, "https://api.figma.com/v1/files/FILE/nodes?ids=1%3A2")
                self.assertEqual(request.get_header("X-figma-token"), "synthetic-token")
                raw_nodes = Path(temporary) / "failed-node" / "raw" / "nodes.json"
                self.assertEqual(json.loads(raw_nodes.read_text()), [])
                self.assertFalse((raw_nodes.parent.parent / "manifest.json").exists())


if __name__ == "__main__":
    unittest.main()
