import json
from pathlib import Path

from tools import check_contracts

ROOT = Path(__file__).resolve().parents[2]
CONTRACTS = ("auth-session", "tenant-core", "service-admin", "spatial-catalog", "map-workspace", "import-export")

def test_contract_validation_covers_all_integrated_contracts() -> None:
    expected_specs = {ROOT / "contracts/openapi" / f"{name}-api.yaml" for name in CONTRACTS}
    expected_outputs = {ROOT / "packages/client-sdk/src/generated" / f"{name}.ts" for name in CONTRACTS}
    assert expected_specs <= set(check_contracts.OPENAPI_FILES)
    assert expected_outputs <= set(check_contracts.GENERATED_FILES)
    assert check_contracts.validate_contracts() == []

def test_sdk_generator_covers_all_integrated_contracts() -> None:
    package = json.loads((ROOT / "packages/client-sdk/package.json").read_text(encoding="utf-8"))
    commands = package["scripts"]["generate:contracts"].split(" && ")
    for name in CONTRACTS:
        assert (
            f"openapi-typescript ../../contracts/openapi/{name}-api.yaml "
            f"-o src/generated/{name}.ts"
        ) in commands
