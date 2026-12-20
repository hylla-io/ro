"""The Windows installer refuses unattended downgrades."""
import json
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


class WindowsUpdaterWorkflowTests(unittest.TestCase):
    def test_installer_downgrade_policy_uses_a_fixed_bundler(self):
        config = json.loads((ROOT / 'desktop/tauri.windows.conf.json').read_text())
        self.assertIs(config['bundle']['windows']['allowDowngrades'], False)
        package = json.loads((ROOT / 'desktop/package.json').read_text())
        version = package['devDependencies']['@tauri-apps/cli']
        self.assertRegex(version, r'^2\.\d+\.\d+$', 'pin a stable reviewed CLI release')
        self.assertGreaterEqual(tuple(map(int, version.split('.'))), (2, 12, 4),
                                'older bundled NSIS templates permit unattended downgrades')
        lock = (ROOT / 'pnpm-lock.yaml').read_text()
        desktop = lock.split('  desktop:\n', 1)[1].split('\n  frame:', 1)[0]
        self.assertIn(f'specifier: {version}\n        version: {version}', desktop)


if __name__ == '__main__':
    unittest.main()
