"""Fail-closed guards for parity callers of the legacy Python benchmark."""
import ast
from pathlib import Path
import re
import unittest
from urllib.parse import urlparse

ROOT = Path(__file__).resolve().parents[3]
RUNNER = ROOT / "tools/benchmark/rust-platform/benchmark_runner.py"


class SafetyTests(unittest.TestCase):
    def test_benchmark_guards(self):
        # Load only pure guard functions, without optional benchmark dependencies.
        tree = ast.parse(RUNNER.read_text())
        names = {"assert_safe_admin_url", "assert_safe_bench_db", "assert_safe_http_target"}
        constants = {"SAFE_LOOPBACK_PG_PORTS"}
        def selected(node):
            if isinstance(node, ast.FunctionDef):
                return node.name in names
            if isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name):
                return node.target.id in constants
            if isinstance(node, ast.Assign):
                return any(isinstance(target, ast.Name) and target.id in constants for target in node.targets)
            return False
        module = ast.Module(body=[node for node in tree.body if selected(node)], type_ignores=[])
        env = {"urlparse": urlparse, "re": re}
        exec(compile(module, str(RUNNER), "exec"), env)
        env["assert_safe_admin_url"]("postgresql://localhost:54330/postgres")
        env["assert_safe_bench_db"]("postgresql://localhost:54330/openvietgis_bench_064")
        env["assert_safe_http_target"]("http://127.0.0.1:18900")
        for name, value in (
            ("assert_safe_admin_url", "postgresql://localhost:54340/postgres"),
            ("assert_safe_admin_url", "postgresql://localhost:54330/postgres?host=evil"),
            ("assert_safe_bench_db", "postgresql://localhost:54330/openvietgis_test"),
            ("assert_safe_bench_db", "postgresql://localhost:54330/openvietgis_bench_x%22"),
            ("assert_safe_http_target", "https://openvietgis.cloud"),
            ("assert_safe_http_target", "http://127.0.0.1:8019"),
        ):
            with self.subTest(value=value), self.assertRaises(RuntimeError):
                env[name](value)


if __name__ == "__main__":
    unittest.main()
