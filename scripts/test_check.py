"""The plan never skips a check a change can break."""

import re
import subprocess
import unittest

import check


def needs(*paths):
    return set(check.plan(paths))


class Plan(unittest.TestCase):
    def test_a_docs_change_runs_only_the_repo_check(self):
        self.assertEqual(needs("docs/API.md", "CHANGELOG.md", "README.md"), {"repo"})

    def test_a_ui_change_runs_the_ui_and_the_served_app(self):
        self.assertEqual(needs("ui/src/App.tsx"), {"repo", "ui", "smoke"})

    def test_a_crate_change_runs_the_rust_checks(self):
        self.assertEqual(needs("crates/op-core/src/store.rs"), {"repo", "lint", "test", "smoke"})

    def test_a_dependency_change_runs_every_system(self):
        for path in ("crates/op-core/Cargo.toml", "apps/desktop/src-tauri/Cargo.toml", "Cargo.lock"):
            self.assertLessEqual({"deps", "macos", "windows", "test"}, needs(path), path)

    def test_the_desktop_app_runs_on_macos(self):
        self.assertIn("macos", needs("apps/desktop/src-tauri/src/lib.rs"))

    def test_an_unknown_path_or_the_pipeline_itself_runs_everything(self):
        for path in ("new-thing/x.txt", ".github/workflows/ci.yml", "scripts/check.py", "rust-toolchain.toml", ".bun-version"):
            self.assertEqual(needs(path), check.EVERYTHING, path)

    def test_every_file_rust_reads_outside_its_crate_runs_the_tests(self):
        """Embedding a new directory without a rule for it would skip the tests."""
        sources = subprocess.run(
            ["git", "grep", "-hoE", r'"[^"]*\.\./\.\./[^"]+"', "--", "crates/*.rs", "simulation/*.rs", "tools/*.rs"],
            cwd=check.ROOT, check=True, capture_output=True, text=True,
        ).stdout.split("\n")
        read = {re.sub(r'.*(\.\./)+', "", s.strip('"')) for s in sources if s}
        self.assertIn("seed", read)
        for path in read - {"ui"}:  # op-server embeds ui/dist; smoke drives it
            probe = path if "." in path.rsplit("/", 1)[-1] else f"{path}/x"
            self.assertIn("test", needs(probe), f"add a rule for {path} to scripts/check.py")


class Workflow(unittest.TestCase):
    def test_ci_has_a_job_for_every_check_and_the_gate_waits_for_it(self):
        text = (check.ROOT / ".github/workflows/ci.yml").read_text()
        jobs = set(re.findall(r"^  ([a-z]+):$", text.split("\njobs:\n")[1], re.M))
        self.assertEqual(jobs - {"plan", "gate"}, check.EVERYTHING)
        gate = re.search(r"^  gate:\n(?:    .*\n)*?    needs: \[(.*)\]", text, re.M)
        self.assertEqual(set(gate[1].split(", ")), jobs - {"gate"})


if __name__ == "__main__":
    unittest.main()
