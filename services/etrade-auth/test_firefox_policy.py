"""The Firefox policy file and the Dockerfile lines that make it binding for the `etrade` user."""

import json
import re
import unittest
from pathlib import Path
from urllib.parse import urlparse

from remote import STOCKPLAN_HOST

HERE = Path(__file__).parent
TARGET = "/etc/firefox/policies/policies.json"


def _matches(pattern: str, url: str) -> bool:
    scheme, _, rest = pattern.partition("://")
    host = rest.split("/", 1)[0]
    parsed = urlparse(url)
    if parsed.scheme != scheme:
        return False
    hostname = parsed.hostname or ""
    if host.startswith("*."):
        return hostname == host[2:] or hostname.endswith(host[1:])
    return hostname == host


class FirefoxPolicyTest(unittest.TestCase):
    def setUp(self):
        self.policies = json.loads(
            (HERE / "firefox-policies.json").read_text(encoding="utf-8")
        )["policies"]
        self.dockerfile = (HERE / "Dockerfile").read_text(encoding="utf-8")

    def test_developer_tools_and_the_internal_pages_are_disabled(self):
        for name in (
            "DisableDeveloperTools",
            "BlockAboutConfig",
            "BlockAboutProfiles",
            "BlockAboutAddons",
        ):
            with self.subTest(policy=name):
                self.assertIs(self.policies[name], True)

    def test_websites_are_an_allow_list_of_the_etrade_domains(self):
        site_filter = self.policies["WebsiteFilter"]
        self.assertEqual(site_filter["Block"], ["<all_urls>"])
        exceptions = site_filter["Exceptions"]
        self.assertTrue(exceptions)
        for pattern in exceptions:
            with self.subTest(pattern=pattern):
                self.assertRegex(pattern, r"^https://(\*\.)?etrade\.com/\*$")
        for url in (
            f"https://{STOCKPLAN_HOST}/etx/sp/stockplan",
            f"https://{STOCKPLAN_HOST}/etx/pxy/login?TARGET=x",
        ):
            with self.subTest(url=url):
                self.assertTrue(
                    any(_matches(pattern, url) for pattern in exceptions), url
                )
        for url in (
            "file:///etc/passwd",
            "http://10.0.0.1/",
            "https://example.com/",
            "https://etrade.com.evil.test/",
        ):
            with self.subTest(url=url):
                self.assertFalse(
                    any(_matches(pattern, url) for pattern in exceptions), url
                )

    def test_the_password_manager_and_the_profile_import_are_disabled(self):
        self.assertIs(self.policies["PasswordManagerEnabled"], False)
        self.assertIs(self.policies["DisableProfileImport"], True)

    def test_the_file_selection_dialog_is_disabled(self):
        self.assertIs(self.policies["AllowFileSelectionDialogs"], False)

    def test_the_dockerfile_installs_the_policy_root_owned_and_not_writable(self):
        copy = re.search(
            r"^COPY (?P<flags>(?:--\S+ )*)firefox-policies\.json (?P<target>\S+)$",
            self.dockerfile,
            re.M,
        )
        assert copy is not None, "the Dockerfile does not copy firefox-policies.json"
        self.assertEqual(copy["target"], TARGET)
        self.assertIn("--chown=root:root", copy["flags"])
        mode = re.search(r"--chmod=(\d+)", copy["flags"])
        self.assertIsNotNone(mode)
        self.assertEqual(
            int(mode[1], 8) & 0o022, 0, "group or others can write the policy file"
        )
        self.assertLess(
            copy.start(),
            self.dockerfile.index("USER etrade"),
            "the copy must run as root",
        )

    def test_the_policy_directory_is_created_traversable_before_the_copy(self):
        made = re.search(
            r"^RUN install -d -m (?P<mode>\d+) .*/etc/firefox/policies\b",
            self.dockerfile,
            re.M,
        )
        assert made is not None, "the policies directory is not created explicitly"
        self.assertEqual(
            int(made["mode"], 8) & 0o055,
            0o055,
            "the directory is not readable and traversable by others",
        )
        self.assertLess(made.start(), self.dockerfile.index("firefox-policies.json"))


if __name__ == "__main__":
    unittest.main()
