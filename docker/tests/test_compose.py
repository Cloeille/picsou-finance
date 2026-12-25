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


class ComposeRemoteBrowserNetworkIsolationTest(unittest.TestCase):
    """amex-auth and revolut-auth run member-driven browsers: each API stays on a network shared with the app only."""

    REMOTE_BROWSERS = ("amex", "revolut")

    def _networks_of(self, service, compose_file):
        match = re.search(r"(?ms)^    networks:\n(.*?)(?=^    [a-z][a-z0-9_-]*:|\Z)", service_block(service, compose_file))
        self.assertIsNotNone(match, f"{service} must declare explicit networks in {compose_file.name}")
        return re.findall(r"(?m)^      (?:- )?([a-z][a-z0-9-]*):?$", match.group(1))

    def test_remote_browsers_have_a_private_api_network_and_an_egress_network(self):
        for compose_file in (COMPOSE_FILE, SQLITE_COMPOSE_FILE):
            for bank in self.REMOTE_BROWSERS:
                with self.subTest(compose_file=compose_file.name, bank=bank):
                    self.assertEqual(
                        self._networks_of(f"{bank}-auth", compose_file), [f"{bank}-auth-net", f"{bank}-egress"]
                    )
                    self.assertIn(f"{bank}-auth-net", self._networks_of("app", compose_file))

    def test_the_remote_browser_networks_are_declared_like_the_fortuneo_ones(self):
        for compose_file in (COMPOSE_FILE, SQLITE_COMPOSE_FILE):
            networks = top_level_block("networks", compose_file)
            for bank in self.REMOTE_BROWSERS:
                for name, internal in ((f"{bank}-auth-net", True), (f"{bank}-egress", False)):
                    with self.subTest(compose_file=compose_file.name, network=name):
                        match = re.search(rf"(?ms)^  {name}:\n(.*?)(?=^  [a-z][a-z0-9-]*:\n|\Z)", networks)
                        self.assertIsNotNone(match, f"{name} not declared in {compose_file.name}")
                        self.assertRegex(match.group(1), r"(?m)^    driver: bridge$")
                        self.assertEqual(bool(re.search(r"(?m)^    internal: true$", match.group(1))), internal)

    def test_groupama_shares_its_private_api_only_with_the_app(self):
        for compose in (COMPOSE_FILE, SQLITE_COMPOSE_FILE):
            with self.subTest(compose=compose.name):
                api, egress = "groupama-es-auth-net", "groupama-es-egress"
                self.assertEqual(self._networks_of("groupama-es-auth", compose), [api, egress])
                self.assertIn(api, self._networks_of("app", compose))
                self.assertNotIn(egress, self._networks_of("app", compose))
                self.assertNotIn("ports:", service_block("groupama-es-auth", compose))
                for service in service_names(compose):
                    if service not in ("app", "groupama-es-auth"):
                        self.assertNotIn(api, service_block(service, compose))
                        self.assertNotIn(egress, service_block(service, compose))
                networks = top_level_block("networks", compose)
                self.assertIn(f"  {api}:\n    driver: bridge\n    internal: true", networks)
                self.assertIn(f"  {egress}:\n    driver: bridge", networks)
                self.assertNotIn(f"  {egress}:\n    driver: bridge\n    internal: true", networks)

    def test_remote_browser_sidecars_get_more_shared_memory_than_the_docker_default(self):
        # Firefox crashes on the 64 MB /dev/shm default.
        for compose_file in (COMPOSE_FILE, SQLITE_COMPOSE_FILE):
            for name in ("amex-auth", "revolut-auth"):
                with self.subTest(compose_file=compose_file.name, service=name):
                    block = service_block(name, compose_file)
                    self.assertRegex(block, r"(?m)^    shm_size: 512m$")
                    self.assertIn("SIDECAR_BASE: sidecar-python", block)

    def test_no_other_sidecar_joins_the_remote_browser_networks(self):
        for compose_file in (COMPOSE_FILE, SQLITE_COMPOSE_FILE):
            for name in service_names(compose_file):
                if name in {"app", "amex-auth", "revolut-auth"}:
                    continue
                with self.subTest(compose_file=compose_file.name, service=name):
                    block = service_block(name, compose_file).replace("amex-profiles", "").replace("revolut_profiles", "")
                    self.assertNotIn("amex-", block)
                    self.assertNotIn("revolut-", block)

    def test_each_remote_browser_only_joins_its_own_networks(self):
        for compose_file in (COMPOSE_FILE, SQLITE_COMPOSE_FILE):
            for bank, other in (("amex", "revolut"), ("revolut", "amex")):
                with self.subTest(compose_file=compose_file.name, bank=bank):
                    for network in self._networks_of(f"{bank}-auth", compose_file):
                        self.assertNotIn(other, network)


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
                self.assertEqual(sorted(camoufox_services), ["bnp-auth", "bricks-auth", "premiere-brique-auth"])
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
                    # amex-auth and revolut-auth are on the python base but run a whole Firefox and Xvnc.
                    browserless = "SIDECAR_BASE: sidecar-python" in block and name not in {"amex-auth", "revolut-auth"}
                    # Camoufox alone was measured between 1.2 and 1.8 GiB (#1254).
                    camoufox = "SIDECAR_BASE: sidecar-camoufox" in block
                    expected_mem = "256m" if browserless else "2g" if camoufox else "1g"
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
        # A direct connection to the loopback, which no HTTP_PROXY can capture.
        self.assertIn("socket.create_connection(('127.0.0.1'", body)

    def test_demo_dockerfile_defines_healthcheck_for_port_8080(self):
        dockerfile = DEMO_DOCKERFILE.read_text(encoding="utf-8")
        self.assertRegex(
            dockerfile,
            r'(?ms)^HEALTHCHECK\b[^\n]*\\\n\s+CMD \["wget",[^\]]*"--spider",\s*"http://127\.0\.0\.1:8080/"\]',
        )


class ImageSupplyChainTest(unittest.TestCase):
    DIGEST_RE = re.compile(r"^[^:@\s]+:([^@\s]+)@sha256:[0-9a-f]{64}$")
    FLOATING_TAGS = {"latest", "alpine", "slim"}

    @staticmethod
    def _external_from_images(dockerfile_path):
        text = dockerfile_path.read_text(encoding="utf-8")
        stages = set()
        external = []
        for match in re.finditer(
            r"(?m)^FROM\s+(?:--\S+\s+)*(\S+)(?:\s+AS\s+(\S+))?\s*$",
            text,
        ):
            image, alias = match.group(1), match.group(2)
            if image not in stages:
                external.append(image)
            if alias:
                stages.add(alias)
        return external

    def test_dockerfiles_pin_every_external_base_image_by_version_and_digest(self):
        docker_dir = COMPOSE_FILE.parent
        bun_images = set()
        for name in ("Dockerfile", "Dockerfile.demo"):
            images = self._external_from_images(docker_dir / name)
            self.assertTrue(images, f"No FROM statements found in {name}")
            for image in images:
                with self.subTest(file=name, image=image):
                    match = self.DIGEST_RE.fullmatch(image)
                    self.assertIsNotNone(match, f"{name} must pin {image!r} with @sha256:<64 hex>")
                    tag = match.group(1)
                    self.assertNotIn(
                        tag,
                        self.FLOATING_TAGS,
                        f"{name} must not use floating tag {tag!r} in {image!r}",
                    )
                    if image.startswith("oven/bun:"):
                        self.assertRegex(tag, r"^\d+\.\d+(?:\.\d+)?-alpine$")
                        bun_images.add(image)

        self.assertEqual(len(bun_images), 1, f"Dockerfile and Dockerfile.demo bun pins drifted: {bun_images}")

    def test_one_variable_picks_the_version_of_the_app_and_every_connector(self):
        # The app and its connectors speak one version's protocol: a hard-coded tag would leave
        # one of them behind when an install moves to another channel.
        for compose_file in (COMPOSE_FILE, SQLITE_COMPOSE_FILE):
            images = re.findall(
                r"(?m)^    image:\s*(ghcr\.io/cloeille/picsou-finance\S*)$", compose_file.read_text(encoding="utf-8"))
            self.assertGreater(len(images), 10, compose_file.name)
            for image in images:
                with self.subTest(file=compose_file.name, image=image):
                    self.assertTrue(image.endswith(":${PICSOU_TAG:-latest}"))

    def test_compose_pins_every_third_party_image_by_version_and_digest(self):
        compose = COMPOSE_FILE.read_text(encoding="utf-8")
        third_party = [
            match.group(1).strip()
            for match in re.finditer(r"(?m)^    image:\s*(\S+)\s*$", compose)
            if not match.group(1).startswith("ghcr.io/cloeille/picsou-finance")
        ]
        self.assertEqual(len(third_party), 3, f"Unexpected third-party image count: {third_party}")
        for image in third_party:
            with self.subTest(image=image):
                match = self.DIGEST_RE.fullmatch(image)
                self.assertIsNotNone(match, f"docker-compose.yml must pin {image!r} with @sha256:<64 hex>")
                self.assertNotIn(
                    match.group(1),
                    self.FLOATING_TAGS,
                    f"docker-compose.yml must not use floating tag in {image!r}",
                )


class DemoNginxSecurityHeadersTest(unittest.TestCase):
    @staticmethod
    def _backend_csp():
        backend_http = COMPOSE_FILE.parents[1] / "backend-rs/src/http/mod.rs"
        match = re.search(r'(?m)^const CSP: &str = "([^"]+)";$', backend_http.read_text(encoding="utf-8"))
        if match is None:
            raise AssertionError("Could not find CSP constant in backend-rs/src/http/mod.rs")
        return match.group(1)

    @staticmethod
    def _embedded_files():
        dockerfile = (COMPOSE_FILE.parent / "Dockerfile.demo").read_text(encoding="utf-8")
        return {
            match.group(1): match.group(2)
            for match in re.finditer(
                r"(?ms)^COPY <<'CONF'\s+(\S+)\n(.*?)^CONF$",
                dockerfile,
            )
        }

    def test_demo_nginx_disables_server_tokens_and_emits_security_headers_everywhere(self):
        files = self._embedded_files()
        self.assertIn("/etc/nginx/conf.d/default.conf", files)
        default_conf = files["/etc/nginx/conf.d/default.conf"]

        self.assertRegex(default_conf, r"(?m)^\s*server_tokens\s+off;")

        snippet_path = "/etc/nginx/snippets/security-headers.conf"
        self.assertIn(snippet_path, files, "Dockerfile.demo must define a reusable security-headers snippet")
        snippet = files[snippet_path]

        expected_headers = {
            "Content-Security-Policy": self._backend_csp(),
            "X-Content-Type-Options": "nosniff",
            "X-XSS-Protection": "0",
            "X-Frame-Options": "DENY",
            "Referrer-Policy": "strict-origin-when-cross-origin",
            "Permissions-Policy": "camera=(), microphone=(), geolocation=()",
        }
        for name, value in expected_headers.items():
            with self.subTest(header=name):
                self.assertIn(
                    f'add_header {name} "{value}" always;',
                    snippet,
                )

        # Include in server {} so non-location responses inherit the headers,
        # AND in every location {} block that uses add_header (which suppresses
        # server-level add_header inheritance in nginx).
        include_line = f"include {snippet_path};"
        server_header_region = default_conf.split("location ", 1)[0]
        self.assertIn(include_line, server_header_region)

        locations = self._location_blocks(default_conf)
        self.assertGreaterEqual(len(locations), 4)
        for header, body in locations:
            with self.subTest(location=header):
                self.assertIn(include_line, body)

    @staticmethod
    def _location_blocks(conf):
        blocks = []
        for match in re.finditer(r"(?m)^\s*(location\s+[^{]+)\{", conf):
            depth = 1
            pos = match.end()
            while pos < len(conf) and depth > 0:
                if conf[pos] == "{":
                    depth += 1
                elif conf[pos] == "}":
                    depth -= 1
                pos += 1
            blocks.append((match.group(1).strip(), conf[match.end():pos - 1]))
        return blocks


if __name__ == "__main__":
    unittest.main()
