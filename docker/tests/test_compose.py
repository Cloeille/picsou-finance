from pathlib import Path
import re
import unittest


COMPOSE_FILE = Path(__file__).resolve().parents[1] / "docker-compose.yml"


def service_block(service):
    compose = COMPOSE_FILE.read_text(encoding="utf-8")
    match = re.search(
        rf"(?ms)^  {re.escape(service)}:\n(.*?)(?=^  [a-z][a-z0-9-]*:\n|\Z)",
        compose,
    )
    if match is None:
        raise AssertionError(f"Compose service {service!r} not found")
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
