# Personal navigation bookmarks

`GET` and `PUT /api/v1/organizations/{organization_id}/projects/{project_id}/me/navigation-bookmarks` require a human session with full `project.read`. A project viewer can maintain a personal list. The endpoint derives ownership from the authenticated account and the authorized project. Restricted GIS sessions are denied. Success responses carry `Cache-Control: no-store`.

Both methods return the same snapshot shape. The first `GET` returns revision `0` and an empty list. A `PUT` includes the scope, revision and CRS returned by `GET`, plus the replacement list and the normal CSRF header. The server checks the echoed scope against the verified session and project before comparing the revision. Scope or revision mismatch returns `409`. Reopening a bookmark fetches the current list before moving the map.

```json
{
  "scope": {
    "account_id": "00000000-0000-4000-8000-000000000001",
    "organization_id": "00000000-0000-4000-8000-000000000002",
    "project_id": "00000000-0000-4000-8000-000000000003"
  },
  "revision": 0,
  "crs": "EPSG:4326",
  "items": [
    {
      "id": "00000000-0000-4000-8000-000000000004",
      "label": "Biên Hòa",
      "point": [106.8, 10.9],
      "extent": [106.7, 10.8, 106.9, 11.0],
      "source": "OpenStreetMap",
      "attribution": "© OpenStreetMap contributors",
      "osm_id": 42,
      "osm_type": "node"
    }
  ]
}
```

Lists hold up to 100 distinct bookmark IDs. Points are longitude and latitude. Optional extents are west, south, east and north, with latitude limited to the shared map range. Labels, sources and optional attribution are bounded plain text. The browser uses the same server list in the connected 2D and 3D project views.

Migration `0065_navigation_bookmarks` adds one private snapshot per account, organization and project. Forced row-level security checks the transaction's verified actor, organization and project. Rolling back the application can leave the additive table in place. Downgrading the migration deletes saved bookmarks, so preserve the data before a database downgrade.
