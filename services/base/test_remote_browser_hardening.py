"""The sidecar process refuses /proc/<pid>/environ and ptrace to the other processes of its UID."""

import subprocess
import sys
import unittest
from pathlib import Path
from unittest.mock import MagicMock, patch

from picsou_sidecar.remote_browser import hardening

HERE = Path(__file__).parent
PR_SET_DUMPABLE = 4
GET_DUMPABLE = "import ctypes; print(ctypes.CDLL(None, use_errno=True).prctl(3, 0, 0, 0, 0))"


class MakeUndumpableTest(unittest.TestCase):
    def test_it_clears_the_dumpable_flag_on_linux(self):
        libc = MagicMock()
        libc.prctl.return_value = 0
        with patch.object(hardening.sys, "platform", "linux"), patch.object(hardening.ctypes, "CDLL", return_value=libc):
            self.assertTrue(hardening.make_undumpable())
        libc.prctl.assert_called_once_with(PR_SET_DUMPABLE, 0, 0, 0, 0)

    def test_it_does_nothing_elsewhere(self):
        with patch.object(hardening.sys, "platform", "darwin"), patch.object(hardening.ctypes, "CDLL") as cdll:
            self.assertFalse(hardening.make_undumpable())
        cdll.assert_not_called()

    def test_a_failing_prctl_is_reported_not_raised(self):
        libc = MagicMock()
        libc.prctl.return_value = -1
        with patch.object(hardening.sys, "platform", "linux"), patch.object(hardening.ctypes, "CDLL", return_value=libc):
            self.assertFalse(hardening.make_undumpable())

    @unittest.skipUnless(sys.platform == "linux", "PR_SET_DUMPABLE is Linux only")
    def test_a_real_process_ends_up_not_dumpable(self):
        code = f"from picsou_sidecar.remote_browser import hardening; hardening.make_undumpable(); {GET_DUMPABLE}"
        out = subprocess.run([sys.executable, "-c", code], cwd=HERE, capture_output=True, text=True, check=True)
        self.assertEqual(out.stdout.strip(), "0")


if __name__ == "__main__":
    unittest.main()
