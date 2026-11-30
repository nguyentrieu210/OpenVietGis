"""Source-level regression checks; native Cargo resolution remains a separate test."""
import json
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MANIFESTS = (
    'apps/desktop/src-tauri', 'apps/desktop/managed-host', 'crates/ovg-mobile-ffi',
    'crates/ovg-project-store', 'crates/ovg-mobile-engine', 'crates/ovg-local-storage',
)
REQUIRED = ('ovg-project-store', 'ovg-mobile-engine', 'ovg-local-storage', 'ovg-spatial',
            'ovg-core', 'ovg-processing', 'ovg-sync')


def manifest(folder):
    return tomllib.loads((ROOT / folder / 'Cargo.toml').read_text())


class SharedCorePathsTest(unittest.TestCase):
    def test_shared_crates_resolve_to_canonical_checkout(self):
        for folder in MANIFESTS:
            for name, dep in manifest(folder)['dependencies'].items():
                if name.startswith('ovg-'):
                    with self.subTest(folder=folder, name=name):
                        self.assertNotIn('git', dep)
                        self.assertEqual((ROOT / folder / dep['path']).resolve(),
                                         ROOT / 'crates' / name)
                        self.assertEqual(manifest('crates/' + name)['package']['name'], name)

    def test_plain_sqlite_and_managed_sqlcipher_remain_separate(self):
        plain = [manifest(p)['dependencies']['rusqlite'] for p in
                 ('apps/desktop/src-tauri', 'crates/ovg-project-store', 'crates/ovg-local-storage')]
        self.assertEqual(len({p['version'] for p in plain}), 1)
        for p in plain:
            self.assertIn('bundled', p['features'])
            self.assertFalse(any('sqlcipher' in f for f in p['features']))
        managed = manifest('crates/ovg-managed-mobile')
        self.assertIn('bundled-sqlcipher-vendored-openssl', managed['dependencies']['rusqlite']['features'])
        self.assertIn('workspace', managed)
        self.assertIn('workspace', manifest('apps/desktop/managed-host'))

    def test_flutter_packaging_includes_feature_folders(self):
        for name in ('spec073-wave1-flutter.yml', 'spec073-wave7-ios.yml'):
            workflow = (ROOT / '.github/workflows' / name).read_text()
            self.assertIn('cp -R "$GITHUB_WORKSPACE/apps/mobile-flutter/lib/." lib/', workflow)
            self.assertIn('["ovg-mobile-engine","ovg-local-storage","ovg-project-store"]', workflow)
            self.assertNotIn('git = "https://github.com/nguyentrieu210/OpenVietGis"', workflow)

    def test_metadata_guard_rejects_remote_and_duplicate_core(self):
        packages = [{'name': n, 'id': n, 'source': None} for n in REQUIRED]
        script = ROOT / 'infra/mobile/check-unified-graph.py'
        with tempfile.TemporaryDirectory() as temp:
            p = Path(temp) / 'metadata.json'
            def run(items):
                p.write_text(json.dumps({'packages': items}))
                return subprocess.run([sys.executable, str(script), str(p)], capture_output=True)
            self.assertEqual(run(packages).returncode, 0)
            self.assertNotEqual(run([{**packages[0], 'source': 'git+https://example.invalid'}] + packages[1:]).returncode, 0)
            self.assertNotEqual(run(packages + [packages[0]]).returncode, 0)


if __name__ == '__main__':
    unittest.main()
