import hashlib
import os
import platform
import shutil
import tempfile
from pathlib import Path

from camoufox.addons import DefaultAddons, confirm_paths, get_addon_path
from camoufox.locale import MMDB_FILE, geoip_allowed
from camoufox.pkgman import CamoufoxFetcher, Version, unzip, webdl

CAMOUFOX_VERSION = '152.0.4'
CAMOUFOX_RELEASE = 'beta.30'
CAMOUFOX_SHA256 = {
    'x86_64': '5720d45b894ce1770543de024c6f10d514b38be560fa2dc3226b3d8586caf672',
    'arm64': '60447260af8bebdb0ec3f2aa72f687b879e5598367303de2e3fdbc7a5be8c124',
}

# Pin to a fixed release tag and SHA-256: GitHub API quotas are shared by CI
# runners, and a fixed tag keeps builds reproducible and verified.
MMDB_TAG = '2026.11.28'
MMDB_URL = (
    'https://github.com/P3TERX/GeoLite.mmdb/releases/download/'
    f'{MMDB_TAG}/GeoLite2-City.mmdb'
)
MMDB_SHA256 = 'ce083051f013703ab55d89e9daa85ce2b53d9aa0df4f295313079857bbd5ea92'

# Versioned AMO XPI URLs and SHA-256 digests for every DefaultAddons entry.
PINNED_ADDONS = {
    DefaultAddons.UBO: (
        'https://addons.mozilla.org/firefox/downloads/file/5316374/ublock_origin-1.77.4.xpi',
        '5ffd52b863d5a02a639423e90252f7a7f8866c5599e360970f4d1f69dfc4b74a',
    ),
}


def verify_sha256(stream, expected_sha256, label):
    stream.flush()
    stream.seek(0)
    digest = hashlib.sha256()
    while chunk := stream.read(1024 * 1024):
        digest.update(chunk)
    stream.seek(0)
    actual = digest.hexdigest()
    if actual != expected_sha256:
        raise ValueError(
            f'SHA-256 mismatch for {label}: expected {expected_sha256}, got {actual}'
        )
    return actual


class Pinned(CamoufoxFetcher):
    @staticmethod
    def get_platform_arch():
        machine = platform.machine().lower()
        architectures = {
            'x86_64': 'x86_64',
            'amd64': 'x86_64',
            'aarch64': 'arm64',
            'arm64': 'arm64',
        }
        try:
            return architectures[machine]
        except KeyError:
            raise RuntimeError(f'Unsupported architecture: {machine}') from None

    def fetch_latest(self):
        self._version_obj = Version(release=CAMOUFOX_RELEASE, version=CAMOUFOX_VERSION)
        self._url = (
            'https://github.com/daijro/camoufox/releases/download/'
            f'v{CAMOUFOX_VERSION}-{CAMOUFOX_RELEASE}/'
            f'camoufox-{CAMOUFOX_VERSION}-{CAMOUFOX_RELEASE}-lin.{self.arch}.zip'
        )

    def download_file(self, file, url):
        expected = CAMOUFOX_SHA256[self.arch]
        buffer = webdl(url, desc=f'Downloading Camoufox ({self.arch})', buffer=file)
        verify_sha256(buffer, expected, f'camoufox ({self.arch})')
        return buffer


def download_mmdb():
    geoip_allowed()

    target = Path(MMDB_FILE)
    target.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(
        dir=target.parent,
        prefix='.GeoLite2-City.',
        suffix='.tmp',
    )
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, 'w+b') as database:
            webdl(
                MMDB_URL,
                desc='Downloading GeoIP database',
                buffer=database,
            )
            verify_sha256(database, MMDB_SHA256, 'GeoLite2-City.mmdb')
        os.chmod(tmp_path, 0o644)
        os.replace(tmp_path, target)
    except Exception:
        tmp_path.unlink(missing_ok=True)
        raise


def download_addons(addons=None):
    selected = list(DefaultAddons) if addons is None else list(addons)
    for addon in selected:
        if addon not in PINNED_ADDONS:
            raise KeyError(f'Unpinned Camoufox addon: {addon.name}')
        url, expected_sha256 = PINNED_ADDONS[addon]
        addon_path = Path(get_addon_path(addon.name))
        if addon_path.exists():
            confirm_paths([str(addon_path)])
            continue

        addon_path.parent.mkdir(parents=True, exist_ok=True)
        staging = Path(tempfile.mkdtemp(dir=addon_path.parent, prefix=f'.{addon.name}.'))
        try:
            with tempfile.NamedTemporaryFile() as xpi:
                webdl(url, desc=f'Downloading addon ({addon.name})', buffer=xpi, bar=False)
                verify_sha256(xpi, expected_sha256, f'addon {addon.name}')
                unzip(xpi, str(staging), f'Extracting addon ({addon.name})', bar=False)
            confirm_paths([str(staging)])
            os.chmod(staging, 0o755)
            os.replace(staging, addon_path)
        except Exception:
            shutil.rmtree(staging, ignore_errors=True)
            raise


def install():
    Pinned().install()
    download_mmdb()
    download_addons()


if __name__ == '__main__':
    install()
