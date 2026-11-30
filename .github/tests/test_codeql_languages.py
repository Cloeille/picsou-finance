"""The CodeQL language selection of codeql.yml."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / ".github/scripts/codeql_languages.py"
WORKFLOW = ROOT / ".github/workflows/codeql.yml"
sys.path.insert(0, str(SCRIPT.parent))

import codeql_languages  # noqa: E402

ALL = codeql_languages.LANGUAGES


class CodeqlLanguagesTest(unittest.TestCase):
    def test_backend_rs_only_selects_rust(self):
        self.assertIn("rust", ALL)
        self.assertEqual(
            codeql_languages.languages(
                ["backend-rs/src/main.rs", "backend-rs/macros/src/lib.rs", "backend-rs/Cargo.toml"]
            ),
            ["rust"],
        )

    def test_backend_rs_subdirectories_select_their_own_languages(self):
        self.assertEqual(codeql_languages.languages(["backend-rs/scripts/migrations.py"]), ["python"])
        self.assertEqual(codeql_languages.languages(["backend-rs/contract/scenarios/auth.ts"]), ["javascript-typescript"])
        self.assertEqual(
            codeql_languages.languages(["backend-rs/src/main.rs", "backend-rs/scripts/migrations.py"]),
            ["rust", "python"],
        )

    def test_desktop_subdirectories_select_their_own_languages(self):
        self.assertEqual(codeql_languages.languages(["desktop/scripts/fetch_runtime.py"]), ["python"])
        self.assertEqual(codeql_languages.languages(["desktop/ui/index.html"]), ["javascript-typescript"])
        self.assertEqual(
            codeql_languages.languages(["desktop/src-tauri/src/main.rs", "desktop/src-tauri/icons/icon.icns"]),
            [],
        )
        self.assertEqual(
            codeql_languages.languages(["desktop/src-tauri/src/main.rs", "backend-rs/src/main.rs"]),
            ["rust"],
        )
        self.assertEqual(
            codeql_languages.languages(["desktop/src-tauri/src/main.rs", "desktop/scripts/fetch_runtime.py"]),
            ["python"],
        )

    def test_frontend_only(self):
        self.assertEqual(
            codeql_languages.languages(["frontend/src/a.ts", ".design-sync/x.json"]),
            ["javascript-typescript"],
        )

    def test_github_only_is_python_and_actions(self):
        self.assertEqual(
            codeql_languages.languages([".github/workflows/ci.yml", ".github/tests/test_codeql_languages.py"]),
            ["python", "actions"],
        )

    def test_codeql_self_changes_select_every_language(self):
        self.assertEqual(codeql_languages.languages([".github/workflows/codeql.yml"]), ALL)
        self.assertEqual(codeql_languages.languages([".github/scripts/codeql_languages.py"]), ALL)
        self.assertEqual(codeql_languages.languages(["docs/x.md", ".github/workflows/codeql.yml"]), ALL)
        self.assertEqual(codeql_languages.languages(["frontend/a.ts", ".github/scripts/codeql_languages.py"]), ALL)

    def test_docs_only_selects_nothing(self):
        self.assertEqual(codeql_languages.languages(["docs/a/b.png", "README.md", "CHANGELOG.md"]), [])

    def test_unmapped_file_selects_everything(self):
        self.assertEqual(codeql_languages.languages(["Makefile"]), ALL)
        self.assertEqual(codeql_languages.languages(["backend-rs/src/main.rs", "Makefile"]), ALL)

    def test_mixed(self):
        self.assertEqual(
            codeql_languages.languages(["backend-rs/src/main.rs", "services/x-auth/a.py", "frontend/a.ts", "docs/x.md"]),
            ["rust", "javascript-typescript", "python"],
        )

    def test_services_docker_charts_are_python(self):
        self.assertEqual(
            codeql_languages.languages(["services/x-auth/a.py", "docker/Dockerfile", "charts/picsou/Chart.yaml"]),
            ["python"],
        )

    def test_no_list_selects_everything(self):
        self.assertEqual(codeql_languages.languages(None), ALL)

    def run_script(self, **env):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out"
            full = {k: v for k, v in os.environ.items() if k not in ("ALL", "FILES")}
            full.update(env, GITHUB_OUTPUT=str(out))
            subprocess.run([sys.executable, str(SCRIPT)], env=full, check=True)
            return json.loads(out.read_text(encoding="utf-8").split("matrix=", 1)[1])

    def test_all_flag_and_missing_list_select_everything(self):
        every = [{"language": language, "build-mode": "none"} for language in ALL]
        self.assertEqual(self.run_script(ALL="true", FILES='["docs/a.md"]'), every)
        self.assertEqual(self.run_script(), every)

    def test_pull_request_files_are_filtered(self):
        self.assertEqual(
            self.run_script(FILES='["backend-rs/src/main.rs"]'),
            [{"language": "rust", "build-mode": "none"}],
        )
        self.assertEqual(
            self.run_script(FILES='["frontend/a.ts"]'),
            [{"language": "javascript-typescript", "build-mode": "none"}],
        )
        self.assertEqual(self.run_script(FILES='["desktop/src-tauri/src/main.rs"]'), [])
        self.assertEqual(self.run_script(FILES='["docs/a.md"]'), [])
        every = [{"language": language, "build-mode": "none"} for language in ALL]
        self.assertEqual(self.run_script(FILES='[".github/workflows/codeql.yml"]'), every)
        self.assertEqual(self.run_script(FILES='[".github/scripts/codeql_languages.py"]'), every)


class CodeqlWorkflowTest(unittest.TestCase):
    def test_push_trigger_drops_deleted_1_1_0_branch(self):
        workflow = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))
        triggers = workflow.get("on", workflow.get(True))
        self.assertEqual(triggers["push"]["branches"], ["main", "release/**"])

    def test_init_config_excludes_desktop_tauri_crate(self):
        workflow = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))
        init_step = next(
            step
            for step in workflow["jobs"]["analyze"]["steps"]
            if step.get("uses", "").startswith("github/codeql-action/init@")
        )
        config = yaml.safe_load(init_step["with"]["config"])
        self.assertIn("desktop/src-tauri/**", config["paths-ignore"])
        self.assertIn("backend-rs/tests/**", config["paths-ignore"])


if __name__ == "__main__":
    unittest.main()
