from pathlib import Path
import re
import unittest


REPO_ROOT = Path(__file__).resolve().parents[2]
COMPOSE_FILE = Path(__file__).resolve().parents[1] / "docker-compose.yml"
SQLITE_COMPOSE_FILE = Path(__file__).resolve().parents[1] / "compose.sqlite.yml"
PEER_LOANS_COMPOSE_FILE = Path(__file__).resolve().parents[1] / "docker-compose.peer-loans-test.yml"
SIDECAR_BASE_DOCKERFILE = REPO_ROOT / "services" / "base" / "Dockerfile"
DEMO_DOCKERFILE = Path(__file__).resolve().parents[1] / "Dockerfile.demo"


def top_level_block(section, compose_file=COMPOSE_FILE):
    compose = compose_file.read_text(encoding="utf-8")
    match = re.search(
        rf"(?ms)^{re.escape(section)}:\n(.*?)(?=^[a-z][a-z0-9-]*:\n|\Z)",
        compose,
    )
    if match is None:
        raise AssertionError(f"Top-level section {section!r} not found in {compose_file.name}")
    return match.group(1)


def service_names(compose_file=COMPOSE_FILE):
    return re.findall(r"(?m)^  ([a-z][a-z0-9-]*):\s*$", top_level_block("services", compose_file))


def service_block(service, compose_file=COMPOSE_FILE):
    services = top_level_block("services", compose_file)
    match = re.search(
        rf"(?ms)^  {re.escape(service)}:\n(.*?)(?=^  [a-z][a-z0-9-]*:\n|\Z)",
        services,
    )
    if match is None:
        raise AssertionError(f"Compose service {service!r} not found in {compose_file.name}")
    return match.group(1)


class CaddyTlsConfigTest(unittest.TestCase):
    def test_default_sni_uses_the_configured_site_name(self):
        caddyfile = (COMPOSE_FILE.parent / "Caddyfile").read_text(encoding="utf-8")
        self.assertRegex(
            caddyfile,
            r"(?ms)^\{\s+default_sni \{\$PICSOU_DOMAIN:picsou\.localhost\}\s+\}",
        )
        self.assertIn("{$PICSOU_DOMAIN:picsou.localhost} {", caddyfile)


class ComposePasswordTest(unittest.TestCase):
    @staticmethod
    def compose_password_for(service):
        password_match = re.search(r"(?m)^      POSTGRES_PASSWORD: (.+)$", service_block(service))
        if password_match is None:
            raise AssertionError(f"POSTGRES_PASSWORD not set for Compose service {service!r}")
        return password_match.group(1)

    def test_compose_app_and_database_receive_the_same_password_expression(self):
        self.assertEqual(
            self.compose_password_for("app"),
            self.compose_password_for("db"),
        )

    def test_compose_password_fallback_covers_unset_and_empty_values(self):
        expression = self.compose_password_for("app")
        self.assertEqual(expression, "${POSTGRES_PASSWORD:-picsou}")
        for configured_password in (None, ""):
            resolved = configured_password or expression.partition(":-")[2].removesuffix("}")
            self.assertEqual(resolved, "picsou")


class ComposeDataPermissionsTest(unittest.TestCase):
    def test_app_waits_for_the_one_shot_data_permissions_service(self):
        app = service_block("app")
        self.assertRegex(app, r"(?m)^      data-permissions:\n        condition: service_completed_successfully$")

    def test_data_permissions_chowns_the_data_volume_to_the_app_user(self):
        block = service_block("data-permissions")
        self.assertIn('user: "0:0"', block)
        self.assertIn('restart: "no"', block)
        self.assertIn("picsou_data:/data", block)
        self.assertRegex(block, r"entrypoint: \[\"chown\", \"-R\", \"1000:1000\", \"/data\"\]")


class ComposeDatabaseIsolationTest(unittest.TestCase):
    def test_db_net_is_declared_as_internal_bridge(self):
        networks = top_level_block("networks")
        match = re.search(r"(?ms)^  db-net:\n(.*?)(?=^  [a-z][a-z0-9-]*:\n|\Z)", networks)
        self.assertIsNotNone(match, "Top-level db-net network not declared")
        db_net = match.group(1)
        self.assertRegex(db_net, r"(?m)^    driver: bridge$")
        self.assertRegex(db_net, r"(?m)^    internal: true$")

    def test_only_app_and_db_attach_to_db_net_and_db_leaves_default(self):
        db = service_block("db")
        match = re.search(r"(?ms)^    networks:\n(.*?)(?=^    [a-z][a-z0-9_-]*:|\Z)", db)
        self.assertIsNotNone(match, "db service must declare explicit networks")
        db_networks = re.findall(r"(?m)^      (?:- )?([a-z][a-z0-9-]*):?$", match.group(1))
        self.assertEqual(db_networks, ["db-net"])

        app = service_block("app")
        self.assertRegex(app, r"(?m)^      db-net:$")

        for name in service_names():
            if name in {"app", "db"}:
                continue
            with self.subTest(service=name):
                self.assertNotIn("db-net", service_block(name))


class ComposeDatabaseHealthcheckTest(unittest.TestCase):
    def test_db_defines_pg_isready_healthcheck_and_app_waits_for_healthy(self):
        db = service_block("db")
        self.assertRegex(
            db,
            r'(?ms)^    healthcheck:\n.*?pg_isready -h 127\.0\.0\.1 -U "\$\$\{POSTGRES_USER:-picsou\}" -d "\$\$\{POSTGRES_DB:-picsou\}"',
        )
        app = service_block("app")
        self.assertRegex(app, r"(?m)^      db:\n        condition: service_healthy$")
        self.assertNotIn("condition: service_started", app)

    def test_every_compose_pg_isready_healthcheck_probes_tcp_loopback(self):
        checked = []
        for compose_file in sorted(COMPOSE_FILE.parent.glob("*.yml")):
            text = compose_file.read_text(encoding="utf-8")
            if "pg_isready" not in text:
                continue
            checked.append(compose_file.name)
            with self.subTest(compose_file=compose_file.name):
                db = service_block("db", compose_file)
                self.assertRegex(db, r"(?ms)^    healthcheck:\n.*?pg_isready\b[^\n]*-h 127\.0\.0\.1\b")
        self.assertEqual(checked, [PEER_LOANS_COMPOSE_FILE.name, COMPOSE_FILE.name])


class ComposeHardeningTest(unittest.TestCase):
    def test_every_camoufox_sidecar_sets_init_true_in_both_compose_files(self):
        for compose_file in (COMPOSE_FILE, SQLITE_COMPOSE_FILE):
            with self.subTest(compose_file=compose_file.name):
                camoufox_services = [
                    name
                    for name in service_names(compose_file)
                    if name.endswith("-auth")
                    and "SIDECAR_BASE: sidecar-camoufox" in service_block(name, compose_file)
                ]
                self.assertEqual(sorted(camoufox_services), ["amex-auth", "bnp-auth", "revolut-auth"])
                for name in camoufox_services:
                    with self.subTest(service=name):
                        self.assertRegex(service_block(name, compose_file), r"(?m)^    init: true$")

    def test_app_and_sidecars_apply_capability_drop_no_new_privileges_and_memory_limits(self):
        for compose_file in (COMPOSE_FILE, SQLITE_COMPOSE_FILE):
            with self.subTest(compose_file=compose_file.name):
                app = service_block("app", compose_file)
                self.assertRegex(app, r"(?m)^    mem_limit: 512m$")
                self.assertRegex(app, r'(?m)^    cap_drop: \["ALL"\]$')
                self.assertRegex(app, r'(?m)^    security_opt: \["no-new-privileges:true"\]$')

                sidecars = [name for name in service_names(compose_file) if name.endswith("-auth")]
                self.assertGreaterEqual(len(sidecars), 11)
                for name in sidecars:
                    block = service_block(name, compose_file)
                    expected_mem = "256m" if "SIDECAR_BASE: sidecar-python" in block else "1g"
                    with self.subTest(service=name):
                        self.assertRegex(block, rf"(?m)^    mem_limit: {expected_mem}$")
                        self.assertRegex(block, r'(?m)^    cap_drop: \["ALL"\]$')
                        self.assertRegex(block, r'(?m)^    security_opt: \["no-new-privileges:true"\]$')

        # data-permissions (chown), db (gosu), and proxy (Caddy binds 80/443)
        # must keep their default Linux capabilities.
        for excluded in ("data-permissions", "db", "proxy"):
            with self.subTest(excluded=excluded):
                self.assertNotIn("cap_drop", service_block(excluded))


class DockerfileHealthcheckTest(unittest.TestCase):
    def test_shared_sidecar_base_defines_healthcheck_for_sidecar_port(self):
        dockerfile = SIDECAR_BASE_DOCKERFILE.read_text(encoding="utf-8")
        python_stage = re.search(r"(?ms)^FROM \S+ AS python\n(.*?)(?=^FROM |\Z)", dockerfile)
        self.assertIsNotNone(python_stage)
        body = python_stage.group(1)
        self.assertRegex(body, r"(?m)^HEALTHCHECK\b")
        self.assertIn("SIDECAR_PORT", body)
        self.assertIn("8001", body)
        self.assertIn("/health", body)
        self.assertIn("ProxyHandler({})", body)

    def test_demo_dockerfile_defines_healthcheck_for_port_8080(self):
        dockerfile = DEMO_DOCKERFILE.read_text(encoding="utf-8")
        self.assertRegex(
            dockerfile,
            r'(?ms)^HEALTHCHECK\b[^\n]*\\\n\s+CMD \["wget",[^\]]*"--spider",\s*"http://127\.0\.0\.1:8080/"\]',
        )


if __name__ == "__main__":
    unittest.main()
