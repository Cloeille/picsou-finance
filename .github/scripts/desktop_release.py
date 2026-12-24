"""The desktop release (#591): version stamp, alignment check, updater config and latest.json.

    stamp TAG                                 sets the desktop and backend crate versions to the tag's, prints it
    check-versions [EXPECTED]                 verifies frontend/package.json and Rust manifests/lockfiles match
    nightly-version DATE                      the version of a nightly of the commit made at that date
    config PUBKEY REPO                        the `tauri build --config` overlay of a release build
    manifest TAG REPO [version=VERSION] PLATFORM=INSTALLER...
                                              latest.json (each INSTALLER.sig beside it)
"""

from datetime import datetime, timezone
import json
from pathlib import Path
import re
import sys
from urllib.parse import quote

ROOT = Path(__file__).resolve().parents[2]
SHELL = ROOT / "desktop/src-tauri"
BACKEND = ROOT / "backend-rs"
# The updater's `<os>-<arch>` keys: the release must serve every installer it builds.
PLATFORMS = ("darwin-aarch64", "linux-x86_64", "windows-x86_64")
SEMVER = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z.-]+)?$")
PACKAGE_SECTION = re.compile(r"(?ms)(^\[package\]\s*\n.*?)(?=^\[|\Z)")
PACKAGE_VERSION = re.compile(r'(?m)^version = "([^"]+)"$')


def version(tag):
    """`v1.3.0` or `1.3.0` -> `1.3.0`; anything else is not a release the updater can compare."""
    value = tag[1:] if tag.startswith("v") else tag
    if not SEMVER.fullmatch(value):
        raise SystemExit(f"{tag!r} is not a semver release tag")
    return value


def _package_section_bounds(text, path):
    match = PACKAGE_SECTION.search(text)
    if not match:
        raise SystemExit(f"[package] section was not found in {path}")
    return match.span(1)


def _cargo_package_version(path):
    text = path.read_text(encoding="utf-8")
    start, end = _package_section_bounds(text, path)
    matches = PACKAGE_VERSION.findall(text[start:end])
    if len(matches) != 1:
        raise SystemExit(f"expected one [package] version in {path}, found {len(matches)}")
    return matches[0]


def _replace_cargo_package_version(path, value):
    text = path.read_text(encoding="utf-8")
    start, end = _package_section_bounds(text, path)
    updated, count = PACKAGE_VERSION.subn(f'version = "{value}"', text[start:end])
    if count != 1:
        raise SystemExit(f"expected one [package] version in {path}, found {count}")
    return text[:start] + updated + text[end:]


def _cargo_lock_pattern(package):
    return re.compile(rf'(?m)^(name = "{re.escape(package)}"\nversion = )"([^"]+)"$')


def _cargo_lock_version(path, package):
    matches = _cargo_lock_pattern(package).findall(path.read_text(encoding="utf-8"))
    if len(matches) != 1:
        raise SystemExit(f"expected one {package!r} entry in {path}, found {len(matches)}")
    return matches[0][1]


def _replace_cargo_lock_version(text, path, package, value):
    updated, count = _cargo_lock_pattern(package).subn(rf'\g<1>"{value}"', text)
    if count != 1:
        raise SystemExit(f"expected one {package!r} entry in {path}, found {count}")
    return updated


def stamp(tag, shell=SHELL, backend=None):
    """Writes the version into Cargo.toml and Cargo.lock for the desktop shell (and backend-rs
    when given): the app, its backups (#588), updater, and HTTP User-Agent all read it from there."""
    value = version(tag)
    shell_toml = shell / "Cargo.toml"
    shell_lock = shell / "Cargo.lock"
    writes = [
        (shell_toml, _replace_cargo_package_version(shell_toml, value)),
    ]
    shell_lock_text = _replace_cargo_lock_version(
        shell_lock.read_text(encoding="utf-8"), shell_lock, "picsou-desktop", value
    )
    if backend is not None:
        backend_toml = backend / "Cargo.toml"
        backend_lock = backend / "Cargo.lock"
        shell_lock_text = _replace_cargo_lock_version(shell_lock_text, shell_lock, "picsou", value)
        writes.extend([
            (backend_toml, _replace_cargo_package_version(backend_toml, value)),
            (
                backend_lock,
                _replace_cargo_lock_version(
                    backend_lock.read_text(encoding="utf-8"), backend_lock, "picsou", value
                ),
            ),
        ])
    writes.append((shell_lock, shell_lock_text))
    for path, content in writes:
        path.write_text(content, encoding="utf-8")
    return value


def check_versions(expected=None, root=ROOT):
    """Verifies frontend/package.json and the desktop + backend Cargo manifests/lockfiles agree."""
    pkg_path = root / "frontend/package.json"
    pkg_version = json.loads(pkg_path.read_text(encoding="utf-8")).get("version", "")
    if not isinstance(pkg_version, str) or not SEMVER.fullmatch(pkg_version):
        raise SystemExit(f"frontend/package.json has invalid semver version: {pkg_version!r}")

    target = version(expected) if expected is not None else pkg_version
    shell = root / "desktop/src-tauri"
    backend = root / "backend-rs"
    actual = {
        "frontend/package.json": pkg_version,
        "desktop/src-tauri/Cargo.toml (picsou-desktop)": _cargo_package_version(shell / "Cargo.toml"),
        "desktop/src-tauri/Cargo.lock (picsou-desktop)": _cargo_lock_version(shell / "Cargo.lock", "picsou-desktop"),
        "desktop/src-tauri/Cargo.lock (picsou)": _cargo_lock_version(shell / "Cargo.lock", "picsou"),
        "backend-rs/Cargo.toml (picsou)": _cargo_package_version(backend / "Cargo.toml"),
        "backend-rs/Cargo.lock (picsou)": _cargo_lock_version(backend / "Cargo.lock", "picsou"),
    }
    mismatches = [f"  - {label}: {found!r}" for label, found in actual.items() if found != target]
    if mismatches:
        raise SystemExit(
            f"version mismatch (expected {target!r}):\n"
            + "\n".join(mismatches)
            + f"\nRun: python3 .github/scripts/desktop_release.py stamp {target}"
        )
    return target


def nightly_version(date, root=ROOT):
    """`1.3.16` and `2026-12-23T10:16:28Z` -> `1.3.17-nightly.202612231016`.

    A prerelease of the next patch: above the release it follows, below the one it announces, so an
    app on a nightly is offered that release. The commit's date makes a later nightly newer, and
    the same commit published twice the same version.
    """
    released = json.loads((root / "frontend/package.json").read_text(encoding="utf-8"))["version"]
    major, minor, patch = version(released).split("-")[0].split(".")
    stamp = datetime.fromisoformat(date).astimezone(timezone.utc).strftime("%Y%m%d%H%M")
    return f"{major}.{minor}.{int(patch) + 1}-nightly.{stamp}"


def endpoint(repo):
    return f"https://github.com/{repo}/releases/latest/download/latest.json"


def nightly_endpoint(repo):
    """The `nightly` prerelease. `releases/latest` never lands on a prerelease."""
    return f"https://github.com/{repo}/releases/download/nightly/latest.json"


def config(pubkey, repo):
    if not pubkey.strip():
        raise SystemExit("the updater public key is empty")
    return {
        "bundle": {"createUpdaterArtifacts": True},
        "plugins": {
            "updater": {
                "pubkey": pubkey.strip(),
                "endpoints": [endpoint(repo)],
                # A progress window, no question: the user already chose Install in the tray.
                "windows": {"installMode": "passive"},
            },
            # Not among `endpoints`: the plugin falls back from one to the next, so a failed check
            # of the releases would offer a nightly to everyone. `update.rs` reads it.
            "picsou": {"nightlyEndpoint": nightly_endpoint(repo)},
        },
    }


def manifest(tag, repo, installers, now=None, value=None):
    """installers: {updater platform: installer path}, each with its `.sig` beside it.
    value: the version when the tag does not name it, which is a nightly."""
    platforms = {}
    for platform, installer in sorted(installers.items()):
        installer = Path(installer)
        signature = installer.with_name(installer.name + ".sig").read_text(encoding="utf-8").strip()
        if not signature:
            raise SystemExit(f"{installer.name}.sig is empty")
        platforms[platform] = {
            "signature": signature,
            "url": f"https://github.com/{repo}/releases/download/{quote(tag)}/{quote(installer.name)}",
        }
    if set(platforms) != set(PLATFORMS):
        raise SystemExit(f"latest.json needs {sorted(PLATFORMS)}, got {sorted(platforms)}")
    date = (now or datetime.now(timezone.utc)).strftime("%Y-%m-%dT%H:%M:%SZ")
    return {
        "version": version(value or tag),
        "notes": f"https://github.com/{repo}/releases/tag/{quote(tag)}",
        "pub_date": date,
        "platforms": platforms,
    }


def main(argv):
    match argv:
        case ["stamp", tag]:
            print(stamp(tag, SHELL, BACKEND))
        case ["check-versions"]:
            print(check_versions())
        case ["check-versions", expected]:
            print(check_versions(expected))
        case ["nightly-version", date]:
            print(nightly_version(date))
        case ["config", pubkey, repo]:
            print(json.dumps(config(pubkey, repo)))
        case ["manifest", tag, repo, *installers]:
            pairs = dict(item.split("=", 1) for item in installers if "=" in item)
            value = pairs.pop("version", None)
            print(json.dumps(manifest(tag, repo, pairs, value=value), indent=2))
        case _:
            raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
