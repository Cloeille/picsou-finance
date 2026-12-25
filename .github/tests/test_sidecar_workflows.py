"""Regression checks for published sidecar and image-test workflow coverage."""

import ast
from collections import Counter
from functools import cache
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tempfile
import unittest

import yaml


ROOT = Path(__file__).resolve().parents[2]
DOCKER_WORKFLOW = ROOT / ".github/workflows/docker.yml"
NIGHTLY_WORKFLOW = ROOT / ".github/workflows/nightly.yml"
CI_WORKFLOW = ROOT / ".github/workflows/ci.yml"
CODEQL_WORKFLOW = ROOT / ".github/workflows/codeql.yml"
APP_DOCKERFILE = ROOT / "docker/Dockerfile"
DOCKER_COMPOSE = ROOT / "docker/docker-compose.yml"
SQLITE_COMPOSE = ROOT / "docker/compose.sqlite.yml"
SIDECAR_URLS = ROOT / "backend-rs/src/sidecars.tsv"
BACKEND_CONFIG = ROOT / "backend-rs/src/config.rs"
BASE_DOCKERFILE = "services/base/Dockerfile"


# These fixtures are read-only for a test run. Keep one parse per workflow and one
# dry run per image, even when several independent assertions inspect the same job.
@cache
def _load(path):
    with path.open(encoding="utf-8") as workflow:
        return yaml.safe_load(workflow)


def _expand(run):
    """A step's commands, with each `make` line replaced by what the target runs."""
    lines = []
    for line in run.splitlines():
        if line.startswith("make ") and "${{" not in line:
            line = subprocess.run(
                ["make", "-n", "--no-print-directory", "-C", str(ROOT), *shlex.split(line)[1:]],
                capture_output=True, text=True, check=True,
            ).stdout
        lines.append(line)
    return "\n".join(lines)


def _run_commands(job):
    return "\n".join(_expand(step.get("run", "")) for step in job.get("steps", []))


# GitHub's runners have bash 5; macOS ships bash 3.2, which lacks ${VAR,,}.
BASH_HAS_CASE_EXPANSION = subprocess.run(
    ["bash", "-c", 'x=A; test "${x,,}" = a'], capture_output=True,
).returncode == 0

SIDECARS_SCRIPT = ROOT / ".github/scripts/sidecars.py"
# The reference connector of the external connector contract (sidecars.py REFERENCE_ONLY).
REFERENCE = "example-auth"


def _sidecars(*args, env=None):
    result = subprocess.run(
        [sys.executable, str(SIDECARS_SCRIPT), *args],
        capture_output=True, text=True, check=True, env={**os.environ, **(env or {})},
    )
    return result.stdout


def _sidecars_module():
    import importlib.util
    spec = importlib.util.spec_from_file_location("sidecars", SIDECARS_SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@cache
def _inventory():
    return json.loads(_sidecars())


@cache
def _batches():
    with tempfile.NamedTemporaryFile(mode="r") as output:
        _sidecars("--select", env={"ALL": "true", "FILES": "[]", "GITHUB_OUTPUT": output.name})
        return json.loads(dict(line.rstrip("\n").split("=", 1) for line in output)["matrix"])


def _legs(batches):
    return [{**batch, "service": service} for batch in batches for service in batch["services"]]


def _run_batch(batch, fail=""):
    """Run the workflow loop with a recording make, including its exit status."""
    steps = _load(CI_WORKFLOW)["jobs"]["sidecar"]["steps"]
    step = next(s for s in steps if "make test-sidecar" in s.get("run", ""))
    values = {"${{ join(matrix.services, ' ') }}": " ".join(batch["services"]), "${{ matrix.arch }}": batch["arch"]}
    env = {key: values[value] for key, value in step["env"].items()}
    return subprocess.run(
        ["bash", "-eo", "pipefail", "-c",
         'make() { echo "make $*"; [[ "$2" != "SIDECAR=$FAIL" ]]; }\n' + step["run"]],
        env={**os.environ, **env, "FAIL": fail},
        text=True, capture_output=True,
    )


@cache
def _sidecar_steps(service, arch="x86_64"):
    """Keep all job commands, but expand only the make call for this service."""
    batch = next(b for b in _batches() if service in b["services"] and b["arch"] == arch)
    result = _run_batch(batch)
    result.check_returncode()
    command = next(line for line in result.stdout.splitlines()
                   if line.startswith("make ") and f"SIDECAR={service}" in line.split())
    return _run_commands(_load(CI_WORKFLOW)["jobs"]["sidecar"]) + "\n" + _expand(command)


class SidecarWorkflowInventoryTest(unittest.TestCase):
    def run_publish_versions(self, ref_type, ref_name, sha, tags=()):
        workflow = _load(DOCKER_WORKFLOW)
        step = next(step for step in workflow["jobs"]["base"]["steps"] if step.get("id") == "versions")
        with tempfile.NamedTemporaryFile() as output, tempfile.TemporaryDirectory() as bin_dir:
            git = Path(bin_dir) / "git"
            listing = "".join(f"{tag}\\n" for tag in tags)
            git.write_text(
                "#!/bin/sh\n"
                f"[ \"$*\" = 'tag --list' ] && printf '{listing}' && exit 0\n"
                "exit 93\n",
                encoding="utf-8",
            )
            git.chmod(0o755)
            result = subprocess.run(
                ["bash", "--noprofile", "--norc", "-e", "-o", "pipefail", "-c", step["run"]],
                env={
                    **os.environ,
                    "PATH": f"{bin_dir}{os.pathsep}{os.environ['PATH']}",
                    "GITHUB_REF_TYPE": ref_type,
                    "GITHUB_REF_NAME": ref_name,
                    "GITHUB_SHA": sha,
                    "GITHUB_OUTPUT": output.name,
                },
                capture_output=True,
                text=True,
            )
            output.seek(0)
            values = dict(line.decode().rstrip().split("=", 1) for line in output)
        self.assertEqual(result.returncode, 0, result.stderr)
        return values

    def run_chart_version(self, release_version, *, command_directory=None):
        workflow = _load(DOCKER_WORKFLOW)
        step = next(step for step in workflow["jobs"]["chart"]["steps"] if step.get("id") == "version")
        with tempfile.NamedTemporaryFile() as output:
            result = subprocess.run(
                ["bash", "--noprofile", "--norc", "-e", "-o", "pipefail", "-c", step["run"]],
                cwd=ROOT,
                env={
                    **os.environ,
                    "PATH": (
                        f"{command_directory}{os.pathsep}{os.environ['PATH']}"
                        if command_directory else os.environ["PATH"]
                    ),
                    "RELEASE_VERSION": release_version,
                    "IMAGE_TAG": "sha-0123456",
                    "GITHUB_OUTPUT": output.name,
                },
                capture_output=True,
                text=True,
            )
            output.seek(0)
            values = dict(line.decode().rstrip().split("=", 1) for line in output)
        self.assertEqual(result.returncode, 0, result.stderr)
        return values

    def test_ci_pins_the_workflow_yaml_dependency(self):
        workflow = _load(CI_WORKFLOW)
        commands = _run_commands(workflow["jobs"]["workflow-inventory"])

        self.assertIn("python -m pip install PyYAML==6.0.3", commands)

    def test_the_changes_job_runs_the_docs_checks(self):
        # A docs-only change selects no job, so workflow-inventory never sees it.
        commands = _run_commands(_load(CI_WORKFLOW)["jobs"]["changes"])
        conventions = (ROOT / ".github/tests/test_repo_conventions.py").read_text(encoding="utf-8")

        self.assertIn("-s .github/tests -p test_repo_conventions.py -k DocsTest", commands)
        self.assertRegex(conventions, r"(?m)^class DocsTest\(")  # `-k` matching nothing would pass

    def test_application_yml_is_the_only_place_sidecar_urls_are_set(self):
        for path in (DOCKER_COMPOSE, SQLITE_COMPOSE, ROOT / ".env.example",
                     ROOT / "docker/.env.example"):
            with self.subTest(path=path.relative_to(ROOT)):
                self.assertNotRegex(path.read_text(encoding="utf-8"), r"(?m)^[^#]*_AUTH_URL")

    def test_connectors_are_opt_in_through_compose_profiles(self):
        services = _load(DOCKER_COMPOSE)["services"]
        sidecars = sorted(name for name in services if name.endswith("-auth"))
        self.assertEqual(sorted(services["app"]["depends_on"]), ["data-permissions", "db"])
        for name in sidecars:
            with self.subTest(sidecar=name):
                self.assertEqual(services[name]["profiles"], [name.removesuffix("-auth"), "all-connectors"])

    def test_the_sidecar_key_is_optional_in_compose(self):
        # Compose interpolates services outside the active profiles too, so `:?` on any
        # sidecar would make the key mandatory for an install without connectors. The
        # backend and each sidecar refuse a blank key themselves.
        for path in (DOCKER_COMPOSE, SQLITE_COMPOSE):
            with self.subTest(compose_file=path.relative_to(ROOT)):
                compose = path.read_text(encoding="utf-8")
                self.assertNotIn("${APP_SIDECAR_API_KEY:?", compose)
                services = _load(path)["services"]
                for name in ["app", *(n for n in services if n.endswith("-auth"))]:
                    with self.subTest(service=name):
                        self.assertEqual(services[name]["environment"]["APP_SIDECAR_API_KEY"], "${APP_SIDECAR_API_KEY:-}")

    def test_sqlite_compose_wires_every_non_native_browser_sidecar_behind_profiles(self):
        # The app runs only the pure-HTTP connectors of NATIVE_SIDECAR_SERVICES by itself.
        # Every browser-based connector (Chromium and Camoufox, including tr-auth) must be defined
        # identically to docker-compose.yml behind its opt-in profile so SQLite installs can sync it.
        config_text = BACKEND_CONFIG.read_text(encoding="utf-8")
        match = re.search(
            r"pub const NATIVE_SIDECAR_SERVICES: &\[&str\] = &\[(.*?)\];",
            config_text,
            re.DOTALL,
        )
        self.assertIsNotNone(match, "NATIVE_SIDECAR_SERVICES not found in backend-rs/src/config.rs")
        native_services = set(re.findall(r'"([^"]+)"', match.group(1)))

        pg_doc = _load(DOCKER_COMPOSE)
        sqlite_doc = _load(SQLITE_COMPOSE)
        pg_services = pg_doc["services"]
        sqlite_services = sqlite_doc["services"]

        expected_browser_sidecars = sorted(
            name for name in pg_services if name.endswith("-auth") and name not in native_services
        )
        actual_sqlite_sidecars = sorted(name for name in sqlite_services if name.endswith("-auth"))

        self.assertIn("tr-auth", expected_browser_sidecars)
        self.assertEqual(actual_sqlite_sidecars, expected_browser_sidecars)
        for services in (pg_services, sqlite_services):
            self.assertEqual(services["app"]["environment"]["APP_NATIVE_SIDECARS"], "${APP_NATIVE_SIDECARS:-true}")
        self.assertNotIn("depends_on", sqlite_services["app"])
        self.assertEqual(set(sqlite_services["app"]["networks"]), {"default", "amex-auth-net", "revolut-auth-net"})

        for name in expected_browser_sidecars:
            with self.subTest(sidecar=name):
                # python: amex-auth runs a plain Firefox and Xvnc, which every Docker host can build.
                self.assertIn(_sidecar_base(name), {"chromium", "camoufox", "python"})
                expected = (
                    {k: v for k, v in pg_services[name].items() if k != "networks"}
                    if name == "fortuneo-auth"
                    else pg_services[name]
                )
                self.assertEqual(sqlite_services[name], expected)
                self.assertEqual(sqlite_services[name]["profiles"], [name.removesuffix("-auth"), "all-connectors"])

        # sidecar-python is the one base with a sidecar behind a profile here, so it is defined too.
        for base in ("sidecar-chromium", "sidecar-camoufox", "sidecar-python"):
            with self.subTest(base=base):
                self.assertEqual(sqlite_services[base], pg_services[base])

        self.assertIn("revolut_profiles", sqlite_doc["volumes"])
        self.assertIn("amex-profiles", sqlite_doc["volumes"])
        # Only the AMEX and Revolut pairs: the other sidecars share `default`, unlike docker-compose.yml.
        self.assertEqual(
            set(sqlite_doc["networks"]),
            {"amex-auth-net", "amex-egress", "revolut-auth-net", "revolut-egress"},
        )
        self.assertEqual(
            sqlite_doc["networks"],
            {k: v for k, v in _load(DOCKER_COMPOSE)["networks"].items() if k.startswith(("amex-", "revolut-"))},
        )
        for compose_doc in (_load(DOCKER_COMPOSE), sqlite_doc):
            self.assertEqual(compose_doc["networks"]["revolut-auth-net"], {"driver": "bridge", "internal": True})
            self.assertEqual(compose_doc["networks"]["revolut-egress"], {"driver": "bridge"})
            self.assertEqual(compose_doc["services"]["revolut-auth"]["networks"], ["revolut-auth-net", "revolut-egress"])
            self.assertIn("revolut-auth-net", compose_doc["services"]["app"]["networks"])

    def test_sqlite_compose_app_joins_only_default_and_the_private_sidecar_networks(self):
        # An override attaching `app` to an external reverse-proxy network (e.g. Traefik's `proxy`)
        # merges with the `networks:` declared here, so `app` must not sit on any other internal
        # networks than the ones amex-auth and revolut-auth need (docs/features/docker-deployment.md),
        # or the proxy
        # may pick one it cannot see and answer 502/504.
        sqlite_doc = _load(SQLITE_COMPOSE)
        self.assertEqual(
            set(sqlite_doc["services"]["app"]["networks"]),
            {"default", "amex-auth-net", "revolut-auth-net"},
        )

    def test_every_compose_sidecar_has_a_url_in_both_profiles(self):
        sidecars = {name for name in _load(DOCKER_COMPOSE)["services"] if name.endswith("-auth")}
        rows = [line.split("\t") for line in SIDECAR_URLS.read_text(encoding="utf-8").splitlines()
                if line and not line.startswith("#")]
        self.assertEqual({len(row) for row in rows}, {4}, "service, variable, URL, dev URL")
        urls = {name: (variable, default, dev) for name, variable, default, dev in rows}
        self.assertEqual(len(urls), len(rows), "one row per sidecar")
        for name in sorted(sidecars):
            with self.subTest(sidecar=name):
                self.assertIn(name, urls, "missing from sidecars.tsv")
                variable, default, dev = urls[name]
                self.assertEqual(variable, name.upper().replace("-", "_") + "_URL")
                self.assertRegex(default, rf"^http://{name}:\d+$")
                self.assertRegex(dev, r"^http://127\.0\.0\.1:\d+$")
        dev_ports = [dev.rsplit(":", 1)[1] for _, _, dev in urls.values()]
        self.assertEqual(len(dev_ports), len(set(dev_ports)), "dev ports must not collide")

    def test_amex_sidecar_uses_an_init_process(self):
        self.assertIs(_load(DOCKER_COMPOSE)["services"]["amex-auth"]["init"], True)

    def test_amex_sidecar_keeps_its_firefox_profiles_on_a_named_volume(self):
        compose = _load(DOCKER_COMPOSE)
        self.assertEqual(compose["services"]["amex-auth"]["volumes"], ["amex-profiles:/data"])
        self.assertIn("amex-profiles", compose["volumes"])
        dockerfile = (ROOT / "services/amex-auth/Dockerfile").read_text(encoding="utf-8")
        self.assertRegex(dockerfile, r"(?m)^VOLUME /data$")
        self.assertRegex(dockerfile, r"(?m)^USER amex$")
        self.assertRegex(dockerfile, r"chown -R amex:amex [^\n]*/data")

    def test_the_admin_status_registry_expects_the_base_each_sidecar_is_built_on(self):
        source = (ROOT / "backend-rs/src/admin/status.rs").read_text(encoding="utf-8")
        bases = dict(re.findall(r'const (BASE_\w+): &str = "([\w-]+)";', source))
        registry = source[source.index("const SIDECARS"):]
        registry = registry[:registry.index("];")]
        expected = {
            name: bases[constant]
            for name, constant in re.findall(r'"([\w-]+)",\s*(BASE_\w+)', registry)
        }
        self.assertTrue(expected)
        for compose in (DOCKER_COMPOSE, SQLITE_COMPOSE):
            services = _load(compose)["services"]
            built = {
                name: services[name]["build"]["args"]["SIDECAR_BASE"]
                for name in expected
                if name in services
            }
            with self.subTest(compose=compose.name):
                self.assertEqual(built, {name: expected[name] for name in built})
        for name, base in expected.items():
            dockerfile = (ROOT / "services" / name / "Dockerfile").read_text(encoding="utf-8")
            with self.subTest(dockerfile=name):
                self.assertRegex(dockerfile, rf"(?m)^ARG SIDECAR_BASE=picsou-{re.escape(base)}$")

    def test_every_service_dockerfile_is_in_the_publish_matrix_exactly_once(self):
        workflow = _load(DOCKER_WORKFLOW)
        self.assertEqual(
            workflow["jobs"]["build"]["strategy"]["matrix"]["include"],
            "${{ fromJSON(needs.base.outputs.matrix) }}",
        )
        matrix = json.loads(_sidecars("--publish", env={"GITHUB_REPOSITORY": "Owner/repo"}))
        expected = {
            path.relative_to(ROOT).as_posix()
            for path in (ROOT / "services").glob("*/Dockerfile")
        } - {BASE_DOCKERFILE, f"services/{REFERENCE}/Dockerfile"}
        entries = [
            entry["dockerfile"]
            for entry in matrix
            if entry.get("dockerfile", "").startswith("services/")
        ]

        self.assertEqual(set(entries), expected)
        self.assertEqual(Counter(entries), Counter({path: 1 for path in expected}))
        self.assertEqual(matrix[0], {
            "name": "app", "image": "Owner/repo", "context": ".",
            "dockerfile": "docker/Dockerfile", "versioned": True,
        })
        self.assertEqual(matrix[1], {
            "name": "demo", "image": "Owner/repo/demo", "context": ".",
            "dockerfile": "docker/Dockerfile.demo", "versioned": True,
        })
        for service in ("amex-auth", "degiro-auth"):
            with self.subTest(service=service):
                entry = next(item for item in matrix if item.get("name") == service)
                self.assertEqual(entry["context"], f"services/{service}")
                self.assertEqual(entry["image"], f"Owner/repo/{service}")
                self.assertEqual(entry["versioned"], False)

    def test_every_published_sidecar_runs_its_image_tests_before_publishing(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        sidecar = jobs["sidecar"]
        self.assertEqual(
            sidecar["strategy"]["matrix"]["include"],
            "${{ fromJSON(needs.changes.outputs.sidecar-matrix) }}",
        )
        self.assertIs(sidecar["strategy"]["fail-fast"], False)
        self.assertIn("sidecar", jobs["docker"]["needs"])
        published = sorted(
            Path(entry["context"]).name
            for entry in json.loads(_sidecars("--publish", env={"GITHUB_REPOSITORY": "o/r"}))
            if entry["context"].startswith("services/")
        )
        self.assertEqual(published, [s for s in (entry["service"] for entry in _inventory()) if s != REFERENCE])
        self.assertIn("revolut-auth", published)

    def test_the_reference_connector_is_tested_and_never_published_nor_deployed(self):
        # It holds invented data (docs/features/external-connectors.md): CI runs its tests like
        # any sidecar's, and nothing ships it or starts it.
        self.assertIn(REFERENCE, [entry["service"] for entry in _inventory()])
        legs = {leg["service"] for leg in _legs(_batches())}
        self.assertIn(REFERENCE, legs)
        self.assertEqual(json.loads(_select_sidecars([f"services/{REFERENCE}/main.py"], changes=["sidecar"])["jobs"]),
                         ["sidecar"])
        # A backend test reads its manifest: a change there runs both.
        self.assertIn("backend-rs", _selected(_load(CI_WORKFLOW)["jobs"], f"services/{REFERENCE}/manifest.json"))
        published = json.loads(_sidecars("--publish", env={"GITHUB_REPOSITORY": "o/r"}))
        self.assertNotIn(REFERENCE, json.dumps(published))
        shipped = [s for s in json.loads(_sidecars("--desktop"))["sidecars"]
                   if s["desktop"] and s["base"] == "chromium"]
        self.assertNotIn(REFERENCE, [s["service"] for s in shipped])
        for path in (DOCKER_COMPOSE, SQLITE_COMPOSE, SIDECAR_URLS, ROOT / "charts/picsou/values.yaml",
                     ROOT / ".env.example", ROOT / "docker/.env.example"):
            with self.subTest(path=path.relative_to(ROOT).as_posix()):
                self.assertNotIn("example-auth", path.read_text(encoding="utf-8"))
                self.assertNotIn("EXAMPLE_AUTH", path.read_text(encoding="utf-8"))

    def test_every_sidecar_runs_all_its_unittest_modules_from_its_folder(self):
        # Discovery from the read-only checkout runs every test_*.py next to
        # main.py; no workflow lists a sidecar's test files.
        for entry in _inventory():
            service = entry["service"]
            with self.subTest(service=service):
                commands = _sidecar_steps(service)
                image = f"picsou-{service}:test"
                self.assertIn(f"docker build --tag {image} services/{service}", commands)
                self.assertIn('services:/src/services:ro"', commands)
                self.assertIn(f"--workdir /src/services/{service} {image} -m unittest discover -v", commands)
                self.assertIn("--entrypoint python", commands)
                self.assertIn("--env APP_SIDECAR_API_KEY=test-key", commands)
                self.assertTrue(list((ROOT / "services" / service).glob("test_*.py")))
                self.assertFalse((ROOT / "services" / service / "tests").exists())
        for entry in _inventory():
            self.assertNotIn("pytest", _sidecar_steps(entry["service"]))

    def test_every_sidecar_test_module_is_stdlib_unittest(self):
        for path in sorted((ROOT / "services").glob("*-auth/test_*.py")):
            with self.subTest(module=path.relative_to(ROOT).as_posix()):
                self.assertNotRegex(path.read_text(encoding="utf-8"), r"(?m)^\s*(import|from) pytest\b")

    def test_every_sidecar_image_imports_main_non_root_on_its_base(self):
        for entry in _inventory():
            with self.subTest(service=entry["service"]):
                self.assertIn(
                    f'test "$(id -u)" -ne 0 && test "$PICSOU_SIDECAR_BASE" = sidecar-{entry["base"]} '
                    '&& python -c "import main"',
                    _sidecar_steps(entry["service"]),
                )

    def test_revolut_image_keeps_the_legacy_profile_owner(self):
        # Existing Revolut profile volumes belong to UID 999.
        dockerfile = (ROOT / "services/revolut-auth/Dockerfile").read_text(encoding="utf-8")

        self.assertRegex(dockerfile, r"useradd -r -u 999 -g revoauth .*revoauth")
        self.assertRegex(dockerfile, r"(?m)^USER revoauth$")

    def test_every_sidecar_is_probed_on_the_port_it_listens_on(self):
        # The health check of the shared base probes 8001 unless the image sets SIDECAR_PORT.
        dockerfiles = sorted(ROOT.glob("services/*-auth/Dockerfile"))
        self.assertGreater(len(dockerfiles), 10)
        for path in dockerfiles:
            with self.subTest(sidecar=path.parent.name):
                # One instruction per line, comments out. An ARG does not exist at run time: only ENV counts.
                text = re.sub(r"(?m)^\s*#.*\n", "", path.read_text(encoding="utf-8")).replace("\\\n", " ")
                env = " ".join(re.findall(r"(?m)^ENV\s(.*)", text))
                command = " ".join(re.findall(r"(?m)^(?:CMD|ENTRYPOINT)\s(.*)", text))
                probed = (re.findall(r'\bSIDECAR_PORT[= ]"?(\d+)', env) or ["8001"])[-1]
                listened = re.findall(r'--port(?:=|\s+|",\s*")(\d+)', command)
                if not listened and "/entrypoint.sh" in command:
                    # It starts uvicorn on SIDECAR_PORT, 8001 by default, as the health check does.
                    listened = [probed]
                self.assertEqual(listened, [probed])

    def test_camoufox_sidecars_also_run_on_a_native_arm64_runner(self):
        # A native runner proves the image contains an ARM Firefox binary; QEMU can
        # build the manifest but cannot provide this runtime guarantee.
        job = _load(CI_WORKFLOW)["jobs"]["sidecar"]
        self.assertEqual(job["runs-on"], "${{ matrix.runner }}")
        legs = {(leg["service"], leg["arch"]): leg["runner"] for leg in _legs(_batches())}
        self.assertEqual(
            {service for service, arch in legs if arch == "aarch64"},
            {entry["service"] for entry in _inventory() if entry["base"] == "camoufox"},
        )
        self.assertEqual({service for service, arch in legs if arch == "x86_64"},
                         {entry["service"] for entry in _inventory()})
        for (service, arch), runner in legs.items():
            with self.subTest(service=service, arch=arch):
                self.assertEqual(runner, {"x86_64": "ubuntu-latest", "aarch64": "ubuntu-24.04-arm"}[arch])

    def test_camoufox_starts_headful_offline_in_each_built_sidecar_on_both_architectures(self):
        for service in ("bnp-auth", "bricks-auth", "premiere-brique-auth"):
            for arch in ("x86_64", "aarch64"):
                with self.subTest(service=service, arch=arch):
                    commands = _sidecar_steps(service, arch)
                    image = f"picsou-{service}:test"
                    self.assertIn(f"docker run --rm --network none --entrypoint sh {image}", commands)
                    self.assertIn(f'test "$(uname -m)" = {arch}', commands)
                    self.assertIn('test "$PICSOU_SIDECAR_BASE" = sidecar-camoufox', commands)
                    self.assertIn("/opt/sidecar-base/entrypoint.sh", commands)
                    self.assertIn("python /opt/sidecar-base/smoke_camoufox.py", commands)
                    self.assertIn("-m unittest discover -v", commands)
        self.assertNotIn("smoke_camoufox.py", _sidecar_steps("tr-auth"))

    def test_every_camoufox_launch_imitates_linux(self):
        # The base image has the Linux fonts only: a browser that says it runs macOS or Windows would
        # announce fonts a page cannot find. Tracked files only, so a virtualenv is never read.
        entry_points = {"AsyncCamoufox", "Camoufox", "AsyncNewBrowser", "NewBrowser", "launch_options", "launch_server"}
        tracked = subprocess.run(
            ["git", "ls-files", "--", "services/*.py"], cwd=ROOT, capture_output=True, text=True, check=True)
        launches = {}
        for name in tracked.stdout.splitlines():
            if Path(name).name.startswith("test"):
                continue
            for node in ast.walk(ast.parse((ROOT / name).read_text(encoding="utf-8"))):
                if isinstance(node, ast.Call) and ast.unparse(node.func).split(".")[-1] in entry_points:
                    system = next((ast.unparse(k.value) for k in node.keywords if k.arg == "os"), None)
                    launches[f"{name}:{node.lineno}"] = system
                elif isinstance(node, ast.ImportFrom) and (node.module or "").split(".")[0] == "camoufox":
                    # Under another name, a launch would escape the check above.
                    self.assertEqual([a.name for a in node.names if a.asname and a.name in entry_points], [], name)

        self.assertGreaterEqual(len(launches), 4)
        self.assertEqual({where: system for where, system in launches.items() if system != "'linux'"}, {})

    def test_every_shared_base_test_module_runs_in_the_camoufox_base(self):
        # The camoufox target inherits the python one: discovery there runs the
        # package tests and the Camoufox installer and entrypoint tests alike.
        job = _load(CI_WORKFLOW)["jobs"]["sidecar-base"]
        steps = job["steps"]
        base_idx = next(i for i, s in enumerate(steps) if "build-push-action" in s.get("uses", ""))
        run_idx = next(i for i, s in enumerate(steps) if "test-sidecar-base" in s.get("run", ""))
        self.assertLess(base_idx, run_idx)
        self.assertEqual(steps[base_idx]["with"]["context"], "services/base")
        self.assertEqual(steps[base_idx]["with"]["target"], "camoufox")
        self.assertEqual(steps[base_idx]["with"]["tags"], "picsou-sidecar-camoufox")
        self.assertIs(steps[base_idx]["with"]["load"], True)

        commands = _run_commands(job)
        self.assertIn('services:/services:ro"', commands)
        self.assertIn("--workdir /services/base picsou-sidecar-camoufox -m unittest discover -v", commands)
        self.assertIn(
            "docker build --target camoufox --tag picsou-sidecar-camoufox services/base",
            _expand("make test-sidecar-base"),
        )
        self.assertTrue(list((ROOT / "services/base").glob("test_*.py")))

    def test_every_sidecar_image_test_mounts_the_test_only_helpers_read_only(self):
        services = [entry["service"] for entry in _inventory()]
        self.assertEqual(len(services), len(list((ROOT / "services").glob("*-auth/Dockerfile"))))
        for service in services:
            with self.subTest(service=service):
                commands = _sidecar_steps(service)
                for helper in ("picsou_sidecar/contract.py", "euro_information/testing.py", "bpce/testing.py"):
                    self.assertIn(f"services/base/{helper}:/opt/sidecar-base/lib/{helper}:ro", commands)
        ignored = (ROOT / "services/base/.dockerignore").read_text(encoding="utf-8").split()
        self.assertIn("picsou_sidecar/contract.py", ignored)
        self.assertIn("euro_information/testing.py", ignored)
        self.assertIn("bpce/testing.py", ignored)

    def test_publish_workflow_keeps_both_platforms_and_branch_tagging(self):
        job_text = DOCKER_WORKFLOW.read_text(encoding="utf-8")
        self.assertIn("platforms: linux/amd64,linux/arm64", job_text)
        self.assertIn(
            "type=ref,event=branch,enable=${{ github.ref != 'refs/heads/main' }}",
            job_text,
        )
        # One tag set per published image family: the three bases and the build matrix.
        self.assertEqual(job_text.count("type=semver,pattern={{version}}"), 4)
        self.assertEqual(job_text.count("type=sha,format=short"), 4)

    def test_publish_versions_are_computed_once_for_images_and_chart(self):
        sha = "0123456789abcdef"
        cases = {
            ("tag", "v1.2.3"): {
                "app-version": "1.2.3", "image-tag": "1.2.3",
                "chart-release-version": "1.2.3", "latest": "true",
                "latest-major": "true", "latest-minor": "true",
            },
            ("branch", "main"): {
                "app-version": "nightly-0123456", "image-tag": "sha-0123456",
                "chart-release-version": "", "latest": "false",
                "latest-major": "false", "latest-minor": "false",
            },
        }
        tags = ("1.0.9", "v1.2.3", "1.10.0-rc.1", "not-a-version")
        for ref, expected in cases.items():
            with self.subTest(ref=ref):
                self.assertEqual(self.run_publish_versions(*ref, sha, tags), expected)

        workflow = _load(DOCKER_WORKFLOW)
        base = workflow["jobs"]["base"]
        build = workflow["jobs"]["build"]
        chart = workflow["jobs"]["chart"]
        self.assertEqual(set(base["outputs"]), {
            "python", "chromium", "camoufox", "app-version", "image-tag", "chart-release-version",
            "latest", "latest-major", "latest-minor", "matrix", "buildcache",
        })
        self.assertEqual(chart["needs"], ["base", "build"])
        version = next(step for step in chart["steps"] if step.get("id") == "version")
        self.assertNotIn("PUBLISH", version["env"])
        self.assertNotIn("$PUBLISH", version["run"])
        downstream = chart["steps"][chart["steps"].index(version) + 1:]
        self.assertEqual(len(downstream), 7)
        for step in downstream:
            self.assertEqual(step["if"], "steps.version.outputs.publish == 'true'")
        metadata = next(step for step in build["steps"] if step.get("id") == "meta")
        self.assertIn("type=sha,format=short", metadata["with"]["tags"].splitlines())
        self.assertIn("type=semver,pattern={{version}}", metadata["with"]["tags"].splitlines())
        self.assertNotIn("type=raw,value=${{", DOCKER_WORKFLOW.read_text())
        # All image references must pass through metadata-action's lowercase normalization.
        self.assertEqual(build["steps"][-1]["with"]["tags"], "${{ steps.meta.outputs.tags }}")
        self.assertIn("needs.base.outputs.app-version", build["steps"][-1]["with"]["build-args"])
        self.assertNotIn("GITHUB_SHA", _run_commands(chart))
        self.assertNotIn("GITHUB_REF", _run_commands(chart))

    def test_latest_follows_only_the_highest_stable_release_tag(self):
        # #553: latest moved on every main push, so a revert on main walked installs back
        # to an older schema. An older line's patch release must not move latest, major,
        # or major.minor backwards either.
        tags = ("1.0.18", "1.0.19", "1.1.0", "1.1.1", "1.2.0-rc.1")
        cases = {
            ("branch", "main"): ("false", "false", "false"),
            ("tag", "1.1.1"): ("true", "true", "true"),
            ("tag", "v1.1.1"): ("true", "true", "true"),
            ("tag", "1.0.19"): ("false", "false", "true"),
            ("tag", "1.0.18"): ("false", "false", "false"),
            ("tag", "1.1.0"): ("false", "false", "false"),
            ("tag", "1.2.0-rc.1"): ("false", "false", "false"),
        }
        for ref, expected in cases.items():
            with self.subTest(ref=ref):
                values = self.run_publish_versions(*ref, "0123456789abcdef", tags)
                self.assertEqual((values["latest"], values["latest-major"], values["latest-minor"]), expected)
        # Numeric order, not lexical: 1.0.10 is above 1.0.9.
        for version, expected in (("1.0.10", ("true", "true", "true")), ("1.0.9", ("false", "false", "false"))):
            with self.subTest(version=version):
                values = self.run_publish_versions("tag", version, "0123456789abcdef", ("1.0.9", "1.0.10"))
                self.assertEqual((values["latest"], values["latest-major"], values["latest-minor"]), expected)
        # An older major's highest patch moves its own major and major.minor tags, not latest;
        # an older patch in that same line moves none of them.
        for version, expected in (("0.9.4", ("false", "true", "true")), ("0.9.3", ("false", "false", "false"))):
            with self.subTest(version=version):
                values = self.run_publish_versions("tag", version, "0123456789abcdef", ("0.9.3", "0.9.4", "1.1.1"))
                self.assertEqual((values["latest"], values["latest-major"], values["latest-minor"]), expected)
        # The dot between major and minor must be matched literally (1.3 must not match 103.0.0).
        values = self.run_publish_versions("tag", "1.3.2", "0123456789abcdef", ("1.3.2", "103.0.0"))
        self.assertEqual((values["latest"], values["latest-major"], values["latest-minor"]), ("false", "true", "true"))

        workflow = _load(DOCKER_WORKFLOW)
        checkout = next(step for step in workflow["jobs"]["base"]["steps"] if step.get("name") == "Checkout")
        self.assertEqual(checkout["with"]["fetch-depth"], 0)
        text = DOCKER_WORKFLOW.read_text(encoding="utf-8")
        self.assertNotIn("type=raw,value=latest,enable=${{ github.ref", text)
        self.assertNotIn("startsWith(github.ref, 'refs/tags/')", text)
        bases = [step for step in workflow["jobs"]["base"]["steps"] if str(step.get("id", "")).startswith("meta-")]
        build = next(step for step in workflow["jobs"]["build"]["steps"] if step.get("id") == "meta")
        for step, outputs in [*((base, "steps.versions.outputs") for base in bases), (build, "needs.base.outputs")]:
            with self.subTest(step=step["id"]):
                tag_lines = step["with"]["tags"].splitlines()
                self.assertEqual(step["with"]["flavor"], "latest=false")
                # Two names of one channel, on the same condition: they can never point at two releases.
                for channel in ("latest", "stable"):
                    self.assertIn(f"type=raw,value={channel},enable=${{{{ {outputs}.latest == 'true' }}}}", tag_lines)
                # Only nightly.yml moves `nightly`: a push to main names its images by commit.
                self.assertNotIn("nightly", step["with"]["tags"])
                self.assertIn(
                    f"type=semver,pattern={{{{major}}}}.{{{{minor}}}},enable=${{{{ {outputs}.latest-minor == 'true' }}}}",
                    tag_lines,
                )
                self.assertNotIn("type=semver,pattern={{major}}.{{minor}}", tag_lines)
                self.assertIn(
                    f"type=semver,pattern={{{{major}}}},enable=${{{{ {outputs}.latest-major == 'true' }}}}", tag_lines)
                self.assertNotIn("type=semver,pattern={{major}}", tag_lines)
        self.assertEqual(len(bases), 3)

    def test_chart_version_uses_fetched_local_tags_without_a_remote_lookup(self):
        workflow = _load(DOCKER_WORKFLOW)
        chart = workflow["jobs"]["chart"]
        checkout = next(step for step in chart["steps"] if step.get("name") == "Checkout")
        version_command = next(step["run"] for step in chart["steps"] if step.get("id") == "version")
        self.assertEqual(checkout["with"]["fetch-depth"], 0)
        self.assertIn("git tag --list", version_command)
        self.assertNotIn("git ls-remote", version_command)

        with tempfile.TemporaryDirectory() as directory:
            git = Path(directory) / "git"
            git.write_text(
                "#!/bin/sh\n"
                "case \"$*\" in\n"
                "  'tag --list') printf '%s\\n' v1.2.3 1.9.09 2.0.0 v2.0.1-rc.1 8.0.0-rc.01 not-a-version ;;\n"
                "  'show -s --format=%cd --date=format-local:%Y%m%d%H%M%S HEAD')\n"
                "    [ \"$TZ\" = UTC ] || exit 94\n"
                "    echo 20261031010203 ;;\n"
                "  *) exit 93 ;;\n"
                "esac\n",
                encoding="utf-8",
            )
            git.chmod(0o755)
            values = self.run_chart_version("", command_directory=directory)

        self.assertEqual(values["publish"], "true")
        self.assertEqual(values["version"], "2.0.2-main.20261031010203.g0123456")

    def test_chart_version_enforces_semver_prerelease_identifiers(self):
        valid = ("1.2.3", "1.2.3-rc.1", "1.2.3-main.20261101010203.g0123456")
        invalid = ("1.2.3-01", "1.2.3-rc.01")
        for version in valid:
            with self.subTest(version=version):
                values = self.run_chart_version(version)
                self.assertEqual(values["publish"], "true")
                self.assertEqual(values["version"], version)
        for version in invalid:
            with self.subTest(version=version):
                values = self.run_chart_version(version)
                self.assertEqual(values, {"publish": "false"})

    def test_reusable_workflow_calls_do_not_inherit_all_secrets(self):
        # docker.yml only uses GITHUB_TOKEN (passed implicitly with declared permissions),
        # so forwarding repository secrets with `secrets: inherit` unnecessarily exposes
        # unrelated secrets (such as desktop signing keys) to all publish jobs.
        for path in sorted((ROOT / ".github/workflows").glob("*.yml")):
            for name, job in _load(path)["jobs"].items():
                if "uses" not in job:
                    continue
                with self.subTest(workflow=path.name, job=name):
                    self.assertNotEqual(job.get("secrets"), "inherit")
        expressions = re.findall(r"\$\{\{(.*?)\}\}", DOCKER_WORKFLOW.read_text(encoding="utf-8"), re.DOTALL)
        docker_secrets = {
            secret
            for expr in expressions
            for secret in re.findall(r"\bsecrets\.([A-Za-z0-9_]+)\b", expr)
        }
        self.assertEqual(docker_secrets, {"GITHUB_TOKEN"})

    def test_every_workflow_checkout_disables_persisted_credentials(self):
        # Persisting GITHUB_TOKEN into .git/config leaves write-scoped tokens readable
        # by later build scripts, postinstall hooks, and third-party actions.
        checkouts = 0
        for path in sorted((ROOT / ".github/workflows").glob("*.yml")):
            for job_name, job in _load(path)["jobs"].items():
                for index, step in enumerate(job.get("steps", [])):
                    if not step.get("uses", "").startswith("actions/checkout@"):
                        continue
                    checkouts += 1
                    with self.subTest(workflow=path.name, job=job_name, step=step.get("name", index)):
                        self.assertIs(step.get("with", {}).get("persist-credentials"), False)
        self.assertGreater(checkouts, 0)

    def run_chart_push(self, *, fail_push_times=0, login_exit=0, push_exit=1):
        workflow = _load(DOCKER_WORKFLOW)
        step = next(s for s in workflow["jobs"]["chart"]["steps"] if s.get("name") == "Push to GHCR")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            log = root / "events.log"
            counter = root / "push_count"
            counter.write_text("0", encoding="utf-8")
            helm = root / "helm"
            helm.write_text(
                "#!/bin/sh\n"
                f"log={shlex.quote(str(log))}\n"
                f"counter={shlex.quote(str(counter))}\n"
                'if [ "$1" = "registry" ] && [ "$2" = "login" ]; then\n'
                '  token=$(cat)\n'
                '  printf "login %s %s %s %s\\n" "$3" "$4" "$5" "$token" >> "$log"\n'
                f"  exit {login_exit}\n"
                'fi\n'
                'if [ "$1" = "push" ]; then\n'
                '  n=$(($(cat "$counter") + 1))\n'
                '  printf "%s" "$n" > "$counter"\n'
                '  printf "push %s %s\\n" "$2" "$3" >> "$log"\n'
                f'  if [ "$n" -le {fail_push_times} ]; then\n'
                f"    exit {push_exit}\n"
                '  fi\n'
                '  exit 0\n'
                'fi\n'
                'exit 93\n',
                encoding="utf-8",
            )
            helm.chmod(0o755)
            sleep = root / "sleep"
            sleep.write_text(
                "#!/bin/sh\n"
                f"printf 'sleep %s\\n' \"$1\" >> {shlex.quote(str(log))}\n",
                encoding="utf-8",
            )
            sleep.chmod(0o755)
            result = subprocess.run(
                ["bash", "--noprofile", "--norc", "-e", "-o", "pipefail", "-c", step["run"]],
                env={
                    **os.environ,
                    "PATH": f"{directory}{os.pathsep}{os.environ['PATH']}",
                    "REGISTRY": "ghcr.io",
                    "VERSION": "1.2.3",
                    "TOKEN": "fake-token",
                    "GITHUB_ACTOR": "octocat",
                    "GITHUB_REPOSITORY_OWNER": "MyOrg",
                },
                capture_output=True,
                text=True,
            )
            events = log.read_text(encoding="utf-8").splitlines() if log.exists() else []
        return result, events

    @unittest.skipUnless(BASH_HAS_CASE_EXPANSION, "the step uses ${VAR,,}, which needs bash 4 (macOS ships 3.2)")
    def test_chart_push_retries_transient_ghcr_failures_with_backoff(self):
        login = "login ghcr.io --username octocat fake-token"
        push = "push dist/picsou-1.2.3.tgz oci://ghcr.io/myorg/charts"

        with self.subTest("succeeds on first attempt"):
            result, events = self.run_chart_push(fail_push_times=0)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(events, [login, push])

        with self.subTest("recovers after two transient failures"):
            result, events = self.run_chart_push(fail_push_times=2)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(events, [login, push, "sleep 5", push, "sleep 10", push])

        with self.subTest("fails with exit code after exhausting three attempts"):
            result, events = self.run_chart_push(fail_push_times=3, push_exit=2)
            self.assertEqual(result.returncode, 2)
            self.assertEqual(events, [login, push, "sleep 5", push, "sleep 10", push])

        with self.subTest("stops immediately when registry login fails"):
            result, events = self.run_chart_push(login_exit=1)
            self.assertEqual(result.returncode, 1)
            self.assertEqual(events, [login])


SELECTOR = "changes"
GATE = "ci-ok"
PUBLISH = "docker"
NON_BLOCKING = {"helm-chart", "desktop", "desktop-windows", "desktop-macos"}
DESKTOP_JOBS = {"desktop", "desktop-windows", "desktop-macos"}
# Path filters that select no job of their own.
HELPER_FILTERS = {"workflows"}


def _selectable(jobs):
    return set(jobs) - {SELECTOR, GATE, PUBLISH}


def _gated(jobs):
    return _selectable(jobs) - NON_BLOCKING


def _flatten(patterns):
    for pattern in patterns:
        if isinstance(pattern, list):
            yield from _flatten(pattern)
        else:
            yield pattern


def _filter_step(jobs):
    return next(step for step in jobs[SELECTOR]["steps"] if step.get("id") == "filter")


def _filters(jobs):
    raw = yaml.safe_load(_filter_step(jobs)["with"]["filters"])
    return {name: list(_flatten(patterns)) for name, patterns in raw.items()}


def _glob_matches(pattern, path):
    regex = "".join(
        ".*" if part == "**" else "[^/]*" if part == "*" else re.escape(part)
        for part in re.split(r"(\*\*|\*)", pattern)
    )
    return re.fullmatch(regex, path) is not None


def _select_sidecars(files, every=False, changes=("sidecar",), draft=False):
    with tempfile.NamedTemporaryFile(mode="r") as output:
        _sidecars("--select", env={
            "ALL": str(every).lower(), "FILES": json.dumps(files), "GITHUB_OUTPUT": output.name,
            "CHANGES": json.dumps(list(changes)), "DRAFT": str(draft).lower(),
        })
        return dict(line.rstrip("\n").split("=", 1) for line in output)


def _selected(jobs, path):
    """The jobs a one-file change runs; the sidecar matrix legs appear as sidecar:<service>."""
    filtered = {
        name
        for name, patterns in _filters(jobs).items()
        if name not in HELPER_FILTERS and any(_glob_matches(pattern, path) for pattern in patterns)
    }
    selection = _select_sidecars([path] if "sidecar" in filtered else [], changes=sorted(filtered))
    filtered = set(json.loads(selection["jobs"]))
    if "sidecar" not in filtered:
        return filtered
    legs = _legs(json.loads(selection["matrix"]))
    return (filtered - {"sidecar"}) | {
        f"sidecar:{leg['service']}" if leg["arch"] == "x86_64" else f"sidecar:{leg['service']}:arm64"
        for leg in legs
    }


def _gate(needs):
    """Runs the gate's job-result step; the completeness steps need real reports."""
    steps = _load(CI_WORKFLOW)["jobs"][GATE]["steps"]
    script = _expand(next(s for s in steps if s.get("name") == "Every selected job succeeded")["run"])
    return subprocess.run(
        ["bash", "-c", script],
        env={**os.environ, "NEEDS": json.dumps(needs)},
        capture_output=True,
        text=True,
    )


class NightlyChannelTest(unittest.TestCase):
    """`nightly` moves by hand onto the images of a green run of main, all of them or none."""

    SHA = "0123456789abcdef0123456789abcdef01234567"

    def run_publish(self, missing=""):
        """Runs the publishing step with a fake registry; returns the result and the docker calls."""
        step = _load(NIGHTLY_WORKFLOW)["jobs"]["publish"]["steps"][-1]
        with tempfile.TemporaryDirectory() as directory:
            log, summary = Path(directory) / "log", Path(directory) / "summary"
            log.touch()
            docker, gh = Path(directory) / "docker", Path(directory) / "gh"
            docker.write_text(
                f'#!/bin/sh\necho "$*" >> "{log}"\n'
                f'case "$*" in *"inspect {missing or "none"}:"*) exit 1;; esac\n', encoding="utf-8")
            gh.write_text("#!/bin/sh\necho 1.2.3\n", encoding="utf-8")
            for stub in (docker, gh):
                stub.chmod(0o755)
            result = subprocess.run(
                ["bash", "--noprofile", "--norc", "-e", "-o", "pipefail", "-c", step["run"]], cwd=ROOT,
                env={**os.environ, "PATH": f"{directory}{os.pathsep}{os.environ['PATH']}", "SHA": self.SHA,
                     "REGISTRY": "ghcr.io", "GITHUB_REPOSITORY": "Owner/Repo",
                     "GITHUB_SERVER_URL": "https://github.com", "GITHUB_STEP_SUMMARY": str(summary)},
                capture_output=True, text=True)
            return result, log.read_text(encoding="utf-8").splitlines()

    def test_every_published_image_moves_to_the_same_commit(self):
        result, calls = self.run_publish()
        self.assertEqual(result.returncode, 0, result.stderr)
        published = {f"ghcr.io/{entry['image'].lower()}"
                     for entry in json.loads(_sidecars("--publish", env={"GITHUB_REPOSITORY": "Owner/Repo"}))}
        published |= {f"ghcr.io/owner/repo/sidecar-{base}" for base in ("python", "chromium", "camoufox")}
        moved = [call for call in calls if " create " in call]
        self.assertEqual(sorted(moved), sorted(
            f"buildx imagetools create --tag {image}:nightly {image}:sha-0123456" for image in published))

    def test_a_missing_image_leaves_the_previous_nightly_whole(self):
        # The last image of the list, so every other one was already seen.
        result, calls = self.run_publish(missing="ghcr.io/owner/repo/sidecar-python")
        self.assertNotEqual(result.returncode, 0)
        self.assertTrue(calls)
        self.assertEqual([call for call in calls if " create " in call], [])

    def test_the_desktop_app_is_built_from_the_commit_of_the_images(self):
        workflow = _load(NIGHTLY_WORKFLOW)["jobs"]
        desktop, publish = workflow["desktop"], workflow["publish"]
        self.assertEqual(desktop["needs"], "publish")
        self.assertEqual(desktop["uses"], "./.github/workflows/desktop-release.yml")
        self.assertEqual(desktop["with"], {
            "tag": "nightly",
            "ref": "${{ needs.publish.outputs.sha }}",
            "version": "${{ needs.publish.outputs.version }}",
        })
        self.assertEqual(publish["outputs"], {
            "sha": "${{ steps.commit.outputs.sha }}", "version": "${{ steps.version.outputs.version }}"})
        called = _load(ROOT / desktop["uses"])
        call = called.get("on", called.get(True))["workflow_call"]
        self.assertEqual(set(call["inputs"]), set(desktop["with"]))
        self.assertEqual(set(call["secrets"]), set(desktop["secrets"]))
        # The version is named before an image moves: a failure there leaves the previous nightly whole.
        names = [step.get("id") or step.get("name") for step in publish["steps"]]
        self.assertLess(names.index("version"), names.index("Point nightly at that commit"))

    def test_only_a_green_run_of_main_can_become_nightly(self):
        workflow = _load(NIGHTLY_WORKFLOW)
        # No input: an older commit may not know a migration that a nightly install already applied.
        self.assertEqual(workflow.get("on", workflow.get(True)), {"workflow_dispatch": None})
        job = workflow["jobs"]["publish"]
        self.assertEqual(job["if"], "github.ref == 'refs/heads/main'")
        steps = {step.get("id"): step for step in job["steps"]}
        find = steps["commit"]["run"]
        self.assertIn("workflows/ci.yml/runs?branch=main&event=push&status=success&per_page=1", find)
        checkout = next(step for step in job["steps"] if "checkout" in step.get("uses", ""))
        self.assertEqual(checkout["with"]["ref"], "${{ steps.commit.outputs.sha }}")
        with tempfile.TemporaryDirectory() as directory:
            gh, output = Path(directory) / "gh", Path(directory) / "output"
            for answer, expected in ((self.SHA, 0), ("", 1)):
                gh.write_text(f"#!/bin/sh\necho '{answer}'\n", encoding="utf-8")
                gh.chmod(0o755)
                output.write_text("", encoding="utf-8")
                with self.subTest(answer=answer):
                    result = subprocess.run(
                        ["bash", "--noprofile", "--norc", "-e", "-o", "pipefail", "-c", find],
                        env={**os.environ, "PATH": f"{directory}{os.pathsep}{os.environ['PATH']}",
                             "GITHUB_REPOSITORY": "o/r", "GITHUB_OUTPUT": str(output)},
                        capture_output=True, text=True)
                    self.assertEqual(result.returncode, expected)
                    self.assertEqual(output.read_text(encoding="utf-8"), f"sha={self.SHA}\n" if answer else "")


class CiJobSelectionTest(unittest.TestCase):
    def test_only_a_pull_requests_stale_run_is_cancelled_and_main_pushes_wait_in_line(self):
        def group(expression, event, ref, run, number=""):
            github = {"workflow": "W", "event_name": event, "ref": ref, "run_id": run,
                      "event": {"pull_request": {"number": number}}}
            return _eval_gha_lines(expression, {"github": github})

        main, release, tag = "refs/heads/main", "refs/heads/release/1.3", "refs/tags/1.3.12"
        for path in (CI_WORKFLOW, CODEQL_WORKFLOW):
            with self.subTest(workflow=path.name):
                concurrency = _load(path)["concurrency"]
                self.assertEqual(concurrency["cancel-in-progress"], "${{ github.event_name == 'pull_request' }}")
                key = concurrency["group"]
                self.assertEqual(group(key, "pull_request", "refs/pull/7/merge", 1, 7), ["W-7"])
                # One run of main at a time: the nightly images follow the order of the commits.
                self.assertEqual(group(key, "push", main, 1), ["W-main"])
                self.assertEqual(group(key, "push", main, 2), ["W-main"])
                # A shared group would let a newer run replace one of these while it waits.
                for event, ref in [("push", release), ("push", tag), ("schedule", main)]:
                    self.assertEqual(group(key, event, ref, 3), ["W-3"])

    def test_the_nightly_run_selects_macos_alone_and_a_push_to_main_skips_it(self):
        workflow = _load(CI_WORKFLOW)
        self.assertEqual(len(workflow.get("on", workflow.get(True))["schedule"]), 1)
        jobs = workflow["jobs"]
        env = next(step for step in jobs[SELECTOR]["steps"] if step.get("id") == "sidecars")["env"]

        def running(event, ref, ref_type="branch"):
            github = {"event_name": event, "ref": ref, "ref_type": ref_type}
            ctx = {"github": github, "steps": {"filter": {"outcome": "skipped", "outputs": {"sidecar_count": 0}}}}
            changes = "".join(_eval_gha_lines(env["CHANGES"], ctx)) or "[]"
            every = _eval_gha_expr(jobs[SELECTOR]["outputs"]["all"][3:-2], ctx)
            selection = _select_sidecars([], every=every, changes=json.loads(changes))
            outputs = {"all": json.dumps(every), "jobs": selection["jobs"]}
            ctx["needs"] = {"changes": {"outputs": outputs}}
            return {name for name in _selectable(jobs) if _eval_gha_expr(jobs[name]["if"], ctx)}

        self.assertEqual(running("schedule", "refs/heads/main"), {"desktop-macos"})
        self.assertEqual(running("push", "refs/heads/main"), _selectable(jobs) - {"desktop-macos"})
        self.assertEqual(running("push", "refs/heads/release/1.3"), _selectable(jobs))
        self.assertEqual(running("push", "refs/tags/1.3.12", "tag"), _selectable(jobs) - DESKTOP_JOBS)
        # The nightly run is not a push: it publishes no image.
        self.assertTrue(jobs[PUBLISH]["if"].startswith("github.event_name == 'push' && "))

    def test_codeql_selection_fails_open(self):
        # Every way the file list can be missing or too big for an env var must analyse all languages.
        jobs = _load(CODEQL_WORKFLOW)["jobs"]
        steps = {step.get("id"): step for step in jobs["select"]["steps"]}
        self.assertIs(steps["filter"]["continue-on-error"], True)
        env = steps["languages"]["env"]
        self.assertEqual(env["ALL"], "${{ steps.filter.outcome != 'success' || steps.filter.outputs.changed_count >= 1000 }}")
        self.assertEqual(
            env["FILES"],
            "${{ steps.filter.outputs.changed_count < 1000 && steps.filter.outputs.changed_files || '[]' }}",
        )
        # An empty selection (docs only) skips the matrix instead of failing on an empty one.
        self.assertEqual(jobs["analyze"]["if"], "needs.select.outputs.matrix != '[]'")

    def test_every_job_runs_only_when_the_selector_picks_it(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        outputs = jobs[SELECTOR]["outputs"]
        self.assertEqual(outputs, {
            "all": "${{ github.event_name != 'schedule' && steps.filter.outcome == 'skipped' }}",
            "wide": "${{ steps.filter.outcome == 'skipped' || "
                    "(contains(fromJSON(steps.sidecars.outputs.jobs), 'backend-rs') && "
                    "contains(fromJSON(steps.sidecars.outputs.jobs), 'sidecar')) }}",
            "jobs": "${{ steps.sidecars.outputs.jobs }}",
            "sidecar-matrix": "${{ steps.sidecars.outputs.matrix }}",
            "release-cases": "${{ steps.release.outputs.release-cases }}",
            "buildcache": "${{ steps.buildcache.outputs.ref }}",
        })
        self.assertEqual(set(_filters(jobs)) - HELPER_FILTERS, _selectable(jobs))
        self.assertEqual(
            _filter_step(jobs)["if"],
            "github.event_name == 'pull_request' && github.event.pull_request.changed_files < 3000",
        )
        self.assertEqual(_filter_step(jobs)["with"]["list-files"], "json")
        sidecars = next(step for step in jobs[SELECTOR]["steps"] if step.get("id") == "sidecars")
        self.assertEqual(sidecars["env"], {
            "ALL": "${{ github.event_name != 'schedule' && steps.filter.outcome == 'skipped'"
                   " || steps.filter.outputs.sidecar_count >= 1000 }}",
            "CHANGES": "${{ github.event_name == 'schedule' && '[\"desktop-macos\"]' || steps.filter.outputs.changes }}",
            "FILES": "${{ steps.filter.outputs.sidecar_count < 1000 && steps.filter.outputs.sidecar_files || '[]' }}",
            "DRAFT": "${{ github.event.pull_request.draft == true }}",
        })
        self.assertEqual(sidecars["run"].strip(), "python3 .github/scripts/sidecars.py --select")

    def test_a_draft_runs_the_light_selection_and_ready_for_review_runs_the_rest(self):
        workflow = _load(CI_WORKFLOW)
        triggers = workflow.get("on", workflow.get(True))
        self.assertIn("ready_for_review", triggers["pull_request"]["types"])
        self.assertTrue({"opened", "synchronize", "reopened"} <= set(triggers["pull_request"]["types"]))
        jobs = workflow["jobs"]
        every = sorted(_selectable(jobs))
        self.assertTrue(_sidecars_module().DRAFT_SKIPPED <= set(every))
        draft = _select_sidecars(["services/degiro-auth/main.py"], changes=every, draft=True)
        self.assertEqual(json.loads(draft["matrix"]), [])
        self.assertEqual(
            set(json.loads(draft["jobs"])),
            set(every) - _sidecars_module().DRAFT_SKIPPED,
        )
        self.assertIn("backend-rs", json.loads(draft["jobs"]))
        self.assertIn("frontend", json.loads(draft["jobs"]))
        # Without the path filter every job runs, so the sidecar matrix stays full.
        huge = _select_sidecars([], every=True, changes=(), draft=True)
        self.assertEqual(json.loads(huge["matrix"]), _batches())
        ready = _select_sidecars(["services/degiro-auth/main.py"], changes=every)
        self.assertTrue(_sidecars_module().DRAFT_SKIPPED <= set(json.loads(ready["jobs"])))
        self.assertTrue(DESKTOP_JOBS <= NON_BLOCKING)
        for name in _selectable(jobs):
            with self.subTest(job=name):
                self.assertEqual(jobs[name]["needs"], SELECTOR)
                selected = (
                    "needs.changes.outputs.all == 'true' || "
                    f"contains(fromJSON(needs.changes.outputs.jobs), '{name}')"
                )
                not_a_main_push = "(github.event_name != 'push' || github.ref != 'refs/heads/main') && "
                macos = not_a_main_push if name == "desktop-macos" else ""
                expected_if = f"github.ref_type != 'tag' && {macos}({selected})" if name in DESKTOP_JOBS else selected
                self.assertEqual(jobs[name]["if"], expected_if)

    def test_only_a_full_run_reports_the_required_check(self):
        name = _load(CI_WORKFLOW)["jobs"][GATE]["name"]
        pull = {"event_name": "pull_request", "event": {"pull_request": {"draft": False}}}
        draft = {"event_name": "pull_request", "event": {"pull_request": {"draft": True}}}
        push = {"event_name": "push", "event": {}}
        self.assertEqual(
            [_eval_gha_lines(name, {"github": github}) for github in (pull, push, draft)],
            [["ci-ok"], ["ci-ok"], ["ci-ok-draft"]],
        )

    def test_runs_without_a_file_list_select_every_sidecar(self):
        everything = _select_sidecars([], every=True, changes=())
        self.assertEqual(json.loads(everything["matrix"]), _batches())
        self.assertEqual(len(_legs(_batches())), len(_inventory()) + 3)
        self.assertEqual(_select_sidecars([], changes=["frontend"]), {"jobs": '["frontend"]', "matrix": "[]"})
        removed = _select_sidecars(["services/gone-auth/main.py"], changes=["workflow-inventory", "sidecar"])
        self.assertEqual(removed, {"jobs": '["workflow-inventory"]', "matrix": "[]"})

    def test_a_change_selects_the_jobs_it_can_affect(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        sidecars = {f"sidecar:{entry['service']}" for entry in _inventory()} | {
            "sidecar:bnp-auth:arm64", "sidecar:bricks-auth:arm64",
            "sidecar:premiere-brique-auth:arm64",
        }
        everything = (_selectable(jobs) - {"sidecar"}) | sidecars
        services = {"compose-sidecar-build", "workflow-inventory"}
        cases = {
            "docs/features/budget.md": set(),
            "CHANGELOG.md": set(),
            "changelog.d/961.fixed.md": set(),
            "frontend/src/App.tsx": {"frontend", "e2e"},
            "frontend/package.json": {"frontend", "e2e", "release-deployment", "workflow-inventory"},
            "backend-rs/src/main.rs": {
                "backend-rs", "desktop", "release-deployment",
            },
            "backend-rs/src/config.rs": {
                "backend-rs", "desktop", "workflow-inventory",
            },
            "backend-rs/migrations/V1__init_schema.sql": {
                "backend-rs", "desktop", "release-deployment",
            },
            "backend-rs/src/db/schema.tsv": {
                "backend-rs", "desktop", "release-deployment",
            },
            "backend-rs/src/db/release_cli.rs": {
                "backend-rs", "desktop", "release-deployment",
            },
            "backend-rs/Cargo.lock": {
                "backend-rs", "desktop", "release-deployment", "workflow-inventory",
            },
            ".dockerignore": {"release-deployment"},
            "docker/deploy.sh": {"docker-compose", "release-deployment"},
            ".env.example": {"workflow-inventory"},
            "docker/Dockerfile": {"docker-compose", "release-deployment", "workflow-inventory"},
            "docker/docker-compose.yml": {"docker-compose", "release-deployment", "helm-chart"} | services,
            "docker/compose.sqlite.yml": {"docker-compose", "release-deployment"} | services,
            "backend-rs/src/sidecars.tsv": {
                "backend-rs", "desktop", "helm-chart", "workflow-inventory",
            },
            "charts/picsou/values.yaml": {"helm-chart"},
            "desktop/src-tauri/src/supervisor.rs": {"desktop", "desktop-windows", "desktop-macos"},
            "desktop/src-tauri/Cargo.lock": {
                "desktop", "desktop-windows", "desktop-macos", "workflow-inventory",
            },
            "charts/picsou/templates/sidecars.yaml": {"helm-chart"},
            "services/degiro-auth/main.py": {"sidecar:degiro-auth"} | services,
            "services/tr-auth/main.py": {"sidecar:tr-auth"} | services,
            # On the python base, but the desktop serves AMEX natively: no macOS or Windows run.
            "services/amex-auth/main.py": {"sidecar:amex-auth"} | services,
            # Python base like AMEX: no ARM Firefox runtime to prove, no macOS or Windows run.
            "services/revolut-auth/main.py": {"sidecar:revolut-auth"} | services,
            "services/revolut-auth/harvest.py": {"sidecar:revolut-auth"} | services,
            "services/revolut-auth/Dockerfile": {"sidecar:revolut-auth", "sidecar-base"} | services,
            "services/new-bank-auth/main.py": services,
            "services/base/requirements.txt": sidecars
            | {"sidecar-base", "desktop-windows", "desktop-macos"}
            | services,
            "services/base/requirements-chromium.txt": sidecars
            | {"sidecar-base", "desktop-windows", "desktop-macos"}
            | services,
            "services/base/Dockerfile": sidecars
            | {"docker-compose", "sidecar-base", "desktop-windows", "desktop-macos"}
            | services,
            "services/base/picsou_sidecar/app.py": sidecars
            | {"sidecar-base", "desktop-windows", "desktop-macos"}
            | services,
            ".github/workflows/ci.yml": everything,
            ".github/scripts/sidecars.py": everything,
            ".github/scripts/release_cases.py": everything,
            ".github/scripts/backend_shards.py": everything,
            ".github/scripts/vitest_coverage.py": everything,
            "Makefile": everything,
            ".github/tests/test_sidecar_workflows.py": {"workflow-inventory"},
            ".github/ISSUE_TEMPLATE/bug_report.yml": {"workflow-inventory"},
            ".github/PULL_REQUEST_TEMPLATE.md": {"workflow-inventory"},
            ".github/dependabot.yml": {"workflow-inventory"},
            ".github/workflows/codeql.yml": {"workflow-inventory"},
            ".github/workflows/desktop-release.yml": {"workflow-inventory"},
            ".github/workflows/pr-size.yml": {"workflow-inventory"},
            ".github/workflows/pr-rules.yml": {"workflow-inventory"},
            ".github/workflows/stale.yml": {"workflow-inventory"},
            ".github/workflows/docker.yml": {"helm-chart", "workflow-inventory"},
            ".github/scripts/contributors.py": {"workflow-inventory"},
            ".github/scripts/stale_prs.py": {"workflow-inventory"},
        }
        for path, expected in cases.items():
            with self.subTest(path=path):
                self.assertEqual(_selected(jobs, path), expected)

    def test_each_sidecar_change_runs_only_its_own_sidecar(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        services = [entry["service"] for entry in _inventory()]
        self.assertEqual(services, sorted(path.parent.name for path in (ROOT / "services").glob("*-auth/Dockerfile")))
        for service in services:
            with self.subTest(service=service):
                legs = {job for job in _selected(jobs, f"services/{service}/test_main.py") if job.startswith("sidecar:")}
                arm = {f"sidecar:{service}:arm64"} if _sidecar_base(service) == "camoufox" else set()
                self.assertEqual(legs, {f"sidecar:{service}"} | arm)
        both = _legs(json.loads(_select_sidecars(["services/tr-auth/main.py", "services/cic-auth/main.py"])["matrix"]))
        self.assertEqual([(leg["service"], leg["arch"]) for leg in both], [("cic-auth", "x86_64"), ("tr-auth", "x86_64")])
        mixed = _select_sidecars(["services/tr-auth/main.py", "services/base/requirements.txt"])
        self.assertEqual(json.loads(mixed["matrix"]), _batches())

    def test_batches_build_each_image_once_per_native_architecture_on_its_own_base(self):
        batches = _batches()
        expected = Counter(
            (s["base"], arch, s["service"]) for s in _inventory()
            for arch in (["x86_64", "aarch64"] if s["base"] == "camoufox" else ["x86_64"])
        )
        sizes = Counter((base, arch) for base, arch, _ in expected)
        self.assertEqual(len(batches), sum((count + 3) // 4 for count in sizes.values()))
        actual = Counter()
        for batch in batches:
            self.assertTrue(1 <= len(batch["services"]) <= 4)
            run = _run_batch(batch)
            self.assertEqual(run.returncode, 0, run.stderr)
            commands = [line for line in run.stdout.splitlines() if line.startswith("make ")]
            self.assertEqual(commands, [
                f"make test-sidecar SIDECAR={name} ARCH={batch['arch']} SKIP_BASE_BUILD=1"
                for name in batch["services"]
            ])
            actual.update((batch["base"], batch["arch"], name) for name in batch["services"])
        self.assertEqual(actual, expected)

    def test_a_folder_cannot_be_split_into_two_image_tests(self):
        selector = _sidecars_module()
        with tempfile.TemporaryDirectory() as directory:
            selector.ROOT = Path(directory)
            folder = selector.ROOT / "services" / "first-auth second-auth"
            folder.mkdir(parents=True)
            (folder / "Dockerfile").write_text("ARG SIDECAR_BASE=picsou-sidecar-python\n", encoding="utf-8")
            with self.assertRaisesRegex(SystemExit, "invalid sidecar name"):
                selector.select(True, [])

    def test_a_failed_image_fails_the_batch_without_hiding_the_other_results(self):
        batch = next(b for b in _batches() if len(b["services"]) >= 3)
        run = _run_batch(batch, fail=batch["services"][1])
        self.assertNotEqual(run.returncode, 0)
        self.assertIn(f"SIDECAR={batch['services'][-1]} ", run.stdout)
        self.assertNotEqual(_run_batch({**batch, "services": []}).returncode, 0)

    def test_a_new_connector_folder_joins_ci_and_publishing_without_a_workflow_change(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / ".github/scripts").mkdir(parents=True)
            (root / ".github/scripts/sidecars.py").write_text(SIDECARS_SCRIPT.read_text(encoding="utf-8"))
            for service, base in (("tr-auth", "chromium"), ("zz-bank-auth", "python")):
                (root / "services" / service).mkdir(parents=True)
                (root / "services" / service / "Dockerfile").write_text(
                    f"ARG SIDECAR_BASE=picsou-sidecar-{base}\nFROM ${{SIDECAR_BASE}}\n"
                )
            (root / "services/base").mkdir()
            (root / "services/base/Dockerfile").write_text("FROM scratch\n")
            script = [sys.executable, str(root / ".github/scripts/sidecars.py")]
            listed = json.loads(subprocess.run(script, capture_output=True, text=True, check=True).stdout)
            published = json.loads(subprocess.run(
                script + ["--publish"], capture_output=True, text=True, check=True,
                env={**os.environ, "GITHUB_REPOSITORY": "o/r"},
            ).stdout)
            (root / "services/broken-auth").mkdir()
            (root / "services/broken-auth/Dockerfile").write_text("FROM python:3.12\n")
            broken = subprocess.run(script, capture_output=True, text=True)

        self.assertEqual(listed, [
            {"service": "tr-auth", "base": "chromium"},
            {"service": "zz-bank-auth", "base": "python"},
        ])
        self.assertIn({
            "name": "zz-bank-auth", "image": "o/r/zz-bank-auth", "context": "services/zz-bank-auth",
            "dockerfile": "services/zz-bank-auth/Dockerfile", "base": "python", "versioned": False,
        }, published)
        self.assertNotEqual(broken.returncode, 0)
        self.assertIn("services/broken-auth/Dockerfile does not name a shared base", broken.stderr)

    def test_the_gate_waits_for_every_blocking_job_and_publishing_waits_for_the_gate(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        self.assertEqual(jobs[GATE]["if"], "always()")
        self.assertEqual(set(jobs[GATE]["needs"]), _gated(jobs) | {SELECTOR})
        self.assertIn(GATE, jobs[PUBLISH]["needs"])

    def test_helm_validation_does_not_block_ci_or_image_publishing(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        self.assertTrue(NON_BLOCKING <= _selectable(jobs))
        for job in (GATE, PUBLISH):
            with self.subTest(job=job):
                self.assertTrue(NON_BLOCKING.isdisjoint(jobs[job]["needs"]))

    def test_the_gate_is_green_only_when_every_selected_job_succeeded(self):
        jobs = _gated(_load(CI_WORKFLOW)["jobs"])
        frontend_only = {"frontend", "e2e"}

        def needs(selected, **results):
            needs = {
                name: {"result": "success" if name in selected else "skipped", "outputs": {}}
                for name in jobs
            }
            outputs = {"all": "false", "jobs": json.dumps(sorted(selected))}
            needs[SELECTOR] = {"result": "success", "outputs": outputs}
            for name, result in results.items():
                needs[name]["result"] = result
            return needs

        selector_failed = {name: {"result": "skipped", "outputs": {}} for name in jobs}
        selector_failed[SELECTOR] = {"result": "failure", "outputs": {}}
        unfiltered = needs(set())
        unfiltered[SELECTOR]["outputs"] = {"all": "true", "jobs": "[]"}
        cases = {
            "everything selected and green": (needs(jobs), True),
            "push run (no filter), a job skipped": (unfiltered, False),
            "frontend change, other jobs skipped": (needs(frontend_only), True),
            "selected job skipped": (needs(frontend_only, e2e="skipped"), False),
            "selected job failed": (needs(frontend_only, e2e="failure"), False),
            "selected job cancelled": (needs(frontend_only, frontend="cancelled"), False),
            "unselected job failed": (needs(frontend_only, **{"backend-rs": "failure"}), False),
            "selector failed": (selector_failed, False),
            "sidecar change, matrix green": (needs({"sidecar", "compose-sidecar-build"}), True),
            "sidecar selected but the matrix skipped": (
                needs({"sidecar", "compose-sidecar-build"}, sidecar="skipped"), False,
            ),
            "one matrix leg failed": (needs({"sidecar"}, sidecar="failure"), False),
            "shared base selected but skipped": (needs({"sidecar-base"}, **{"sidecar-base": "skipped"}), False),
        }
        for case, (state, green) in cases.items():
            with self.subTest(case=case):
                result = _gate(state)
                self.assertEqual(result.returncode == 0, green, result.stderr)

    def test_ci_runs_the_make_targets_contributors_run(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        expected = {
            "backend-rs": ("make lint-backend", "make unit-backend"),
            "frontend": ("make lint-frontend",),
            "e2e": ("make test-e2e",),
            "sidecar-base": ("make test-sidecar-base SKIP_BASE_BUILD=1",),
            "sidecar": ('make test-sidecar SIDECAR="$service" ARCH="$ARCH" SKIP_BASE_BUILD=1 || failed=1',),
            "compose-sidecar-build": ('make build SERVICES="tr-auth bourso-auth amex-auth"',),
        }
        for job, commands in expected.items():
            with self.subTest(job=job):
                lines = [line.strip() for step in jobs[job]["steps"] for line in step.get("run", "").splitlines()]
                for command in commands:
                    self.assertIn(command, lines)

    def test_the_rust_backend_is_tested_on_the_postgres_major_it_ships_with_and_gates_ci(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        postgres = jobs["backend-rs"]["services"]["postgres"]
        major = json.loads(_sidecars("--desktop"))["postgres"]

        self.assertEqual(postgres["image"].split(":")[1].split("-")[0], major)
        # The harness's fixed address (backend-rs/src/testing): trust auth, user picsou.
        self.assertEqual(postgres["ports"], ["127.0.0.1:55432:5432"])
        self.assertEqual(postgres["env"], {"POSTGRES_USER": "picsou", "POSTGRES_HOST_AUTH_METHOD": "trust"})
        self.assertIn("backend-rs", jobs["ci-ok"]["needs"])
        self.assertIn("backend-rs", jobs["docker"]["needs"])

    def test_frontend_ci_splits_lint_and_sharded_unit_tests(self):
        job = _load(CI_WORKFLOW)["jobs"]["frontend"]
        lines = [line.strip() for step in job["steps"] for line in step.get("run", "").splitlines()]

        self.assertEqual(job["strategy"], {"fail-fast": False, "matrix": {"include": [
            {"task": "lint"}, {"task": "test-1", "shard": 1, "total": 2}, {"task": "test-2", "shard": 2, "total": 2},
        ]}})
        # release-deployment no longer runs on every frontend PR, so the lint leg verifies the
        # production Vite bundle directly, after installing deps and running lint/typecheck.
        steps = job["steps"]
        deps_idx = next(i for i, step in enumerate(steps) if "make deps" in step.get("run", ""))
        lint_idx = next(i for i, step in enumerate(steps) if "make lint-frontend" in step.get("run", ""))
        build_idx, build_step = next(
            (i, step) for i, step in enumerate(steps) if "bun run build" in step.get("run", "")
        )
        self.assertEqual(build_step["if"], "matrix.task == 'lint'")
        # The first-load budget checks the bundle the same step just built.
        self.assertIn("bun run build && bun run budget", build_step["run"])
        self.assertLess(deps_idx, lint_idx)
        self.assertLess(lint_idx, build_idx)
        self.assertIn(
            "make unit-frontend SHARD=${{ matrix.shard }}/${{ matrix.total }}"
            " VITEST_JSON=${{ runner.temp }}/vitest-${{ matrix.task }}.json",
            lines,
        )
        upload_step = next(step for step in job["steps"] if "upload-artifact" in step.get("uses", ""))
        self.assertEqual(upload_step["if"], "matrix.task != 'lint' && !cancelled()")
        self.assertIs(upload_step["with"]["overwrite"], True)

    def test_backend_ci_splits_lint_and_sharded_integration_tests_on_both_engines(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        job = jobs["backend-rs"]
        legs = job["strategy"]["matrix"]["include"]

        self.assertIs(job["strategy"]["fail-fast"], False)
        self.assertEqual([leg for leg in legs if "shard" not in leg], [{"task": "lint"}, {"task": "unit"}])
        counts = {}
        for engine, db in (("postgres", None), ("sqlite", "sqlite")):
            shards = [leg for leg in legs if leg["task"].startswith(engine)]
            counts[engine] = len(shards)
            with self.subTest(engine=engine):
                self.assertEqual({leg.get("db") for leg in shards}, {db})
                # Every k of k/n once, and the task name ci-ok groups the outputs by.
                self.assertEqual([(leg["task"], leg["shard"]) for leg in shards],
                                 [(f"{engine}-{k}", f"{k}/{len(shards)}") for k in range(1, len(shards) + 1)])
        self.assertEqual(len(legs), 2 + sum(counts.values()))
        lint_step = next(step for step in job["steps"] if step.get("run", "").strip() == "make lint-backend")
        unit_step = next(step for step in job["steps"] if step.get("run", "").strip() == "make unit-backend")
        self.assertEqual(lint_step["if"], "matrix.task == 'lint'")
        self.assertEqual(unit_step["if"], "matrix.task == 'unit'")
        # tee would hide a failed test without pipefail, which only an explicit `shell: bash` sets.
        shard_step = next(step for step in job["steps"] if "make integration-backend" in step.get("run", ""))
        upload_step = next(step for step in job["steps"] if "upload-artifact" in step.get("uses", ""))
        self.assertEqual(shard_step["if"], "matrix.shard != ''")
        # A failed shard keeps its output too, and a re-run of that job may upload the name again.
        self.assertEqual(upload_step["if"], "matrix.shard != '' && !cancelled()")
        self.assertIs(upload_step["with"]["overwrite"], True)
        self.assertEqual(shard_step["run"].splitlines(), [
            "set -o pipefail",
            'make integration-backend DB=${{ matrix.db }} SHARD=${{ matrix.shard }} 2>&1 | tee "$RUNNER_TEMP/tests.txt"',
        ])
        # lint keeps clippy rmeta in its own cache; unit writes the shared test rlib cache for all shards.
        cache_step = next(step for step in job["steps"] if "rust-cache" in step.get("uses", ""))
        self.assertEqual(
            cache_step["with"]["shared-key"],
            "${{ matrix.task == 'lint' && 'backend-rs-lint' || 'backend-rs' }}",
        )
        self.assertEqual(
            cache_step["with"]["save-if"],
            "${{ github.event_name == 'push' && github.ref_type == 'branch' && (matrix.task == 'lint' || matrix.task == 'unit') }}",
        )
        # ci-ok expects the outputs of exactly these legs.
        self.assertIn(
            'python3 .github/scripts/backend_shards.py check "$RUNNER_TEMP/backend-rs" '
            + " ".join(f"{engine}={count}" for engine, count in counts.items()),
            _run_commands(jobs["ci-ok"]),
        )

    def test_no_pull_request_or_tag_saves_a_rust_cache(self):
        # A cache saved by a pull request is visible to that pull request alone and counts
        # against the repository's 10 GB.
        steps = [(name, step) for name, job in _load(CI_WORKFLOW)["jobs"].items()
                 for step in job.get("steps", []) if "rust-cache" in step.get("uses", "")]

        self.assertEqual({name for name, _ in steps}, {"backend-rs", "desktop", "desktop-windows", "desktop-macos"})
        for name, step in steps:
            with self.subTest(job=name):
                # The desktop jobs also save from the nightly run, the only one of main that builds macOS.
                saved_by = "github.event_name != 'pull_request'" if name in DESKTOP_JOBS else "github.event_name == 'push'"
                self.assertIn(f"{saved_by} && github.ref_type == 'branch'", step["with"]["save-if"])

    def test_the_demo_playwright_suite_runs_once(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        running = [name for name, job in jobs.items() if "test:e2e" in _run_commands(job)]

        self.assertEqual(running, ["e2e"])

    def test_only_the_ci_probe_installs_chromium_and_only_branches_save_it(self):
        steps = _load(CI_WORKFLOW)["jobs"]["e2e"]["steps"]
        restore, save = [s for s in steps if s.get("with", {}).get("path") == "~/.cache/ms-playwright"]
        self.assertIn("playwright-core/browsers.json", restore["with"]["key"])
        self.assertTrue(restore["uses"].startswith("actions/cache/restore@"))
        self.assertTrue(save["uses"].startswith("actions/cache/save@"))
        self.assertEqual(save["with"]["key"], "${{ steps.browsers.outputs.cache-primary-key }}")
        self.assertEqual(save["if"], "github.event_name == 'push' && github.ref_type == 'branch' "
                         "&& steps.browsers.outputs.cache-hit != 'true'")
        install = next(s for s in steps if "playwright install --only-shell chromium" in s.get("run", ""))
        probe = next(s for s in steps if s.get("id") == "chromium-probe")
        suite = next(s for s in steps if s.get("run") == "make test-e2e")
        order = [steps.index(s) for s in (restore, install, probe, save, suite)]
        self.assertEqual(order, sorted(order))
        local = _expand("make test-e2e PLAYWRIGHT_READY=0")
        ci = _expand(f"make test-e2e PLAYWRIGHT_READY={suite['env']['PLAYWRIGHT_READY']}")
        self.assertIn("playwright install", local)
        self.assertNotIn("playwright install", ci)
        for commands in (local, ci):
            self.assertEqual(commands.count("VITE_DEMO_MODE=true bun run test:e2e"), 1)

    def test_precompressed_installers_keep_their_files_without_recompression(self):
        ci = _load(CI_WORKFLOW)["jobs"]
        release = _load(ROOT / ".github/workflows/desktop-release.yml")["jobs"]
        for job in (ci["desktop-windows"], ci["desktop-macos"], release["build"]):
            upload, = [s["with"] for s in job["steps"] if "upload-artifact@" in s.get("uses", "")]
            self.assertEqual(upload["compression-level"], 0)
            self.assertEqual(upload["if-no-files-found"], "error")

    def test_frontend_jobs_restore_bun_downloads_before_installing(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        bun_jobs = {
            name for name, job in jobs.items()
            if any("bun install" in _expand(step.get("run", "")) for step in job.get("steps", []))
        }
        self.assertEqual(bun_jobs, {"frontend", "e2e", "desktop-windows", "desktop-macos"})
        for name in sorted(bun_jobs):
            with self.subTest(job=name):
                steps = jobs[name]["steps"]
                install = next(
                    index for index, step in enumerate(steps)
                    if "bun install" in _expand(step.get("run", ""))
                )
                caches = [
                    (index, step) for index, step in enumerate(steps)
                    if step.get("with", {}).get("path") == "~/.bun/install/cache"
                ]
                self.assertEqual(len(caches), 2, f"{name} must have branch save and non-branch restore bun cache steps")
                save_idx, save_step = next(
                    (i, s) for i, s in caches if s.get("uses", "").startswith("actions/cache@")
                )
                restore_idx, restore_step = next(
                    (i, s) for i, s in caches if s.get("uses", "").startswith("actions/cache/restore@")
                )
                self.assertLess(save_idx, install)
                self.assertLess(restore_idx, install)
                self.assertEqual(save_step["if"], "github.event_name == 'push' && github.ref_type == 'branch'")
                self.assertEqual(restore_step["if"], "github.event_name != 'push' || github.ref_type != 'branch'")
                expected_key = "bun-${{ runner.os }}-${{ hashFiles('frontend/bun.lock') }}"
                self.assertEqual(save_step["with"]["key"], expected_key)
                self.assertEqual(restore_step["with"]["key"], expected_key)
                self.assertNotIn("restore-keys", save_step["with"])
                self.assertEqual(restore_step["with"]["restore-keys"], "bun-${{ runner.os }}-")

    def test_no_pull_request_or_tag_saves_the_desktop_cargo_registry_cache(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        expected_path = "~/.cargo/registry/index\n~/.cargo/registry/cache\n"
        expected_key = "cargo-registry-${{ runner.os }}-${{ hashFiles('desktop/src-tauri/Cargo.lock') }}"
        for name in sorted(DESKTOP_JOBS):
            with self.subTest(job=name):
                steps = jobs[name]["steps"]
                lookup_idx, lookup_step = next(
                    (i, s) for i, s in enumerate(steps)
                    if s.get("id") == "cargo-registry-cache"
                )
                save_idx, save_step = next(
                    (i, s) for i, s in enumerate(steps)
                    if s.get("uses", "").startswith("actions/cache/save@")
                )
                build_idx = next(
                    i for i, s in enumerate(steps)
                    if "cargo build" in s.get("run", "") or "@tauri-apps/cli@" in s.get("run", "")
                )
                self.assertLess(lookup_idx, build_idx)
                self.assertLess(build_idx, save_idx)
                self.assertTrue(lookup_step["uses"].startswith("actions/cache/restore@"))
                self.assertEqual(lookup_step["if"], "github.event_name != 'pull_request' && github.ref_type == 'branch'")
                self.assertIs(lookup_step["with"]["lookup-only"], True)
                self.assertEqual(lookup_step["with"]["path"], expected_path)
                self.assertEqual(lookup_step["with"]["key"], expected_key)
                self.assertEqual(
                    save_step["if"],
                    "github.event_name != 'pull_request' && github.ref_type == 'branch' "
                    "&& steps.cargo-registry-cache.outputs.cache-hit != 'true'",
                )
                self.assertEqual(save_step["with"]["path"], expected_path)
                self.assertEqual(save_step["with"]["key"], expected_key)


def _dockerfile_stages(path):
    stages = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("FROM "):
            stages.append([])
        if stages and line.strip() and not line.lstrip().startswith("#"):
            stages[-1].append(line)
    return stages


class JobTimeoutTest(unittest.TestCase):
    """A hung step otherwise holds a runner for GitHub's 6-hour default."""

    # Minutes a job may be given: about twice its slowest observed run. Per job overrides the file's cap.
    FILE_CAP = {"ci.yml": 20, "codeql.yml": 60, "docker.yml": 30, "desktop-release.yml": 40, "stale.yml": 10,
                "pr-rules.yml": 5, "issue-labels.yml": 5,
                 "pr-triage.yml": 5, "prepare-release.yml": 5, "dependabot-merge.yml": 5,
                 "nightly.yml": 10}
    JOB_CAP = {
        ("ci.yml", "e2e"): 30,  # bimodal: most runs take 2 min, the slow tail 9-15 min
        # The Rust jobs with no dependency cache; a backend-rs leg then takes 10 min, under the file's cap.
        ("ci.yml", "desktop"): 40,  # 12-15 min
        ("ci.yml", "desktop-windows"): 40,  # 18-23 min, the cache save included
        ("ci.yml", "desktop-macos"): 40,  # 11-16 min
    }

    def test_every_job_has_a_bounded_timeout(self):
        workflows = sorted((ROOT / ".github/workflows").glob("*.yml"))
        self.assertEqual({w.name for w in workflows} - set(self.FILE_CAP) - {"pr-size.yml"}, set(), "give the new workflow a cap")
        for workflow in workflows:
            for name, job in _load(workflow)["jobs"].items():
                if "uses" in job:
                    continue  # actionlint rejects timeout-minutes on a job that calls a reusable workflow
                with self.subTest(workflow=workflow.name, job=name):
                    timeout = job.get("timeout-minutes")
                    self.assertIs(type(timeout), int)  # not a bool, a string or an expression
                    self.assertGreater(timeout, 0)
                    cap = self.JOB_CAP.get((workflow.name, name), self.FILE_CAP.get(workflow.name, 20))
                    self.assertLessEqual(timeout, cap)


class AppImageBuildTest(unittest.TestCase):
    def test_only_the_runtime_stage_is_built_per_target_platform(self):
        *build, runtime = _dockerfile_stages(APP_DOCKERFILE)
        self.assertEqual(len(build), 2)
        for stage in build:
            with self.subTest(stage=stage[0]):
                self.assertTrue(stage[0].startswith("FROM --platform=$BUILDPLATFORM "))
        self.assertNotIn("--platform", runtime[0])

    def test_a_backend_source_change_keeps_the_compiled_dependencies(self):
        _, backend, _ = _dockerfile_stages(APP_DOCKERFILE)
        builds = [index for index, line in enumerate(backend) if "cargo build" in line]
        manifests, sources = (next(index for index, line in enumerate(backend) if line.startswith(copy))
                              for copy in ("COPY backend-rs/Cargo.toml backend-rs/Cargo.lock ", "COPY backend-rs/ "))

        # The dependencies build from the manifests, before the sources arrive.
        self.assertEqual(len(builds), 2)
        self.assertLess(manifests, builds[0])
        self.assertLess(builds[0], sources)
        self.assertLess(sources, builds[1])
        # What the stand-in sources built must not pass for the real crate.
        between = "\n".join(backend[builds[0]:sources])
        self.assertIn('cargo clean --release --package picsou --target "$CARGO_BUILD_TARGET"', between)
        self.assertIn('[ ! -e "target/$CARGO_BUILD_TARGET/release/picsou" ]', between)

    def test_a_version_bump_keeps_the_dependency_layers(self):
        install = re.compile(r"^RUN .*(bun install|dependency:go-offline|apt-get install)")
        version = re.compile(r"^ARG (APP_VERSION|VITE_)")
        for stage in _dockerfile_stages(APP_DOCKERFILE):
            installs = [index for index, line in enumerate(stage) if install.search(line)]
            for index, line in enumerate(stage):
                if version.search(line):
                    with self.subTest(stage=stage[0], arg=line):
                        self.assertGreater(index, max(installs, default=-1))


def _sidecar_base(service):
    """The shared base target a sidecar Dockerfile builds on."""
    text = (ROOT / "services" / service / "Dockerfile").read_text(encoding="utf-8")
    match = re.search(r"(?m)^ARG SIDECAR_BASE=picsou-sidecar-(python|chromium|camoufox)$", text)
    return match.group(1) if match else None


def _shared_base_services():
    return sorted(
        path.parent.name
        for path in (ROOT / "services").glob("*-auth/Dockerfile")
    )


def _shipped_sidecars():
    """The sidecars that are published and that Compose builds: all but the reference connector."""
    return [service for service in _shared_base_services() if service != REFERENCE]


class SharedSidecarBaseTest(unittest.TestCase):
    def test_every_sidecar_builds_on_a_shared_base(self):
        services = _shared_base_services()
        self.assertEqual(len(services), len(list((ROOT / "services").glob("*-auth/Dockerfile"))))
        for service in services:
            with self.subTest(service=service):
                text = (ROOT / "services" / service / "Dockerfile").read_text(encoding="utf-8")
                self.assertIsNotNone(_sidecar_base(service))
                self.assertRegex(text, r"(?m)^FROM \$\{SIDECAR_BASE\}$")
                self.assertNotIn("playwright install", text)
                if service in {"amex-auth", "revolut-auth"}:
                    # The two sidecars with their own pin: uvicorn needs `websockets` for the
                    # VNC view, and the shared base ships none (docs/decisions/2026-11-26-amex-remote-browser-login.md).
                    self.assertIn("pip install --no-cache-dir -r /tmp/requirements.txt", text)
                    self.assertRegex((ROOT / "services" / service / "requirements.txt").read_text(encoding="utf-8"),
                                     r"(?m)^websockets==\d+\.\d+(\.\d+)?$")
                else:
                    self.assertNotIn("pip install", text)
                    self.assertFalse((ROOT / "services" / service / "requirements.txt").exists())

    def test_browser_sidecars_use_the_chromium_base_and_the_others_the_python_base(self):
        uses_playwright = {
            service
            for service in _shared_base_services()
            if any(
                # The shared bpce package drives the BPCE login in Chromium.
                re.search(r"(?m)^\s*(from|import) (playwright|bpce)\b", path.read_text(encoding="utf-8"))
                for path in (ROOT / "services" / service).glob("*.py")
                if not path.name.startswith("test_")
            )
        }
        for service in _shared_base_services():
            with self.subTest(service=service):
                if service in {"bnp-auth", "bricks-auth", "premiere-brique-auth"}:
                    expected = "camoufox"
                else:
                    expected = "chromium" if service in uses_playwright else "python"
                self.assertEqual(_sidecar_base(service), expected)

    def test_publish_passes_each_sidecar_its_base_by_digest(self):
        workflow = _load(DOCKER_WORKFLOW)
        self.assertEqual(workflow["jobs"]["build"]["needs"], "base")
        outputs = workflow["jobs"]["base"]["outputs"]
        self.assertTrue({"python", "chromium", "camoufox"} <= set(outputs))
        steps = {step.get("id"): step for step in workflow["jobs"]["base"]["steps"]}
        for target in ("python", "chromium", "camoufox"):
            with self.subTest(target=target):
                self.assertEqual(steps[target]["with"]["target"], target)
                self.assertEqual(steps[target]["with"]["context"], "services/base")
                self.assertIn(f"steps.{target}.outputs.digest", steps["refs"]["env"][f"{target.upper()}_REF"])
        build_args = next(
            step["with"]["build-args"]
            for step in workflow["jobs"]["build"]["steps"]
            if step.get("name") == "Build and push"
        )
        self.assertIn("needs.base.outputs[matrix.base]", build_args)
        matrix = {
            entry["name"]: entry
            for entry in json.loads(_sidecars("--publish", env={"GITHUB_REPOSITORY": "o/r"}))
        }
        self.assertEqual(workflow["jobs"]["base"]["outputs"]["matrix"], "${{ steps.matrix.outputs.matrix }}")
        self.assertEqual(
            {matrix[service]["base"] for service in ("bnp-auth", "bricks-auth", "premiere-brique-auth")},
            {"camoufox"},
        )
        self.assertEqual({matrix[service]["base"] for service in ("amex-auth", "revolut-auth")}, {"python"})
        for service in _shipped_sidecars():
            with self.subTest(service=service):
                self.assertEqual(matrix[service].get("base"), _sidecar_base(service))

    def test_ci_builds_the_base_before_each_sidecar_image(self):
        steps = _load(CI_WORKFLOW)["jobs"]["sidecar"]["steps"]
        base_idx = next(i for i, s in enumerate(steps) if "build-push-action" in s.get("uses", ""))
        run_idx = next(i for i, s in enumerate(steps) if "test-sidecar" in s.get("run", ""))
        self.assertLess(base_idx, run_idx)
        self.assertEqual(steps[base_idx]["with"]["context"], "services/base")
        self.assertEqual(steps[base_idx]["with"]["target"], "${{ matrix.base }}")
        self.assertEqual(steps[base_idx]["with"]["tags"], "picsou-sidecar-${{ matrix.base }}")
        self.assertIs(steps[base_idx]["with"]["load"], True)

        for service in _shared_base_services():
            target = _sidecar_base(service)
            with self.subTest(service=service):
                self.assertIn(f"--tag picsou-{service}:test", _sidecar_steps(service))
                local = _expand(f"make test-sidecar SIDECAR={service}")
                base = f"docker build --target {target} --tag picsou-sidecar-{target} services/base"
                self.assertIn(base, local)
                self.assertLess(local.index(base), local.index(f"--tag picsou-{service}:test"))

    def test_compose_builds_the_base_for_each_sidecar(self):
        for path in [DOCKER_COMPOSE]:
            compose = _load(path)["services"]
            for target in ("python", "chromium", "camoufox"):
                with self.subTest(compose_file=path.relative_to(ROOT), base=target):
                    base = compose[f"sidecar-{target}"]
                    self.assertEqual(base["build"]["target"], target)
                    self.assertTrue(base["build"]["context"].endswith("services/base"))
                    # Active with any sidecar built on it, never alone: `pull` without a
                    # profile must not fetch a base, and a sidecar's `service:` context
                    # must always resolve.
                    users = {s for s in _shipped_sidecars() if _sidecar_base(s) == target}
                    self.assertEqual(
                        set(base["profiles"]),
                        {compose[s]["profiles"][0] for s in users} | {"all-connectors"},
                    )
                    self.assertEqual(base["scale"], 0)
                    self.assertEqual(base["image"], f"ghcr.io/cloeille/picsou-finance/sidecar-{target}:${{PICSOU_TAG:-latest}}")
            for service in _shipped_sidecars():
                target = _sidecar_base(service)
                with self.subTest(compose_file=path.relative_to(ROOT), service=service):
                    build = compose[service]["build"]
                    self.assertEqual(build["args"]["SIDECAR_BASE"], f"sidecar-{target}")
                    self.assertEqual(
                        build["additional_contexts"][f"sidecar-{target}"],
                        f"service:sidecar-{target}",
                    )


class DesktopManifestTest(unittest.TestCase):
    def test_desktop_pins_are_read_from_the_docker_files(self):
        manifest = json.loads(_sidecars("--desktop"))

        self.assertNotIn("java", manifest)
        self.assertRegex(manifest["postgres"], r"^\d+$")
        self.assertRegex(manifest["python"], r"^3\.\d+$")
        self.assertRegex(manifest["playwright"], r"^\d+\.\d+\.\d+$")
        self.assertIn(f"playwright=={manifest['playwright']}\n",
                      (ROOT / "services/base/requirements-chromium.txt").read_text(encoding="utf-8"))

    def test_amex_is_never_bundled_in_the_desktop_even_on_the_python_base(self):
        # The desktop serves AMEX through its WebView bridge (`PROVIDED_SERVICES`); this sidecar
        # needs Firefox and Xvnc, which the desktop does not ship.
        manifest = {s["service"]: s for s in json.loads(_sidecars("--desktop"))["sidecars"]}
        self.assertEqual(manifest["amex-auth"]["base"], "python")
        self.assertIn('"amex-auth"', (ROOT / "desktop/src-tauri/src/webview_bank/mod.rs").read_text(encoding="utf-8"))
        # Its tests still run in the `sidecar` job, which is all a change here has to trigger.
        self.assertIs(manifest["amex-auth"]["desktop"], False)
        selection = _select_sidecars(["services/amex-auth/main.py"], changes=["sidecar"])
        self.assertEqual(json.loads(selection["jobs"]), ["sidecar"])

    def test_every_sidecar_is_listed_and_only_camoufox_ones_are_left_out(self):
        manifest = json.loads(_sidecars("--desktop"))

        self.assertEqual([(s["service"], s["base"]) for s in manifest["sidecars"]],
                         [(s["service"], s["base"]) for s in _inventory()])
        for sidecar in manifest["sidecars"]:
            with self.subTest(sidecar=sidecar["service"]):
                self.assertEqual(sidecar["desktop"], sidecar["base"] != "camoufox" and sidecar["service"] not in {"amex-auth", "revolut-auth"})

    def test_a_moved_pin_fails_loudly_instead_of_shipping_a_stale_version(self):
        good = {
            "docker/docker-compose.yml": "services:\n  db:\n    image: postgres:16-alpine\n",
            "services/base/Dockerfile": "FROM python:3.12-slim AS python\n",
            "services/base/requirements-chromium.txt": "playwright==1.64.1\n",
        }
        broken = {
            "docker/docker-compose.yml": "services:\n  db:\n    image: mariadb:11\n",
            "services/base/Dockerfile": "FROM debian:bookworm AS python\n",
            "services/base/requirements-chromium.txt": "playwright>=1.64\n",
        }
        for path in good:
            with self.subTest(pin=path), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                (root / ".github/scripts").mkdir(parents=True)
                (root / ".github/scripts/sidecars.py").write_text(SIDECARS_SCRIPT.read_text(encoding="utf-8"))
                (root / "services").mkdir()
                for name, text in {**good, path: broken[path]}.items():
                    (root / name).parent.mkdir(parents=True, exist_ok=True)
                    (root / name).write_text(text)
                result = subprocess.run([sys.executable, str(root / ".github/scripts/sidecars.py"), "--desktop"],
                                        capture_output=True, text=True)

                self.assertNotEqual(result.returncode, 0)
                self.assertIn(f"{path} no longer matches", result.stderr)


def _eval_gha_expr(expr, ctx):
    """Evaluates the subset of GitHub Actions expressions used in cache and scheduling fields."""
    tokens = re.findall(
        r"'[^']*'|&&|\|\||==|!=|[!(),]|[A-Za-z_][A-Za-z0-9_.-]*|\d+",
        expr,
    )
    pos = 0

    def peek():
        return tokens[pos] if pos < len(tokens) else None

    def take(expected=None):
        nonlocal pos
        tok = tokens[pos]
        if expected is not None and tok != expected:
            raise AssertionError(f"expected {expected!r}, got {tok!r} in {expr!r}")
        pos += 1
        return tok

    def truthy(val):
        return bool(val)

    def lookup(path):
        cur = ctx
        for part in path.split("."):
            cur = cur.get(part, "") if isinstance(cur, dict) else ""
        return cur

    def parse_or():
        val = parse_and()
        while peek() == "||":
            take("||")
            rhs = parse_and()
            val = val if truthy(val) else rhs
        return val

    def parse_and():
        val = parse_cmp()
        while peek() == "&&":
            take("&&")
            rhs = parse_cmp()
            val = rhs if truthy(val) else val
        return val

    def parse_cmp():
        val = parse_unary()
        while peek() in ("==", "!="):
            op = take()
            rhs = parse_unary()
            eq = (val or "") == (rhs or "") if isinstance(val, str) or isinstance(rhs, str) else val == rhs
            val = eq if op == "==" else not eq
        return val

    def parse_unary():
        if peek() == "!":
            take("!")
            return not truthy(parse_unary())
        return parse_primary()

    def parse_primary():
        tok = peek()
        if tok == "(":
            take("(")
            val = parse_or()
            take(")")
            return val
        if tok is not None and tok.startswith("'"):
            take()
            return tok[1:-1]
        if tok is not None and tok.isdigit():
            return int(take())
        ident = take()
        if peek() == "(":
            take("(")
            args = []
            if peek() != ")":
                args.append(parse_or())
                while peek() == ",":
                    take(",")
                    args.append(parse_or())
            take(")")
            if ident == "format":
                template, *rest = args
                return template.format(*rest)
            if ident == "fromJSON":
                return json.loads(args[0])
            if ident == "contains":
                return args[1] in args[0]
            raise AssertionError(f"unsupported function {ident!r} in {expr!r}")
        return lookup(ident)

    result = parse_or()
    if pos != len(tokens):
        raise AssertionError(f"unparsed tokens {tokens[pos:]!r} in {expr!r}")
    return result


def _eval_gha_lines(value, ctx):
    """Evaluates a workflow input (possibly multiline with ${{ ... }}) to non-empty lines."""
    if not value:
        return []

    def sub(match):
        val = _eval_gha_expr(match.group(1).strip(), ctx)
        return "" if val in (None, False, "") else str(val)

    rendered = re.sub(r"\$\{\{(.*?)\}\}", sub, str(value), flags=re.DOTALL)
    return [line.strip() for line in rendered.splitlines() if line.strip()]


class RunnerBudgetTest(unittest.TestCase):
    def test_only_wide_selections_limit_the_sidecar_batches(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        wide = jobs[SELECTOR]["outputs"]["wide"]
        limit = jobs["sidecar"]["strategy"]["max-parallel"]
        for outcome, selected, expected in [
            ("skipped", [], 2),  # branch, tag or PR too large for the files API
            ("success", ["backend-rs", "sidecar"], 2),
            ("success", ["backend-rs"], 6),
            ("success", ["sidecar", "compose-sidecar-build"], 6),
        ]:
            with self.subTest(outcome=outcome, selected=selected):
                steps = {"filter": {"outcome": outcome}, "sidecars": {"outputs": {"jobs": json.dumps(selected)}}}
                value = _eval_gha_expr(wide[3:-2], {"steps": steps})
                changes = {"outputs": {"wide": json.dumps(value)}}
                self.assertEqual(_eval_gha_expr(limit[3:-2], {"needs": {"changes": changes}}), expected)

    def test_job_pairs_never_replace_a_pending_check_or_cross_runs(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        cases = subprocess.check_output([sys.executable, str(ROOT / ".github/scripts/release_cases.py")], text=True)
        smoke = json.loads(cases.removeprefix("release-cases="))

        def groups(run, wide):
            shared = {}
            for name in sorted(_selectable(jobs) - {"sidecar"}):
                job = jobs[name]
                tasks = job.get("strategy", {}).get("matrix", {}).get("include", [{}]).copy()
                if name == "release-deployment":
                    tasks.extend({"task": case} for case in smoke)
                for task in tasks:
                    leg = name + ("/" + task["task"] if task else "")
                    ctx = {"github": {"run_id": run}, "matrix": task,
                           "needs": {"changes": {"outputs": {"wide": json.dumps(wide)}}}}
                    if "concurrency" in job:
                        self.assertIsInstance(job["concurrency"], str)
                        key, = _eval_gha_lines(job["concurrency"], ctx)
                        key = key.lower()  # GitHub compares group names case-insensitively.
                    else:
                        key = f"{run}/{leg}"
                    shared.setdefault(key, []).append(leg)
            return shared

        full = groups(101, True)
        self.assertTrue(full.keys().isdisjoint(groups(102, True)))
        self.assertNotIn("concurrency", jobs["sidecar"])
        self.assertEqual(sorted(members for members in full.values() if len(members) > 1), [
            ["backend-rs/lint", "frontend/lint"],
            ["compose-sidecar-build", "sidecar-base"],
            ["docker-compose", "release-deployment/unit"],
            ["e2e", "workflow-inventory"],
        ])
        self.assertTrue(all(len(members) == 1 for members in groups(101, False).values()))
        # A new shard or smoke case must fit the budget too. The tag skips desktop CI.
        self.assertLessEqual(len(full) + min(2, len(_batches())), 20)
        signed = _load(CI_WORKFLOW.with_name("desktop-release.yml"))["jobs"]["build"]
        self.assertLessEqual(len(full) - len(DESKTOP_JOBS) + 2 + len(signed["strategy"]["matrix"]["include"]), 20)

    def test_codeql_and_docker_bound_their_own_matrices_without_fail_fast(self):
        analysis = _load(CODEQL_WORKFLOW)["jobs"]["analyze"]["strategy"]
        publish = _load(DOCKER_WORKFLOW)["jobs"]["build"]["strategy"]
        self.assertIs(analysis["fail-fast"], False)
        self.assertIs(publish["fail-fast"], False)
        self.assertEqual(publish["max-parallel"], 12)
        languages = ["javascript-typescript", "python", "actions"]
        for selected, limit in [(languages, 3), (["rust", *languages], 2)]:
            matrix = json.dumps([{"language": lang, "build-mode": "none"} for lang in selected])
            ctx = {"needs": {"select": {"outputs": {"matrix": matrix}}}}
            self.assertEqual(_eval_gha_expr(analysis["max-parallel"][3:-2], ctx), limit)


# What `changes` (ci.yml) and `base` (docker.yml) name the layer caches for a repository o/r.
BUILDCACHE = "ghcr.io/o/r:buildcache"
MAIN_PUSH = {"event_name": "push", "ref_type": "branch", "ref": "refs/heads/main"}
OTHER_EVENTS = {
    "tag push": {"event_name": "push", "ref_type": "tag", "ref": "refs/tags/1.3.12"},
    "release branch push": {"event_name": "push", "ref_type": "branch", "ref": "refs/heads/release/1.3"},
    "pull request": {"event_name": "pull_request", "ref_type": "branch", "ref": "refs/pull/1/merge"},
}


def _buildkit_steps():
    """Every build-push-action step of ci.yml and docker.yml, once per matrix entry its job builds."""
    cases = subprocess.check_output([sys.executable, str(ROOT / ".github/scripts/release_cases.py")], text=True)
    matrices = {
        ("ci.yml", "release-deployment"): [{"task": case} for case in json.loads(cases.removeprefix("release-cases="))],
        ("ci.yml", "sidecar"): [{"base": base} for base in sorted({batch["base"] for batch in _batches()})],
        ("docker.yml", "build"): json.loads(_sidecars("--publish", env={"GITHUB_REPOSITORY": "o/r"})),
    }
    for path in (CI_WORKFLOW, DOCKER_WORKFLOW):
        for job_name, job in _load(path)["jobs"].items():
            for step in job.get("steps", []):
                if "build-push-action" in step.get("uses", ""):
                    for matrix in matrices.get((path.name, job_name), [{}]):
                        label = "/".join(str(v) for k, v in matrix.items() if k in ("task", "base", "name"))
                        yield f"{path.name} {job_name} {step.get('id') or step['name']} {label}".strip(), step, matrix


def _cache_context(github, matrix, jobs="[]"):
    outputs = {"buildcache": BUILDCACHE}
    return {
        "github": github, "matrix": matrix,
        "steps": {"names": {"outputs": outputs}},
        "needs": {"base": {"outputs": outputs}, "changes": {"outputs": {**outputs, "jobs": jobs}}},
    }


def _step_outputs(step, env):
    """Runs a workflow step's script and returns what it wrote to $GITHUB_OUTPUT."""
    with tempfile.NamedTemporaryFile(mode="r") as output:
        subprocess.run(["bash", "-e", "-c", step["run"]], env={**os.environ, **env, "GITHUB_OUTPUT": output.name},
                       check=True, capture_output=True)
        return dict(line.rstrip("\n").split("=", 1) for line in output)


class LayerCacheTest(unittest.TestCase):
    """BuildKit layers live in GHCR tags, not in the 10 GB Actions cache, whose LRU eviction deleted
    blobs the BuildKit indexes still listed (docs/decisions/2026-12-14-buildkit-layer-cache-in-ghcr.md)."""

    def test_buildkit_layers_never_use_the_actions_cache(self):
        for label, step, matrix in _buildkit_steps():
            for event, github in {"main push": MAIN_PUSH, **OTHER_EVENTS}.items():
                with self.subTest(step=label, event=event):
                    for field in ("cache-from", "cache-to"):
                        self.assertNotIn("type=gha", str(step["with"].get(field, "")))
                        for line in _eval_gha_lines(step["with"].get(field), _cache_context(github, matrix)):
                            self.assertTrue(line.startswith(f"type=registry,ref={BUILDCACHE}-"), line)

    def test_only_pushes_to_main_write_the_layer_caches(self):
        written = {}
        for label, step, matrix in _buildkit_steps():
            cache_to = step["with"].get("cache-to")
            for event, github in OTHER_EVENTS.items():
                # A pull request that changes the image's dependencies writes nothing either:
                # its cache would count against the 10 GB and be visible to that pull request alone.
                for jobs in ("[]", '["release-deployment"]'):
                    with self.subTest(step=label, event=event, jobs=jobs):
                        self.assertEqual(_eval_gha_lines(cache_to, _cache_context(github, matrix, jobs)), [])
            if lines := _eval_gha_lines(cache_to, _cache_context(MAIN_PUSH, matrix)):
                written[label] = lines

        export = "type=registry,ref=" + BUILDCACHE + "-{},mode=max,ignore-error=true"
        self.assertEqual(written, {
            "docker.yml base python": [export.format("sidecar-python")],
            "docker.yml base chromium": [export.format("sidecar-chromium")],
            "docker.yml base camoufox": [export.format("sidecar-camoufox")],
            "docker.yml build Build and push app": [export.format("app")],
            "docker.yml build Build and push demo": [export.format("demo")],
            "ci.yml release-deployment Build the real release image for migration smoke tests http":
                [export.format("release-smoke")],
        })

    def test_every_layer_cache_read_is_one_main_writes(self):
        def refs(field, github):
            return {
                line.split(",")[0].removeprefix("type=registry,ref=")
                for _, step, matrix in _buildkit_steps()
                for line in _eval_gha_lines(step["with"].get(field), _cache_context(github, matrix))
            }

        written = refs("cache-to", MAIN_PUSH)
        # A read of a tag nobody writes misses on every run; a tag nobody reads is storage for nothing.
        self.assertEqual(refs("cache-from", MAIN_PUSH), written)
        self.assertEqual(refs("cache-from", OTHER_EVENTS["pull request"]), written)

    @unittest.skipUnless(BASH_HAS_CASE_EXPANSION, "the steps use ${VAR,,}, which needs bash 4 (macOS ships 3.2)")
    def test_both_workflows_name_the_same_lowercase_layer_caches(self):
        ci = _load(CI_WORKFLOW)["jobs"]["changes"]
        docker = _load(DOCKER_WORKFLOW)["jobs"]["base"]
        self.assertEqual(ci["outputs"]["buildcache"], "${{ steps.buildcache.outputs.ref }}")
        self.assertEqual(docker["outputs"]["buildcache"], "${{ steps.names.outputs.buildcache }}")
        env = {"GITHUB_REPOSITORY": "Owner/Repo", "REGISTRY": _load(DOCKER_WORKFLOW)["env"]["REGISTRY"]}
        ci_step = next(s for s in ci["steps"] if s.get("id") == "buildcache")
        docker_step = next(s for s in docker["steps"] if s.get("id") == "names")

        self.assertEqual(_step_outputs(ci_step, env)["ref"], "ghcr.io/owner/repo:buildcache")
        self.assertEqual(_step_outputs(docker_step, env)["buildcache"], "ghcr.io/owner/repo:buildcache")

    def test_only_the_exporting_leg_logs_in_with_a_write_token(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        steps = jobs["release-deployment"]["steps"]
        login = next(i for i, s in enumerate(steps) if "login-action" in s.get("uses", ""))
        build = next(i for i, s in enumerate(steps) if "build-push-action" in s.get("uses", ""))
        self.assertLess(login, build)
        self.assertEqual(jobs["release-deployment"]["permissions"], {"contents": "read", "packages": "write"})
        cases = json.loads(subprocess.check_output(
            [sys.executable, str(ROOT / ".github/scripts/release_cases.py")], text=True).removeprefix("release-cases="))
        for github in (MAIN_PUSH, *OTHER_EVENTS.values()):
            for task in cases:
                with self.subTest(event=github["ref"], task=task):
                    ctx = _cache_context(github, {"task": task})
                    exports = bool(_eval_gha_lines(steps[build]["with"]["cache-to"], ctx))
                    self.assertEqual(_eval_gha_expr(steps[login]["if"], ctx), exports)

        # Elsewhere in CI, a token that can write packages goes only to the publish workflow.
        writers = {name for name, job in jobs.items() if job.get("permissions", {}).get("packages") == "write"}
        self.assertEqual(writers, {"release-deployment", "docker"})
        logins = [name for name, job in jobs.items() for s in job.get("steps", []) if "login-action" in s.get("uses", "")]
        self.assertEqual(logins, ["release-deployment"])

    def test_thin_sidecars_skip_the_layer_cache_and_app_imports_release_smoke(self):
        build_step = next(s for s in _load(DOCKER_WORKFLOW)["jobs"]["build"]["steps"] if "build-push-action" in s.get("uses", ""))
        for entry in json.loads(_sidecars("--publish", env={"GITHUB_REPOSITORY": "o/r"})):
            ctx = _cache_context(MAIN_PUSH, entry)
            cache_from = _eval_gha_lines(build_step["with"].get("cache-from"), ctx)
            cache_to = _eval_gha_lines(build_step["with"].get("cache-to"), ctx)
            with self.subTest(name=entry["name"]):
                if entry["name"] == "app":
                    self.assertEqual(cache_from, [f"type=registry,ref={BUILDCACHE}-app",
                                                  f"type=registry,ref={BUILDCACHE}-release-smoke"])
                elif entry["name"] == "demo":
                    self.assertEqual(cache_from, [f"type=registry,ref={BUILDCACHE}-demo"])
                else:
                    self.assertTrue(entry.get("base"))
                    self.assertEqual(cache_from, [])
                    self.assertEqual(cache_to, [])

    def test_sidecar_ci_jobs_reuse_published_base_caches_read_only(self):
        jobs = _load(CI_WORKFLOW)["jobs"]
        base_cache = "type=registry,ref=${{ needs.changes.outputs.buildcache }}-sidecar-"

        # sidecar-base: builds camoufox via isolated Buildx from the published layers (read-only), then runs tests without rebuilding base.
        sb_steps = jobs["sidecar-base"]["steps"]
        sb_buildx = next(i for i, s in enumerate(sb_steps) if "setup-buildx-action" in s.get("uses", ""))
        sb_base = next(i for i, s in enumerate(sb_steps) if "build-push-action" in s.get("uses", ""))
        sb_run = next(i for i, s in enumerate(sb_steps) if "test-sidecar-base" in s.get("run", ""))
        self.assertLess(sb_buildx, sb_base)
        self.assertLess(sb_base, sb_run)
        self.assertIs(sb_steps[sb_buildx]["with"].get("use"), False)
        self.assertEqual(sb_steps[sb_base]["with"]["context"], "services/base")
        self.assertEqual(sb_steps[sb_base]["with"]["target"], "camoufox")
        self.assertEqual(sb_steps[sb_base]["with"]["tags"], "picsou-sidecar-camoufox")
        self.assertIs(sb_steps[sb_base]["with"]["load"], True)
        self.assertEqual(sb_steps[sb_base]["with"]["cache-from"], base_cache + "camoufox")
        self.assertNotIn("cache-to", sb_steps[sb_base]["with"])
        self.assertNotIn("docker build", _expand(sb_steps[sb_run]["run"]))
        self.assertIn("docker build --target camoufox --tag picsou-sidecar-camoufox services/base", _expand("make test-sidecar-base"))

        # sidecar: builds matrix.base via isolated Buildx from the published layers (read-only), then builds/tests the thin sidecar.
        sc_steps = jobs["sidecar"]["steps"]
        sc_buildx = next(i for i, s in enumerate(sc_steps) if "setup-buildx-action" in s.get("uses", ""))
        sc_base = next(i for i, s in enumerate(sc_steps) if "build-push-action" in s.get("uses", ""))
        sc_run = next(i for i, s in enumerate(sc_steps) if "test-sidecar" in s.get("run", ""))
        self.assertLess(sc_buildx, sc_base)
        self.assertLess(sc_base, sc_run)
        self.assertIs(sc_steps[sc_buildx]["with"].get("use"), False)
        self.assertEqual(sc_steps[sc_base]["with"]["context"], "services/base")
        self.assertEqual(sc_steps[sc_base]["with"]["target"], "${{ matrix.base }}")
        self.assertEqual(sc_steps[sc_base]["with"]["tags"], "picsou-sidecar-${{ matrix.base }}")
        self.assertIs(sc_steps[sc_base]["with"]["load"], True)
        self.assertEqual(sc_steps[sc_base]["with"]["cache-from"], base_cache + "${{ matrix.base }}")
        self.assertNotIn("cache-to", sc_steps[sc_base]["with"])
        for service in _shared_base_services():
            target = _sidecar_base(service)
            with self.subTest(service=service):
                ci_cmds = _sidecar_steps(service)
                self.assertNotIn(f"docker build --target {target}", ci_cmds)
                self.assertNotIn(f"--tag picsou-sidecar-{target}", ci_cmds)
                local = _expand(f"make test-sidecar SIDECAR={service}")
                base_cmd = f"docker build --target {target} --tag picsou-sidecar-{target} services/base"
                self.assertIn(base_cmd, local)
                self.assertLess(local.index(base_cmd), local.index(f"--tag picsou-{service}:test"))

        # compose-sidecar-build: active Buildx + COMPOSE_BAKE=true + warms all 3 bases read-only before `make build`.
        cb = jobs["compose-sidecar-build"]
        self.assertEqual(cb["env"].get("COMPOSE_BAKE"), "true")
        cb_steps = cb["steps"]
        cb_buildx = next(i for i, s in enumerate(cb_steps) if "setup-buildx-action" in s.get("uses", ""))
        self.assertIsNot(cb_steps[cb_buildx].get("with", {}).get("use"), False)
        cb_make = next(i for i, s in enumerate(cb_steps) if "make build" in s.get("run", ""))
        warmed = {}
        for i, step in enumerate(cb_steps):
            if "build-push-action" in step.get("uses", ""):
                self.assertLess(cb_buildx, i)
                self.assertLess(i, cb_make)
                self.assertEqual(step["with"]["context"], "services/base")
                self.assertIs(step["with"]["load"], True)
                self.assertNotIn("cache-to", step["with"])
                target = step["with"]["target"]
                self.assertEqual(step["with"]["cache-from"], base_cache + target)
                warmed[target] = step
        self.assertEqual(set(warmed), {"python", "chromium", "camoufox"})

if __name__ == "__main__":
    unittest.main()
