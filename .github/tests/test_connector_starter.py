"""Generate and inspect the contributor kit without registering a production connector."""

import ast
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[2] / "docs/templates/connector/new.py"


class ConnectorStarterTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def generate(self, name):
        return subprocess.run(
            [sys.executable, str(SCRIPT)], cwd=self.root, env={**os.environ, "NAME": name},
            text=True, capture_output=True, check=False,
        )

    def test_synthetic_kit_is_complete_and_stays_out_of_production(self):
        result = self.generate("example-savings")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual([p.name for p in self.root.iterdir()], ["connector-starters"])
        kit = self.root / "connector-starters/example-savings"
        sources = {
            "adapter/main.py": "create_app(",
            "adapter/test_main.py": "contract.SidecarAuthContract",
            "backend/sync.rs": "SidecarBank::ExampleSavings",
            "backend/import_test.rs": "EXAMPLE_SAVINGS_AUTH_URL",
            "frontend/Panel.tsx": 'provider="exampleSavings"',
            "frontend/Panel.test.tsx": "/example-savings/auth/complete",
            "README.md": "sync.exampleSavings",
        }
        for file, expected in sources.items():
            text = (kit / file).read_text(encoding="utf-8")
            self.assertIn(expected, text)
            self.assertNotRegex(text, r"@[a-z]+@")
            if file.endswith(".py"):
                ast.parse(text)
        self.assertIn("repeatable: false", (kit / "backend/sync.rs").read_text())

    def test_existing_work_is_never_overwritten(self):
        self.assertEqual(self.generate("demo").returncode, 0)
        note = self.root / "connector-starters/demo/README.md"
        note.write_text("work in progress", encoding="utf-8")
        self.assertNotEqual(self.generate("demo").returncode, 0)
        self.assertEqual(note.read_text(), "work in progress")

    def test_invalid_identifiers_cannot_create_files(self):
        for name in ("", "A", "two--parts", "1bad", "../outside", "a/b", "a" * 49):
            with self.subTest(name=name):
                self.assertNotEqual(self.generate(name).returncode, 0)
        self.assertEqual(list(self.root.iterdir()), [])

    def test_reserved_rust_names_are_rejected_before_writing_a_draft(self):
        for name in ("self", "super", "crate", "type", "async", "gen", "try"):
            with self.subTest(name=name):
                result = self.generate(name)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("Rust", result.stderr)
        self.assertEqual(list(self.root.iterdir()), [])
        self.assertEqual(self.generate("self-savings").returncode, 0)
