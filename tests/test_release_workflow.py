"""Execute the workflow's packaging code against synthetic release trees."""

import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import textwrap
import unittest
import zipfile


ROOT = Path(__file__).resolve().parents[1]
CI = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
RELEASE = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
BINARIES = ("razkeep", "razkeep-bridge", "razkeep-agent", "razkeep-remote")
EXTENSION_FILES = {
    path.relative_to(ROOT).as_posix()
    for path in (ROOT / "browser-extension").rglob("*")
    if path.is_file()
    and "test" not in path.relative_to(ROOT / "browser-extension").parts
    and "node_modules" not in path.parts
    and "native-hosts" not in path.parts
    and path.suffix in {".js", ".css", ".html", ".json", ".ps1", ".svg", ".png", ".md"}
    and path.name != "package.json"
}


def step(name):
    match = re.search(
        rf"^      - name: {re.escape(name)}\n(.*?)(?=^      - |\Z)",
        CI, re.MULTILINE | re.DOTALL,
    )
    if match is None:
        raise AssertionError(f"Missing workflow step: {name}")
    return match[1]


def run_block(name):
    block = step(name).split("        run: |\n", 1)[1]
    return textwrap.dedent(block).rstrip()


def run_python(script, cwd, **env):
    return subprocess.run(
        [sys.executable, "-c", script], cwd=cwd,
        env={**os.environ, **env}, capture_output=True, text=True, timeout=10,
    )


class ReleaseWorkflowTests(unittest.TestCase):
    def test_archives_contain_the_runnable_payload_without_local_state(self):
        for target, platform, suffix, archive_format, extension in (
            ("x86_64-pc-windows-msvc", "Windows", ".exe", "zip", "zip"),
            ("x86_64-unknown-linux-gnu", "Linux", "", "gztar", "tar.gz"),
        ):
            for tag in ("v0.2.0", "v1.2.3-rc.1+build.7"):
                with self.subTest(platform=platform, tag=tag), tempfile.TemporaryDirectory() as directory:
                    fixture = Path(directory)
                    binaries = fixture / "target" / target / "release"
                    binaries.mkdir(parents=True)
                    for name in BINARIES:
                        path = binaries / (name + suffix)
                        path.write_bytes(("synthetic-" + name).encode())
                        path.chmod(0o755)
                    for name in ("README.md", "LICENSE", "DESIGN.md", "TODO.md"):
                        shutil.copy2(ROOT / name, fixture)
                    for name in ("assets", "docs", "design", "browser-extension"):
                        shutil.copytree(ROOT / name, fixture / name, ignore=shutil.ignore_patterns("node_modules", "native-hosts"))
                    for name in ("test/leak.txt", "node_modules/leak.txt", "native-hosts/session.json"):
                        path = fixture / "browser-extension" / name
                        path.parent.mkdir(parents=True, exist_ok=True)
                        path.write_text("private sentinel", encoding="utf-8")
                    (fixture / "vault.enc").write_bytes(b"private vault sentinel")
                    archive_name = f"Razkeep-{tag}-{platform}-x86_64"
                    result = run_python(
                        run_block("Package application"), fixture,
                        RUST_TARGET=target, EXE_SUFFIX=suffix,
                        ARCHIVE_NAME=archive_name, ARCHIVE_FORMAT=archive_format,
                    )
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    archive_path = fixture / f"{archive_name}.{extension}"
                    self.assertTrue(archive_path.is_file())
                    if archive_format == "zip":
                        with zipfile.ZipFile(archive_path) as archive:
                            files = {item.filename: archive.read(item) for item in archive.infolist() if not item.is_dir()}
                    else:
                        with tarfile.open(archive_path) as archive:
                            files = {item.name.removeprefix("./"): archive.extractfile(item).read() for item in archive.getmembers() if item.isfile()}
                    for name in BINARIES:
                        self.assertEqual(files[name + suffix], ("synthetic-" + name).encode())
                    self.assertTrue(EXTENSION_FILES.issubset(files.keys()), EXTENSION_FILES - files.keys())
                    self.assertTrue({"README.md", "LICENSE", "DESIGN.md", "TODO.md", "design/razkeep-concepts.html"}.issubset(files))
                    self.assertTrue(any(name.startswith("assets/") for name in files))
                    self.assertTrue(any(name.startswith("docs/") for name in files))
                    self.assertFalse(any("node_modules" in name or "native-hosts" in name or name.startswith("browser-extension/test/") for name in files))
                    self.assertNotIn("vault.enc", files)
                    self.assertFalse(any(b"private sentinel" in content for content in files.values()))
        upload = step("Upload validation package")
        self.assertIn("path: ${{ env.ARCHIVE_NAME }}.${{ matrix.archive_ext }}", upload)
        self.assertIn("if-no-files-found: error", upload)

    def test_missing_binary_fails_packaging(self):
        with tempfile.TemporaryDirectory() as directory:
            result = run_python(
                run_block("Package application"), directory,
                RUST_TARGET="missing-target", EXE_SUFFIX=".exe",
                ARCHIVE_NAME="Razkeep-v0.2.0-Windows-x86_64", ARCHIVE_FORMAT="zip",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(list(Path(directory).glob("*.zip")), [])

    def test_unsafe_tags_are_rejected_before_checkout_or_packaging(self):
        script = run_block("Validate release tag")
        self.assertNotIn("${{", script)
        self.assertLess(CI.index("name: Validate release tag"), CI.index("uses: actions/checkout"))
        for tag in ("v0.2.0", "v1.2.3-rc.1+build.7"):
            self.assertEqual(run_python(script, ROOT, RELEASE_TAG=tag).returncode, 0)
        for tag in ("", "v", "1.2.3", "v1/other", "v1\\other", "v1 bad", "v1\nother", "v1*", "v1?", "v1[0]", "v1; exit 0", "v$(printf unsafe)", "v" + chr(96) + "printf unsafe" + chr(96)):
            with self.subTest(tag=tag):
                self.assertNotEqual(run_python(script, ROOT, RELEASE_TAG=tag).returncode, 0)

    def test_manual_validation_cannot_publish(self):
        self.assertIn("workflow_dispatch:", RELEASE)
        self.assertIn("uses: ./.github/workflows/ci.yml", RELEASE)
        self.assertIn("needs: build_and_test", RELEASE)
        self.assertIn("if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/')", RELEASE)
        self.assertIn("draft: true", RELEASE)
        self.assertIn("make_latest: false", RELEASE)
        self.assertNotIn("draft: false", RELEASE)
        for runner in ("windows-latest", "ubuntu-22.04"):
            self.assertIn(f"os: {runner}", CI)
        for target in ("x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"):
            self.assertIn(f"target: {target}", CI)
        self.assertIn("cargo test --locked --all-targets", CI)
        self.assertIn("cargo clippy --locked --all-targets -- -D warnings", CI)
        self.assertIn("playwright@1.64.1", CI)
        self.assertIn("NODE_PATH:", step("Test browser extension"))


if __name__ == "__main__":
    unittest.main()
