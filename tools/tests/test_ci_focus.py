import unittest

from tools.ci_focus import SCOPES, classify


class FocusTests(unittest.TestCase):
    def test_single_module(self):
        self.assertEqual(classify(["crates/ovg-core/src/lib.rs"]), {"rust"})
        self.assertEqual(classify(["apps/web-next/src/main.tsx"]), {"web"})
        self.assertEqual(classify(["apps/mcp-rust/src/main.rs"]), {"mcp"})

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
