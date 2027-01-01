"""The date check finds a future date whatever the person's git settings are."""

import pathlib
import subprocess
import sys
import tempfile
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parent / "check-test-dates.py"


def check(*config):
    """Run the check on a repository whose only change adds 2020-06-02 to a test."""
    with tempfile.TemporaryDirectory() as d:
        def git(*args):
            subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.com", *args], cwd=d, check=True, capture_output=True)

        git("init", "-q")
        git("commit", "-q", "--allow-empty", "--no-gpg-sign", "-m", "base")
        for key in config:
            git("config", key, "true")
        test = pathlib.Path(d, "crates/x/tests/t.rs")
        test.parent.mkdir(parents=True)
        test.write_text('let day = "2020-06-02";\n')
        git("add", ".")
        return {
            today: subprocess.run([sys.executable, SCRIPT, "--base", "HEAD", "--today", today], cwd=d, capture_output=True, text=True).returncode
            for today in ("2020-06-02", "2020-06-03")
        }


class AnyGitConfig(unittest.TestCase):
    def test_a_date_on_or_after_today_fails_and_a_past_one_passes(self):
        for config in ((), ("diff.mnemonicPrefix",), ("diff.noprefix",)):
            with self.subTest(config=config):
                self.assertEqual(check(*config), {"2020-06-02": 1, "2020-06-03": 0})


if __name__ == "__main__":
    unittest.main()
