"""Process hardening for the remote-browser sidecars, applied once at startup."""

import ctypes
import logging
import sys

log = logging.getLogger(__name__)

PR_SET_DUMPABLE = 4


def make_undumpable() -> bool:
    """Clears the dumpable flag so other processes of the same UID cannot read this one.

    Every member's Firefox runs as the sidecar's UID. A dumpable process exposes
    `/proc/<pid>/environ` (which holds APP_SIDECAR_API_KEY), `/proc/<pid>/mem` and
    ptrace to that UID; a non-dumpable one makes them root-owned. It needs no
    capability, so it works with `cap_drop: ALL` and `no-new-privileges`. The flag
    is reset by execve: Firefox and Xvnc, started from a scrubbed environment,
    stay dumpable. Linux only; returns False elsewhere or when the call fails.
    """
    if not sys.platform.startswith("linux"):
        return False
    try:
        done = ctypes.CDLL(None, use_errno=True).prctl(PR_SET_DUMPABLE, 0, 0, 0, 0) == 0
    except (OSError, AttributeError):
        done = False
    if not done:
        log.warning("Sidecar could not clear the dumpable flag")
    return done
