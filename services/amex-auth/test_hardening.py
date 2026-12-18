"""The AMEX app applies the shared process hardening before it serves (the function itself is tested in services/base)."""

import unittest
from pathlib import Path

HERE = Path(__file__).parent


class WiringTest(unittest.TestCase):
    def test_the_app_module_applies_it_before_serving(self):
        source = (HERE / "main.py").read_text(encoding="utf-8")
        self.assertIn("from picsou_sidecar.remote_browser import hardening", source)
        self.assertIn("hardening.make_undumpable()", source)
        self.assertLess(source.index("hardening.make_undumpable()"), source.index("app = create_app("))

    def test_the_dockerfile_ships_remote_py_and_no_local_copy_of_the_shared_modules(self):
        copy = next(line for line in (HERE / "Dockerfile").read_text(encoding="utf-8").splitlines() if line.startswith("COPY --chown=amex:amex main.py"))
        files = copy.split()
        self.assertIn("remote.py", files)
        for moved in ("hardening.py", "display.py", "firefox_profile.py"):
            self.assertNotIn(moved, files)
            self.assertFalse((HERE / moved).exists(), f"{moved} lives in picsou_sidecar.remote_browser now")


if __name__ == "__main__":
    unittest.main()
