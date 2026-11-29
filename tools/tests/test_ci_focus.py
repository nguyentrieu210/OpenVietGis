import tempfile
import unittest
from pathlib import Path

from tools.ci_focus import SCOPES, affected_rust_packages, classify, rust_packages


class FocusTests(unittest.TestCase):
    def test_single_module(self):
        self.assertEqual(classify(["crates/ovg-core/src/lib.rs"]), {"rust"})
        self.assertEqual(classify(["apps/web-next/src/main.tsx"]), {"web"})
        self.assertEqual(classify(["apps/mcp-rust/src/main.rs"]), {"mcp"})

    def test_parity_and_web_contract_scopes(self):
        self.assertEqual(classify(["fixtures/qgis-parity/compare_processing.py"]), {"parity"})
        self.assertEqual(classify(["tests/e17/contract.mjs"]), {"web"})
        self.assertEqual(classify(["fixtures/qgis-parity/generate.py"]), set(SCOPES))

    def test_reverse_workspace_dependencies(self):
        def package(name, deps):
            return {"id": name, "name": name, "dependencies": [
                {"name": dep, "path": "/" + dep} for dep in deps
            ]}
        graph = {"workspace_members": ["core", "engine", "api", "unrelated"],
                 "packages": [package("core", []), package("engine", ["core"]),
                              package("api", ["engine"]), package("unrelated", [])]}
        self.assertEqual(affected_rust_packages(["core"], graph), ["api", "core", "engine"])
        self.assertEqual(affected_rust_packages(["missing"], graph), [])

    def test_cross_cutting(self):
        self.assertEqual(classify(["Cargo.lock"]), set(SCOPES))
        self.assertEqual(classify(["apps/mobile/pubspec.yaml"]), set(SCOPES))
        self.assertEqual(classify([]), set(SCOPES))

    def test_mixed_and_docs(self):
        self.assertEqual(
            classify(["apps/api/x.py", "apps/web-next/x.ts", "docs/x.md"]),
            {"python", "web"},
        )
        self.assertEqual(classify(["docs/x.md"]), set())

    def test_direct_rust_packages_and_shared_fallback(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            crate = root / "crates" / "example"
            crate.mkdir(parents=True)
            (crate / "Cargo.toml").write_text('[package]\nname = "example"\n')
            self.assertEqual(
                rust_packages(["crates/example/src/lib.rs"], root), ["example"]
            )
            self.assertEqual(
                rust_packages(["crates/example/src/lib.rs", "Cargo.lock"], root), []
            )
            self.assertEqual(
                rust_packages(["crates/deleted/src/lib.rs"], root), []
            )
