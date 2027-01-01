"""A release names its changelog section and records its migrations."""

import hashlib
import importlib.util
import tempfile
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("cut_release", Path(__file__).with_name("cut-release.py"))
cut = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cut)

CHANGELOG = "# Changelog\n\n## Unreleased\n\n- A fix.\n\n## 0.2.2\n\n- Older.\n"


class CutRelease(unittest.TestCase):
    def test_versions(self):
        self.assertEqual(cut.next_version("0.2.2", "minor"), "0.3.0")
        self.assertEqual(cut.next_version("0.2.2", "patch"), "0.2.3")
        self.assertEqual(cut.next_version("0.2.2", "v1.0.0-rc.1"), "1.0.0-rc.1")

    def test_the_notes_move_under_the_version(self):
        self.assertEqual(cut.unreleased(CHANGELOG), "- A fix.")
        named = cut.name_release(CHANGELOG, "0.3.0", "DAY")
        self.assertEqual(cut.unreleased(named), "")
        self.assertIn("## Unreleased\n\n## 0.3.0 (DAY)\n\n- A fix.\n\n## 0.2.2\n", named)

    def test_only_unlisted_migrations_are_recorded(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name in ("0001_core.sql", "0002_more.sql"):
                (Path(tmp) / name).write_text(name)
            lines = cut.new_migrations("# v0.2.2\n0001 abc 0001_core.sql\n", Path(tmp))
        self.assertEqual(lines, [f"0002 {hashlib.sha384(b'0002_more.sql').hexdigest()} 0002_more.sql"])


if __name__ == "__main__":
    unittest.main()
