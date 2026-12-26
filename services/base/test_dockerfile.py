"""Runtime compatibility contract for the shared sidecar dependency pins."""

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import threading
import unittest


class SharedBaseRuntimeTest(unittest.TestCase):
    def test_both_targets_keep_the_supported_python_runtime(self):
        dockerfile = Path(__file__).with_name("Dockerfile").read_text()
        stages = re.findall(r"^FROM (\S+) AS (\S+)$", dockerfile, re.MULTILINE)

        # For CPython 3.15, orjson (via camoufox) has only manylinux_2_39
        # wheels, which bookworm's glibc 2.36 cannot install, and PyYAML has
        # no wheel, so a source build lacks the CLoader camoufox imports.
        # A runtime bump needs dependency and multi-architecture build
        # validation first; .github/dependabot.yml ignores python >= 3.13.
        self.assertRegex(
            {name: image for image, name in stages}["python"],
            r"^python:3\.12-slim-bookworm@sha256:[0-9a-f]{64}$",
        )
        self.assertIn(("python", "chromium"), stages)

    def test_downloader_runs_on_the_builder_and_only_its_browsers_cross_stages(self):
        dockerfile = Path(__file__).with_name("Dockerfile").read_text()
        runtime = next(line.split()[1] for line in dockerfile.splitlines() if line.endswith(" AS python"))
        start = "FROM --platform=${BUILDPLATFORM:-linux} " + runtime + " AS chromium-download"
        self.assertIn(start, dockerfile)
        stage = dockerfile.split(start)[1].split("\nFROM ")[0]
        self.assertIn("ARG TARGETARCH", stage)
        self.assertIn("requirements-chromium.txt", stage)
        self.assertIn("libatomic1", stage)
        self.assertIn('arch="${TARGETARCH:-$(dpkg --print-architecture)}"', stage)
        self.assertIn('chromium_target.py platform "$arch"', stage)
        command = 'PLAYWRIGHT_HOST_PLATFORM_OVERRIDE="$platform" playwright install chromium-headless-shell'
        self.assertIn(command, stage)
        self.assertIn('chromium_target.py verify "$arch"', stage.split(command)[1])
        target = dockerfile.split("FROM python AS chromium")[1].split("\nFROM ")[0]
        self.assertIn("COPY --from=chromium-download /opt/playwright-browsers /opt/playwright-browsers", target)
        self.assertNotIn("playwright install", target)

    def test_chromium_target_installs_the_driver_node_runtime(self):
        # The Node.js binary in the Playwright driver (1.65.1 and later) links
        # libatomic.so.1, which the slim image lacks: without it the
        # `playwright` CLI and every launch exit with "error while loading
        # shared libraries".
        dockerfile = Path(__file__).with_name("Dockerfile").read_text()
        stages = dict(
            re.findall(r"^FROM \S+ AS (\S+)$\n(.*?)(?=^FROM |\Z)", dockerfile, re.MULTILINE | re.DOTALL)
        )
        self.assertRegex(stages["chromium"], r"apt-get install[^&]*\blibatomic1\b")

    def test_every_copied_requirements_file_exists_in_the_build_context(self):
        base_dir = Path(__file__).parent
        dockerfile = (base_dir / "Dockerfile").read_text(encoding="utf-8")
        sources = re.findall(r"^COPY\s+(\S*requirements\S*\.txt)\s+", dockerfile, re.MULTILINE)
        self.assertGreaterEqual(len(sources), 3)
        for src in sources:
            with self.subTest(src=src):
                self.assertTrue((base_dir / src).is_file(), f"Missing Dockerfile COPY source: {src}")

    def test_requirements_pins_opentelemetry_api_explicitly(self):
        # fastapi 0.165.0 requires opentelemetry-api>=1.44.0 with no upper bound;
        # opentelemetry-api 1.46.0 broke fastapi's _logs.get_logger() call on fresh
        # installs (desktop bundle and uncached Docker builds). Keep it pinned.
        requirements = Path(__file__).with_name("requirements.txt").read_text(encoding="utf-8")
        match = re.search(r"^opentelemetry-api==(\S+)$", requirements, re.MULTILINE)
        self.assertIsNotNone(match, "requirements.txt must pin opentelemetry-api explicitly")
        self.assertNotEqual(match.group(1), "1.46.0", "opentelemetry-api 1.46.0 breaks fastapi 0.165.0")

    def test_python_stage_healthcheck_probes_sidecar_port_and_bypasses_proxy(self):
        dockerfile = Path(__file__).with_name("Dockerfile").read_text(encoding="utf-8")
        stages = dict(
            re.findall(r"^FROM \S+ AS (\S+)$\n(.*?)(?=^FROM |\Z)", dockerfile, re.MULTILINE | re.DOTALL)
        )
        match = re.search(
            r"(?ms)^HEALTHCHECK\s+[^\n]*\\\n\s+CMD\s+(\[[^\n]+\])$",
            stages["python"],
        )
        self.assertIsNotNone(match, "python stage must define an exec-form HEALTHCHECK")
        cmd = json.loads(match.group(1))
        self.assertEqual(cmd[:-1], ["python", "-I", "-S", "-c"])
        self.assertIn("8001", cmd[-1])
        self.assertIn("SIDECAR_PORT", cmd[-1])

        status = {"code": 200}

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                code = status["code"] if self.path == "/health" else 404
                self.send_response(code)
                self.end_headers()
                self.wfile.write(b'{"status":"ok"}')

            def log_message(self, format, *args):
                pass

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        port = server.server_address[1]
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            env = {
                **os.environ,
                "SIDECAR_PORT": str(port),
                "HTTP_PROXY": "http://127.0.0.1:1",
                "http_proxy": "http://127.0.0.1:1",
            }
            ok = subprocess.run([sys.executable, *cmd[1:]], env=env, capture_output=True, text=True)
            self.assertEqual(ok.returncode, 0, ok.stderr)

            status["code"] = 503
            unhealthy = subprocess.run([sys.executable, *cmd[1:]], env=env, capture_output=True, text=True)
            self.assertNotEqual(unhealthy.returncode, 0)
        finally:
            server.shutdown()
            server.server_close()

        down = subprocess.run([sys.executable, *cmd[1:]], env=env, capture_output=True, text=True)
        self.assertNotEqual(down.returncode, 0)
