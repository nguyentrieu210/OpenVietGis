#!/usr/bin/env python3
"""Run the authenticated navigation contracts on a migrated disposable PostGIS database."""

from __future__ import annotations

import argparse
import os
import tempfile
from pathlib import Path
from uuid import uuid4

import psycopg
import run as parity
from e12_catalog import set_project_role
from psycopg.types.json import Jsonb
from run import baseline

FEATURES = {"ed-0000001": "Đường thử nghiệm 12%", "ed-0000002": "Đường thử nghiệm 12X"}


def project_path(fixture: dict, side: str) -> str:
    return (
        f"/api/v1/organizations/{fixture[f'org_{side}_id']}"
        f"/projects/{fixture[f'project_{side}_id']}"
    )


def check_locator(rust, owner: str, fixture: dict) -> None:
    url = project_path(fixture, "a") + "/navigation/locator"
    layer = fixture["layers"]["edit_4326"]
    headers = parity.session_headers(fixture["session_a_token"])
    with psycopg.connect(owner) as conn:
        for feature_id, label in FEATURES.items():
            update = conn.execute(
                """UPDATE spatial.reference_features SET attributes = attributes || %s
                WHERE source_id = %s AND feature_id = %s""",
                (Jsonb({"name": label}), layer["source_id"], feature_id),
            )
            assert update.rowcount == 1

    def search(query: str, kind: str) -> dict:
        result = rust.get(url, params={"q": query, "kind": kind}, headers=headers)
        assert result.status_code == 200, result.text
        assert result.headers["cache-control"] == "no-store"
        body = result.json()
        assert body["account_id"] == str(fixture["user_a_id"])
        assert body["organization_id"] == str(fixture["org_a_id"])
        assert body["project_id"] == str(fixture["project_a_id"])
        return body

    def expect_feature_ids(items: list, ids: list[str]) -> None:
        assert [item["feature_id"] for item in items] == ids
        for item in items:
            assert item == {
                "kind": "feature",
                "label": FEATURES[item["feature_id"]],
                "feature_id": item["feature_id"],
                "layer_id": str(layer["layer_id"]),
                "layer_name": "Bench Mutable Edit Layer",
                "layer_revision": 1,
                "source_id": str(layer["source_id"]),
                "content_revision": layer["content_revision"],
                "schema_revision": layer["schema_revision"],
            }

    set_project_role(owner, fixture, "viewer", scoped=False)
    expect_feature_ids(search("DUONG thu nghiem", "feature")["items"], list(FEATURES))
    expect_feature_ids(search("duong 12%", "feature")["items"], ["ed-0000001"])
    layer_hits = search("Mutable Edit", "layer")["items"]
    assert [(hit["kind"], hit["layer_id"]) for hit in layer_hits] == [
        ("layer", str(layer["layer_id"]))
    ]
    limited = search("ed-000", "feature")
    assert limited["truncated"] and len(limited["items"]) == 30
    assert rust.get(url, params={"q": "%_"}, headers=headers).status_code == 422
    assert rust.get(url, params={"q": "edit"}).status_code == 401
    foreign = project_path(fixture, "b") + "/navigation/locator"
    assert rust.get(foreign, params={"q": "bench"}, headers=headers).status_code == 404

    set_project_role(owner, fixture, "viewer", scoped=True)
    assert search("duong", "feature")["items"] == []
    rule = uuid4()
    with psycopg.connect(owner) as conn:
        conn.execute(
            """INSERT INTO gis_access.rules
                 (organization_id, project_id, id, user_id, layer_id, source_id, actions, feature_ids)
               VALUES (%s, %s, %s, %s, %s, %s, ARRAY['read'], ARRAY['ed-0000002'])""",
            (
                fixture["org_a_id"],
                fixture["project_a_id"],
                rule,
                fixture["user_a_id"],
                layer["layer_id"],
                layer["source_id"],
            ),
        )
    expect_feature_ids(search("duong thu nghiem", "feature")["items"], ["ed-0000002"])
    assert search("mutable", "layer")["items"] == layer_hits
    with psycopg.connect(owner) as conn:
        conn.execute(
            "UPDATE gis_access.rules SET revoked_at = now() WHERE id = %s", (rule,)
        )
    assert search("duong", "feature")["items"] == []
    assert search("mutable", "layer")["items"] == []


def check_bookmarks(rust, owner: str, fixture: dict) -> None:
    set_project_role(owner, fixture, "viewer", scoped=False)
    url = project_path(fixture, "a") + "/me/navigation-bookmarks"
    viewer = parity.session_headers(fixture["session_a_token"])
    writer = {**viewer, "x-openvietgis-csrf": fixture["csrf_a_token"]}

    def snapshot(response) -> dict:
        assert response.status_code == 200, response.text
        assert response.headers["cache-control"] == "no-store"
        return response.json()

    empty = snapshot(rust.get(url, headers=viewer))
    assert empty == {
        "scope": {
            "account_id": str(fixture["user_a_id"]),
            "organization_id": str(fixture["org_a_id"]),
            "project_id": str(fixture["project_a_id"]),
        },
        "revision": 0,
        "crs": "EPSG:4326",
        "items": [],
    }
    bookmark = {
        "id": str(uuid4()),
        "label": "Biên Hòa",
        "point": [106.8, 10.9],
        "extent": [106.7, 10.8, 106.9, 11.0],
        "source": "OpenStreetMap",
        "osm_id": 42,
        "osm_type": "node",
        "attribution": "© OpenStreetMap contributors",
    }
    body = {**empty, "items": [bookmark]}
    assert rust.put(url, headers=viewer, json=body).status_code == 403
    saved = snapshot(rust.put(url, headers=writer, json=body))
    assert saved == {**body, "revision": 1}
    assert rust.put(url, headers=writer, json=body).status_code == 409
    forged = {
        **saved,
        "scope": {**saved["scope"], "account_id": str(fixture["user_b_id"])},
    }
    assert rust.put(url, headers=writer, json=forged).status_code == 409
    assert snapshot(rust.get(url, headers=viewer)) == saved

    foreign = parity.session_headers(fixture["session_b_token"])
    foreign_url = project_path(fixture, "b") + "/me/navigation-bookmarks"
    assert rust.get(url, headers=foreign).status_code == 404
    foreign_snapshot = snapshot(rust.get(foreign_url, headers=foreign))
    assert foreign_snapshot["scope"]["account_id"] == str(fixture["user_b_id"])
    assert foreign_snapshot["items"] == []

    set_project_role(owner, fixture, "viewer", scoped=True)
    assert rust.get(url, headers=viewer).status_code == 403
    assert rust.put(url, headers=writer, json=saved).status_code == 403
    set_project_role(owner, fixture, "viewer", scoped=False)
    cleared = snapshot(rust.put(url, headers=writer, json={**saved, "items": []}))
    assert cleared == {**empty, "revision": 2}


def check_network_endpoints(rust, fixture: dict) -> None:
    headers = parity.session_headers(fixture["session_a_token"])
    requests = (
        (
            "matrix",
            {"sources": "106.5,11", "targets": "106.7,10.8;106.8,10.9"},
            {"sources": "106.5,91"},
        ),
        (
            "isochrone",
            {"lon": "106.5", "lat": "11", "minutes": "5,20"},
            {"minutes": "5,5"},
        ),
        (
            "optimize",
            {"locations": "106.5,11;106.7,10.8;106.8,10.9"},
            {"locations": "106.5,11;106.8,10.9"},
        ),
    )
    for action, valid, invalid in requests:
        url = f"/api/v1/routing/{action}"
        anonymous = rust.get(url, params=valid)
        assert anonymous.status_code == 401, anonymous.text
        malformed = rust.get(url, params={**valid, **invalid}, headers=headers)
        assert malformed.status_code == 422, malformed.text
        unknown = rust.get(
            url, params={**valid, "provider_url": "provider"}, headers=headers
        )
        assert unknown.status_code == 400, unknown.text
        unavailable = rust.get(url, params=valid, headers=headers)
        assert unavailable.status_code == 503, unavailable.text


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    candidate = parser.parse_args().candidate.resolve(strict=True)
    admin = os.environ.get("OVG_PARITY_PG_ADMIN_URL", baseline.DEFAULT_ADMIN_PG_URL)
    with tempfile.TemporaryDirectory(prefix="ovg-spec070-navigation-") as directory:
        work = Path(directory)
        with parity.database(admin) as (owner, runtime):
            artifacts = work / "artifacts"
            artifacts.mkdir()
            parity.configure_python(owner, runtime, artifacts)
            baseline.run_alembic_upgrade(owner, runtime)
            fixture = baseline.seed_benchmark_database(
                owner,
                seed=20261130,
                scales=["1k"],
                csrf_secret=baseline.DEFAULT_CSRF_SECRET,
            )
            with parity.rust_client(candidate, runtime, work) as rust:
                check_bookmarks(rust, owner, fixture)
                check_locator(rust, owner, fixture)
                check_network_endpoints(rust, fixture)
    print(
        "PASS SPEC 070 locator, bookmarks and network endpoint guards on migrated PostGIS"
    )


if __name__ == "__main__":
    main()
