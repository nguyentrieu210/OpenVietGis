# Spec 065 synthetic parity fixture
Generate the synthetic data with the fixture generator pinned in Git history. Use a disposable project for the OpenVietGIS comparison.

Vector fixture: three contiguous 100m squares in EPSG:3857, numeric, text, boolean and null fields. Clip, point-buffer, invalid polygon, CSV and simple DXF supplied. Three small deterministic Float32 GeoTIFF rasters use EPSG:3857 with explicit NoData. The expected JSON is an analytical oracle, not a QGIS measurement or actual OVG output. QGIS 3.44 and authenticated OVG runs must independently capture outputs and screenshots; use a separate synthetic project with two separately authorized users. The scenario is a plan, not provisioned users or a passed two-user test.

Recommended comparison views: 1280×800, 1440×900, 1920×1080, mobile 390×844; record actual task time, clicks and p95 separately on matched fixtures.

Independent oracle: run `psql -X -v ON_ERROR_STOP=1 -f vector-oracle.sql` against a newly created disposable PostGIS database only. It asserts planar clip, dissolve, buffer and invalid polygon. The SQL uses synthetic coordinates, creates temporary tables and rolls back. It does not invoke the OpenVietGIS API or QGIS Desktop.

QGIS 3.44 reference engine runner (requires installed QGIS 3.44 and its system Python bindings, Processing plugin and isolated QGIS profile):

```sh
oracle_dir=$(mktemp -d)
git show e58dc615d81dc967cc2416e16531cc0b98fd5ddb:fixtures/qgis-parity/generate.py > "$oracle_dir/generate.py"
python3 "$oracle_dir/generate.py" --out "$oracle_dir/fixtures"
(cd "$oracle_dir/fixtures" && sha256sum -c SHA256SUMS.txt)
QT_QPA_PLATFORM=offscreen /usr/bin/python3 fixtures/qgis-parity/qgis_oracle.py \
  --fixtures "$oracle_dir/fixtures" --out "$oracle_dir/reference"
```

The output directory must not already exist. The runner verifies the fixture manifest, requires QGIS 3.44, executes native vector algorithms and records actual measured areas/counts, map render checksums and a reusable QGIS project. It does not measure interactive UI, produce paired screenshots, or authenticate OVG. Open the project in the isolated QGIS Desktop environment for manual paired steps. This runner has not yet been executed against QGIS 3.44.
