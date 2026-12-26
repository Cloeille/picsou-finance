"""The sidecar inventory: every services/*-auth folder with a Dockerfile, and its shared base.

CI and publishing read the connector list from here, so adding a connector touches
no workflow file.

  sidecars.py                  JSON list of {"service", "base"}, one per sidecar
  sidecars.py --publish        docker.yml's build matrix: the app image, the demo frontend, then every sidecar
                               but the reference connector (REFERENCE_ONLY)
  sidecars.py --select         ci.yml: writes `jobs` (the path filters that matched, $CHANGES,
                               without `sidecar` when no sidecar leg is left) and `matrix`
                               (affected services grouped by base and native architecture) to
                               $GITHUB_OUTPUT. $ALL is 'true' when the path filter did not
                               run; $FILES lists the paths the `sidecar` filter matched.
                               $DRAFT is 'true' on a draft pull request, which drops the
                               DRAFT_SKIPPED jobs and the sidecar matrix.
  sidecars.py --desktop        the desktop app's runtime pins, read from the Docker files
                               (PostgreSQL major, Python, Playwright) and the sidecar list
                               with a `desktop` flag. Nothing is copied, so nothing drifts.
"""

import json
import os
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]
BASE = re.compile(r"(?m)^ARG SIDECAR_BASE=picsou-sidecar-(python|chromium|camoufox)$")


def inventory():
    sidecars = []
    for dockerfile in sorted((ROOT / "services").glob("*-auth/Dockerfile")):
        match = BASE.search(dockerfile.read_text(encoding="utf-8"))
        if not match:
            sys.exit(f"{dockerfile.relative_to(ROOT)} does not name a shared base (ARG SIDECAR_BASE=picsou-sidecar-…)")
        sidecars.append({"service": dockerfile.parent.name, "base": match.group(1)})
    return sidecars


# The reference connector of the external connector contract holds invented data: its tests run
# with the others, and it is never published, nor a service of the Compose files or the chart.
REFERENCE_ONLY = {"example-auth"}


def publish_matrix(repository):
    app = {"name": "app", "image": repository, "context": ".", "dockerfile": "docker/Dockerfile", "versioned": True}
    demo = {
        "name": "demo",
        "image": f"{repository}/demo",
        "context": ".",
        "dockerfile": "docker/Dockerfile.demo",
        "versioned": True,
    }
    return [app, demo] + [
        {
            "name": sidecar["service"],
            "image": f"{repository}/{sidecar['service']}",
            "context": f"services/{sidecar['service']}",
            "dockerfile": f"services/{sidecar['service']}/Dockerfile",
            "base": sidecar["base"],
            "versioned": False,
        }
        for sidecar in inventory()
        if sidecar["service"] not in REFERENCE_ONLY
    ]


# Camoufox ships its own Firefox build per architecture: those sidecars also run on
# a native ARM64 runner, which QEMU cannot stand in for.
RUNNERS = {"x86_64": "ubuntu-latest", "aarch64": "ubuntu-24.04-arm"}
# Bound the work on a single runner, including when a failed job is retried.
BATCH_SIZE = 4


def select(every, files):
    """Filter before grouping so a single connector edit never pulls in its neighbours."""
    folder = re.compile(r"services/([^/]+-auth)/.+")
    matches = [folder.fullmatch(path) for path in files]
    changed = None if every or not all(matches) else {match.group(1) for match in matches}
    groups = {}
    for sidecar in inventory():
        service, base = sidecar["service"], sidecar["base"]
        if changed is not None and service not in changed:
            continue
        # CI joins service names with spaces and passes each one to make and Docker.
        if not re.fullmatch(r"[a-z0-9][a-z0-9_-]*-auth", service):
            sys.exit(f"invalid sidecar name: {service!r}")
        for arch in RUNNERS:
            if arch == "x86_64" or base == "camoufox":
                groups.setdefault((base, arch), []).append(service)
    return [
        {"base": base, "arch": arch, "runner": RUNNERS[arch], "services": services[i:i + BATCH_SIZE]}
        for (base, arch), services in groups.items()
        for i in range(0, len(services), BATCH_SIZE)
    ]


# Camoufox sidecars need a headful browser (Xvfb in Docker): not in the desktop app v1.
DESKTOP_EXCLUDED_BASES = {"camoufox"}
# amex-auth and revolut-auth are on the python base but need Firefox, Xvnc and POSIX process groups.
# The desktop app serves AMEX and Revolut natively through its WebView bridge
# (`webview_bank::PROVIDED_SERVICES`), so it never bundles or runs these sidecars, and the macOS and
# Windows runs skip them.
DESKTOP_EXCLUDED_SERVICES = {"amex-auth", "revolut-auth"}


def desktop_served(sidecar):
    return sidecar["base"] not in DESKTOP_EXCLUDED_BASES and sidecar["service"] not in DESKTOP_EXCLUDED_SERVICES


def _pin(path, pattern):
    match = re.search(pattern, (ROOT / path).read_text(encoding="utf-8"))
    if not match:
        sys.exit(f"{path} no longer matches {pattern}: update sidecars.py --desktop")
    return match.group(1)


def desktop_manifest():
    """What the desktop build bundles, so it follows the Docker release without a copy."""
    return {
        "postgres": _pin("docker/docker-compose.yml", r"(?m)^    image: postgres:(\d+)\b"),
        "python": _pin("services/base/Dockerfile", r"(?m)^FROM python:(\d+\.\d+)-\S+ AS python$"),
        "playwright": _pin("services/base/requirements-chromium.txt", r"(?m)^playwright==(\S+)$"),
        "sidecars": [
            {"service": s["service"], "base": s["base"], "desktop": desktop_served(s)}
            for s in inventory()
        ],
    }


# The slow jobs a draft pull request skips: image builds, browsers, and the macOS and
# Windows runners. Marking the draft ready for review starts the full run.
DRAFT_SKIPPED = {
    "compose-sidecar-build", "desktop", "desktop-macos", "desktop-windows", "e2e",
    "release-deployment", "sidecar",
}


def main(args):
    if not args:
        print(json.dumps(inventory()))
    elif args == ["--desktop"]:
        print(json.dumps(desktop_manifest()))
    elif args == ["--publish"]:
        print(json.dumps(publish_matrix(os.environ["GITHUB_REPOSITORY"])))
    elif args == ["--select"]:
        selected = select(os.environ.get("ALL") == "true", json.loads(os.environ.get("FILES") or "[]"))
        jobs = [job for job in json.loads(os.environ.get("CHANGES") or "[]") if job != "workflows"]
        if not selected:
            jobs = [job for job in jobs if job != "sidecar"]
        # With $ALL the job conditions ignore `jobs` and run everything, the sidecar job
        # included, so its matrix must stay full.
        if os.environ.get("DRAFT") == "true" and os.environ.get("ALL") != "true":
            jobs = [job for job in jobs if job not in DRAFT_SKIPPED]
            selected = []
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            output.write(f"jobs={json.dumps(jobs)}\nmatrix={json.dumps(selected)}\n")
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
