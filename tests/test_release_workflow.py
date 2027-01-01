"""Local release-name regression; uses only Python's standard library and Bash."""

import os
from pathlib import Path
import re
import shutil
import subprocess
import textwrap
import unittest


ROOT = Path(__file__).resolve().parents[1]
BASH = shutil.which("bash") or "bash"
WORKFLOW = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
STEPS = dict(
    step.split("\n", 1)
    for step in re.split(r"^      - name: ", WORKFLOW, flags=re.MULTILINE)[1:]
)


def scalar(block, key, default=None):
    match = re.search(rf"^\s+{key}: (.+)$", block, re.MULTILINE)
    return match[1] if match else default


def environment(block):
    return dict(re.findall(r"^ +([A-Z_]+): (.+)$", block, re.MULTILINE))


def expand(value, context):
    return re.sub(r"\$\{\{\s*([^{}]+?)\s*\}\}", lambda m: context[m[1]], value)


def run_block(step):
    return textwrap.dedent(step.split("        run: |\n", 1)[1]).strip()


def bash(script, env):
    return subprocess.run(
        [BASH, "--noprofile", "--norc", "-euo", "pipefail", "-c", script],
        cwd=ROOT, env={**os.environ, **env}, capture_output=True, text=True,
        timeout=10,
    )


class ReleaseWorkflowTests(unittest.TestCase):
    def test_linux_archive_name_matches_packaging_and_upload(self):
        job_env = environment(WORKFLOW.split("    steps:", 1)[0])
        for tag in ("v0.2.0", "v1.2.3-rc.1+build.7"):
            with self.subTest(tag=tag):
                context = {"github.ref_name": tag}
                env = {k: expand(v, context) for k, v in job_env.items()}
                context.update({f"env.{k}": v for k, v in env.items()})
                filename = f"RustyVault-{tag}-Linux-x86_64.tar.gz"
                upload = expand(scalar(STEPS["Publish release"], "files"), context)
                self.assertEqual(upload, filename)
                packaging = run_block(STEPS["Package Linux archive"])
                self.assertIn('"$ARCHIVE_NAME"', packaging)
                self.assertNotIn("github.ref", packaging)
                stubs = 'cp() { :; }; tar() { printf "%s\\n" "$@"; };\n'
                result = bash(stubs + expand(packaging, context), env)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertEqual(
                    result.stdout.splitlines(),
                    ["-czf", upload, "rusty-vault", "razkeep-agent", "razkeep-remote", "README.md", "LICENSE",
                     "DESIGN.md", "assets", "docs"],
                )
                self.assertIn(
                    "cp target/x86_64-unknown-linux-gnu/release/razkeep-agent .",
                    packaging,
                )
                self.assertIn(
                    "cp target/x86_64-unknown-linux-gnu/release/razkeep-remote .",
                    packaging,
                )

    def test_unsafe_tags_are_rejected_before_build_or_packaging(self):
        self.assertEqual(next(iter(STEPS)), "Validate release tag")
        validation = STEPS["Validate release tag"]
        script = run_block(validation)
        self.assertNotIn("${{", script)
        for tag in ("", "1.2.3", "v1/other", "v1\\other", "v1 bad", "v1\nother", "v1*", "v1?", "v1[0]", "v1; exit 0", "v$(printf unsafe)", "v`printf unsafe`"):
            with self.subTest(tag=tag):
                env = {k: expand(v, {"github.ref_name": tag}) for k, v in environment(validation).items()}
                result = bash(script, env)
                self.assertNotEqual(result.returncode, 0, result.stdout)


if __name__ == "__main__":
    unittest.main()
