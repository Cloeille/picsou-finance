"""Contract and render tests for Helm chart `nativeSidecars` wiring."""

import json
from pathlib import Path
import re
import shutil
import subprocess
import unittest


CHART = Path(__file__).resolve().parents[1]
VALUES_FILE = CHART / "values.yaml"
HELPERS_FILE = CHART / "templates/_helpers.tpl"
SIDECARS_FILE = CHART / "templates/sidecars.yaml"
NETPOL_FILE = CHART / "templates/networkpolicy.yaml"
README_FILE = CHART / "README.md"

NATIVE_SIDECARS = {
    "bourso-auth": "BOURSO_AUTH_URL",
    "cmes-auth": "CMES_AUTH_URL",
    "degiro-auth": "DEGIRO_AUTH_URL",
    "natixis-auth": "NATIXIS_AUTH_URL",
}

BROWSER_AND_OTHER_SIDECARS = {
    "bnp-auth": "BNP_AUTH_URL",
    "amex-auth": "AMEX_AUTH_URL",
    "revolut-auth": "REVOLUT_AUTH_URL",
    "tr-auth": "TR_AUTH_URL",
    "fortuneo-auth": "FORTUNEO_AUTH_URL",
}

HAS_HELM_AND_YQ = bool(shutil.which("helm") and shutil.which("yq"))


def _extract_define(text: str, name: str) -> str:
    pattern = rf'\{{\{{-?\s*define\s+"{re.escape(name)}"\s*-?\}}\}}(.*?)\{{\{{-?\s*end\s*\}}\}}'
    match = re.search(pattern, text, re.DOTALL)
    if not match:
        raise AssertionError(f"Template define {name!r} not found")
    return match.group(1)


class NativeSidecarsContractTest(unittest.TestCase):
    """Static contract checks that run without helm/yq binaries."""

    def test_values_yaml_declares_native_sidecars_true_by_default(self):
        values = VALUES_FILE.read_text(encoding="utf-8")
        self.assertRegex(values, r"(?m)^nativeSidecars:\s*true\s*$")
        self.assertNotRegex(values, r"(?m)^  cic-auth:\s*$")
        self.assertNotRegex(values, r"(?m)^    urlEnv:\s*CIC_AUTH_URL\s*$")
        for sidecar, url_env in {**NATIVE_SIDECARS, **BROWSER_AND_OTHER_SIDECARS}.items():
            with self.subTest(sidecar=sidecar):
                self.assertRegex(values, rf"(?m)^  {re.escape(sidecar)}:\s*$")
                self.assertRegex(values, rf"(?m)^    urlEnv:\s*{re.escape(url_env)}\s*$")

    def test_helpers_wire_exact_four_pure_http_sidecars_and_app_env_override_precedence(self):
        helpers = HELPERS_FILE.read_text(encoding="utf-8")
        is_native_block = _extract_define(helpers, "picsou.sidecar.isNative")

        listed_match = re.search(r"\$native\s*:=\s*list\s+([^\n]+)", is_native_block)
        self.assertIsNotNone(listed_match, "picsou.sidecar.isNative must declare $native list")
        listed = set(re.findall(r'"([^"]+)"', listed_match.group(1)))
        self.assertEqual(listed, set(NATIVE_SIDECARS))
        self.assertTrue(listed.isdisjoint(BROWSER_AND_OTHER_SIDECARS))
        self.assertIn(".ctx.Values.nativeSidecars", is_native_block)
        self.assertIn("has .name $native", is_native_block)

        # defaultEnv always emits APP_NATIVE_SIDECARS and skips default URLs for native sidecars.
        default_env_idx = helpers.index('define "picsou.app.defaultEnv"')
        default_env_section = helpers[default_env_idx:]
        self.assertRegex(
            default_env_section,
            r"- name:\s*APP_NATIVE_SIDECARS\s+value:\s*\{\{\s*\.Values\.nativeSidecars \| quote\s*\}\}",
        )
        self.assertIn(
            'if not (include "picsou.sidecar.isNative" (dict "ctx" $ "name" $name))',
            default_env_section,
        )

        # picsou.app.env always appends userEnv (app.env / app.extraEnv), so explicit <BANK>_AUTH_URL
        # overrides survive even when default URLs are omitted by nativeSidecars=true.
        app_env_idx = helpers.index('define "picsou.app.env"')
        app_env_section = helpers[app_env_idx:default_env_idx]
        self.assertIn('include "picsou.app.userEnv"', app_env_section)
        self.assertIn("with $userEnv", app_env_section)

    def test_sidecars_and_networkpolicy_gate_on_is_native(self):
        expected_guard = (
            'if and $sc.enabled (not (include "picsou.sidecar.isNative" '
            '(dict "ctx" $ "name" $name)))'
        )
        for path in (SIDECARS_FILE, NETPOL_FILE):
            with self.subTest(template=path.name):
                self.assertIn(expected_guard, path.read_text(encoding="utf-8"))

    def test_readme_documents_native_sidecars(self):
        readme = README_FILE.read_text(encoding="utf-8")
        self.assertIn("nativeSidecars", readme)
        self.assertIn("APP_NATIVE_SIDECARS", readme)
        for sidecar in NATIVE_SIDECARS:
            self.assertIn(sidecar, readme)


@unittest.skipUnless(HAS_HELM_AND_YQ, "helm and yq are required for render tests")
class NativeSidecarsRenderTest(unittest.TestCase):
    """End-to-end Helm template rendering tests (executed when helm & yq are available)."""

    def resources(self, *args):
        result = subprocess.run(
            ["helm", "template", "picsou", str(CHART), *args],
            capture_output=True,
            text=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        parsed = subprocess.run(
            ["yq", "-o=json", "-I=0", ".", "-"],
            input=result.stdout,
            check=True,
            capture_output=True,
            text=True,
        )
        return [json.loads(line) for line in parsed.stdout.splitlines() if line != "null"]

    def _app_env(self, resources):
        app = next(
            r for r in resources
            if r["kind"] == "Deployment" and r["metadata"]["name"] == "picsou"
        )
        return {e["name"]: e for e in app["spec"]["template"]["spec"]["containers"][0]["env"]}

    def test_cic_uses_the_backend_default_even_with_values_from_a_previous_release(self):
        for options in (
            [],
            ["--set", "nativeSidecars=false"],
            [
                "--set", "nativeSidecars=false",
                "--set", "sidecars.cic-auth.enabled=true,sidecars.cic-auth.port=8001",
                "--set", "sidecars.cic-auth.urlEnv=CIC_AUTH_URL,sidecars.cic-auth.persistence.enabled=true",
            ],
            ["--set", "sidecars.cic-auth.enabled=false,sidecars.cic-auth.urlEnv=CIC_AUTH_URL"],
        ):
            with self.subTest(options=options):
                resources = self.resources(*options)
                self.assertNotIn("CIC_AUTH_URL", self._app_env(resources))
                for resource in resources:
                    self.assertNotIn("cic-auth", resource["metadata"]["name"])

    def test_cic_url_override_routes_to_an_independently_managed_sidecar(self):
        url = "https://legacy-cic.example"
        for native in ("true", "false"):
            for override in (
                f"app.env.CIC_AUTH_URL={url}",
                f"app.extraEnv[0].name=CIC_AUTH_URL,app.extraEnv[0].value={url}",
            ):
                with self.subTest(native=native, override=override):
                    resources = self.resources(
                        "--set", f"nativeSidecars={native}", "--set", override,
                        "--set", "sidecars.cic-auth.enabled=false,sidecars.cic-auth.urlEnv=CIC_AUTH_URL",
                    )
                    self.assertEqual(self._app_env(resources)["CIC_AUTH_URL"]["value"], url)

    def test_old_cic_values_do_not_create_a_claim_or_affect_cmes_storage(self):
        resources = self.resources(
            "--set", "nativeSidecars=true",
            "--set", "sidecars.cic-auth.enabled=true,sidecars.cic-auth.persistence.enabled=true",
            "--set", "sidecars.cmes-auth.persistence.enabled=true",
        )
        claims = {r["metadata"]["name"] for r in resources if r["kind"] == "PersistentVolumeClaim"}
        self.assertNotIn("picsou-cic-auth-data", claims)
        self.assertIn("picsou-cmes-auth-data", claims)

    def test_native_sidecars_false_deploys_all_sidecars(self):
        resources = self.resources("--set", "nativeSidecars=false")
        env = self._app_env(resources)
        # Said out loud: the binary runs these banks in-process when the variable is missing.
        self.assertEqual(env["APP_NATIVE_SIDECARS"]["value"], "false")

        by_kind = {(r["kind"], r["metadata"]["name"]) for r in resources}
        for sidecar, url_env in NATIVE_SIDECARS.items():
            full = f"picsou-{sidecar}"
            self.assertIn(("Deployment", full), by_kind)
            self.assertIn(("Service", full), by_kind)
            self.assertIn(("NetworkPolicy", full), by_kind)
            self.assertIn(url_env, env)

    def test_the_default_omits_four_http_sidecars_and_keeps_overrides_and_browsers(self):
        resources = self.resources(
            "--set", "app.env.BOURSO_AUTH_URL=https://custom-bourso.example",
        )
        env = self._app_env(resources)
        self.assertEqual(env["APP_NATIVE_SIDECARS"]["value"], "true")
        self.assertEqual(env["BOURSO_AUTH_URL"]["value"], "https://custom-bourso.example")

        by_kind = {(r["kind"], r["metadata"]["name"]) for r in resources}
        for sidecar, url_env in NATIVE_SIDECARS.items():
            full = f"picsou-{sidecar}"
            self.assertNotIn(("Deployment", full), by_kind)
            self.assertNotIn(("Service", full), by_kind)
            self.assertNotIn(("NetworkPolicy", full), by_kind)
            if sidecar != "bourso-auth":
                self.assertNotIn(url_env, env)

        for sidecar, url_env in BROWSER_AND_OTHER_SIDECARS.items():
            full = f"picsou-{sidecar}"
            self.assertIn(("Deployment", full), by_kind)
            self.assertIn(("Service", full), by_kind)
            self.assertIn(("NetworkPolicy", full), by_kind)
            self.assertIn(url_env, env)

    def test_sofidy_runs_in_the_app_without_a_sidecar_pod(self):
        for args in ((), ("--set", "sidecars.sofidy-auth.enabled=false"), ("--set", "sidecars.sofidy-auth.enabled=true")):
            with self.subTest(args=args):
                resources = self.resources(*args)
                self.assertNotIn("picsou-sofidy-auth", {r["metadata"]["name"] for r in resources})
                env = self._app_env(resources)
                self.assertNotIn("SOFIDY_AUTH_URL", env)
                self.assertNotIn(None, env)

    def _egress_policy(self, name, *args):
        return next(
            r for r in self.resources(*args)
            if r["kind"] == "NetworkPolicy" and r["metadata"]["name"] == f"picsou-{name}"
        )

    def _amex_policy(self, *args):
        return self._egress_policy("amex-auth", *args)

    def _revolut_policy(self, *args):
        return self._egress_policy("revolut-auth", *args)

    def _assert_dns_and_public_https_only(self, policy):
        self.assertEqual(sorted(policy["spec"]["policyTypes"]), ["Egress", "Ingress"])
        dns, internet = policy["spec"]["egress"]
        self.assertEqual({(p["protocol"], p["port"]) for p in dns["ports"]}, {("UDP", 53), ("TCP", 53)})
        self.assertEqual(
            dns["to"][0]["namespaceSelector"]["matchLabels"], {"kubernetes.io/metadata.name": "kube-system"}
        )
        self.assertEqual([(p["protocol"], p["port"]) for p in internet["ports"]], [("TCP", 443)])
        blocks = {b["ipBlock"]["cidr"]: set(b["ipBlock"].get("except", [])) for b in internet["to"]}
        self.assertEqual(set(blocks), {"0.0.0.0/0", "::/0"})
        self.assertGreaterEqual(
            blocks["0.0.0.0/0"],
            {"10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16", "100.64.0.0/10", "127.0.0.0/8"},
        )
        self.assertGreaterEqual(blocks["::/0"], {"fc00::/7", "fe80::/10", "::1/128"})

    def test_amex_auth_egress_is_limited_to_dns_and_public_https(self):
        self._assert_dns_and_public_https_only(self._amex_policy())

    def test_revolut_auth_egress_is_limited_to_dns_and_public_https(self):
        self._assert_dns_and_public_https_only(self._revolut_policy())

    def test_amex_auth_egress_extra_blocked_cidrs_are_appended(self):
        policy = self._amex_policy("--set", "networkPolicy.amexEgress.extraBlockedCidrs={198.51.100.0/24}")
        internet = policy["spec"]["egress"][1]
        v4 = next(b["ipBlock"] for b in internet["to"] if b["ipBlock"]["cidr"] == "0.0.0.0/0")
        self.assertIn("198.51.100.0/24", v4["except"])

    def test_revolut_auth_egress_extra_blocked_cidrs_are_appended(self):
        policy = self._revolut_policy("--set", "networkPolicy.revolutEgress.extraBlockedCidrs={198.51.100.0/24}")
        internet = policy["spec"]["egress"][1]
        v4 = next(b["ipBlock"] for b in internet["to"] if b["ipBlock"]["cidr"] == "0.0.0.0/0")
        self.assertIn("198.51.100.0/24", v4["except"])
        amex_v4 = next(
            b["ipBlock"]
            for b in self._amex_policy("--set", "networkPolicy.revolutEgress.extraBlockedCidrs={198.51.100.0/24}")[
                "spec"
            ]["egress"][1]["to"]
            if b["ipBlock"]["cidr"] == "0.0.0.0/0"
        )
        self.assertNotIn("198.51.100.0/24", amex_v4["except"])

    def test_other_sidecars_keep_unrestricted_egress(self):
        restricted = {"picsou-amex-auth", "picsou-revolut-auth"}
        for r in self.resources():
            if r["kind"] == "NetworkPolicy" and r["metadata"]["name"] not in restricted:
                with self.subTest(policy=r["metadata"]["name"]):
                    self.assertNotIn("Egress", r["spec"]["policyTypes"])

    def test_amex_egress_policy_can_be_switched_off(self):
        policy = self._amex_policy("--set", "networkPolicy.amexEgress.enabled=false")
        self.assertEqual(policy["spec"]["policyTypes"], ["Ingress"])
        self.assertEqual(sorted(self._revolut_policy("--set", "networkPolicy.amexEgress.enabled=false")["spec"]["policyTypes"]), ["Egress", "Ingress"])

    def test_revolut_egress_policy_can_be_switched_off(self):
        policy = self._revolut_policy("--set", "networkPolicy.revolutEgress.enabled=false")
        self.assertEqual(policy["spec"]["policyTypes"], ["Ingress"])
        self.assertNotIn("egress", policy["spec"])
        self.assertEqual(sorted(self._amex_policy("--set", "networkPolicy.revolutEgress.enabled=false")["spec"]["policyTypes"]), ["Egress", "Ingress"])


if __name__ == "__main__":
    unittest.main()
