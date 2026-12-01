"""Staged multi-format import for House Numbering evidence."""

from __future__ import annotations

import csv
import io
import json
import re
import struct
import zipfile
from dataclasses import dataclass
from datetime import UTC, date, datetime
from hashlib import sha256
from pathlib import PurePosixPath
from typing import Any
from uuid import UUID, uuid4
from xml.etree import ElementTree as ET

import ezdxf
import shapefile
from openvietgis_api.domains.authorization.context import AuthorizationContext
from openvietgis_api.domains.platform_errors import PlatformValidationError
from openvietgis_api.module_sdk import put_module_artifact
from sqlalchemy import text
from sqlalchemy.orm import Session

from modules.house_numbering.domain import validate_import_counts

_ALLOWED_FORMATS = {"csv", "xlsx", "geojson", "dxf", "shapefile_zip"}
_ALLOWED_ORIGINS = {"certificate", "cad", "survey", "legacy", "manual"}
_ALLOWED_CONFIDENCE = {"authoritative", "observed", "estimated"}


@dataclass(frozen=True, slots=True)
class ParsedImport:
    rows: list[dict[str, Any]]
    encoding: str | None
    row_numbers: list[int] | None = None


def _decode_text(data: bytes) -> tuple[str, str]:
    for encoding in ("utf-8-sig", "utf-8", "cp1258"):
        try:
            return data.decode(encoding), encoding
        except UnicodeDecodeError:
            continue
    raise PlatformValidationError("unsupported text encoding", code="IMPORT_ENCODING")


def _parse_csv(data: bytes) -> ParsedImport:
    decoded, encoding = _decode_text(data)
    sample = decoded[:8192]
    try:
        dialect = csv.Sniffer().sniff(sample, delimiters=",;\t|")
    except csv.Error:
        dialect = csv.excel
    reader = csv.reader(io.StringIO(decoded, newline=""), dialect=dialect)
    rows, numbers = [], []
    try:
        headers = next(reader, None)
        if not headers:
            raise PlatformValidationError("CSV has no header", code="IMPORT_HEADER")
        while True:
            first_line = reader.line_num + 1
            fields = next(reader, None)
            if fields is None:
                break
            if not fields:
                continue
            if len(rows) == 50_000:
                raise PlatformValidationError(
                    "too many import rows", code="IMPORT_ROW_LIMIT"
                )
            row = {
                key: fields[i] if i < len(fields) else None
                for i, key in enumerate(headers)
            }
            if len(fields) > len(headers):
                row["None"] = fields[len(headers) :]
            rows.append(row)
            numbers.append(first_line)
    except csv.Error as exc:
        raise PlatformValidationError("Invalid CSV record", code="IMPORT_CSV") from exc
    return ParsedImport(rows, encoding, numbers)


def _xlsx_part(archive: zipfile.ZipFile, name: str) -> ET.Element:
    raw = archive.read(name)
    if b"<!DOCTYPE" in raw.replace(b"\0", b""):
        raise ValueError("DTD in worksheet")
    return ET.fromstring(raw)


def _xlsx_target(rel: ET.Element) -> str:
    target = rel.attrib["Target"]
    if (
        rel.get("TargetMode") == "External"
        or target.startswith("//")
        or ":" in target
        or "\\" in target
        or ".." in target.split("/")
    ):
        raise PlatformValidationError("Unsafe XLSX archive", code="IMPORT_ARCHIVE")
    return target[1:] if target.startswith("/") else "xl/" + target.removeprefix("./")


def _xlsx_workbook_parts(archive: zipfile.ZipFile) -> tuple[str, str | None]:
    strings = (
        "xl/sharedStrings.xml" if "xl/sharedStrings.xml" in archive.namelist() else None
    )
    if "xl/workbook.xml" not in archive.namelist():
        return "xl/worksheets/sheet1.xml", strings
    book = _xlsx_part(archive, "xl/workbook.xml")
    rels = {r.get("Id"): r for r in _xlsx_part(archive, "xl/_rels/workbook.xml.rels")}
    for rel in rels.values():
        if rel.get("Type", "").endswith("/sharedStrings"):
            strings = _xlsx_target(rel)
            break
    for sheet in book.findall(".//{*}sheets/{*}sheet"):
        rid = next(
            (v for k, v in sheet.attrib.items() if k.endswith("/relationships}id")),
            None,
        )
        rel = rels[rid]
        if rel.get("Type", "").endswith("/worksheet"):
            return _xlsx_target(rel), strings
    raise ValueError("Missing worksheet")


def _xlsx_text(node: ET.Element) -> str:
    # Phonetic annotations are not part of the displayed text.
    return "".join(
        t.text or "" for t in node.findall("{*}t") + node.findall("{*}r/{*}t")
    )


def _parse_xlsx(data: bytes) -> ParsedImport:
    try:
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            entries = archive.infolist()
            names = [f.filename.replace("\\", "/") for f in entries]
            if (
                len(entries) > 1024
                or len(set(names)) != len(names)
                or sum(f.file_size for f in entries) > 64 * 1024 * 1024
                or any(
                    n.startswith("/") or ":" in n or ".." in n.split("/") for n in names
                )
                or any(
                    f.flag_bits & 1 or (f.external_attr >> 16) & 0o170000 == 0o120000
                    for f in entries
                )
            ):
                raise PlatformValidationError(
                    "Unsafe XLSX archive", code="IMPORT_ARCHIVE"
                )
            shared = []
            sheet_path, strings_path = _xlsx_workbook_parts(archive)
            if strings_path:
                shared = [
                    _xlsx_text(si)
                    for si in _xlsx_part(archive, strings_path).findall("{*}si")
                ]
            sheet = _xlsx_part(archive, sheet_path)
        header: dict[int, str] = {}
        rows, row_numbers = [], []
        previous = 0
        output_size = len('{"rows":[],"encoding":null,"row_numbers":[]}')
        empty_row_size = 0
        for i, row in enumerate(sheet.findall("{*}sheetData/{*}row")):
            if i > 50_000:
                raise PlatformValidationError(
                    "too many import rows", code="IMPORT_ROW_LIMIT"
                )
            number = int(row.get("r", previous + 1))
            if not previous < number <= 1048576:
                raise ValueError("Invalid row reference")
            previous = number
            values = {}
            col = 0
            for cell in row.findall("{*}c"):
                next_col = col + 1
                if (ref := cell.get("r")) is not None:
                    match = re.fullmatch(r"([A-Za-z]{1,3})([0-9]+)", ref)
                    if not match or int(match[2]) != number:
                        raise ValueError("Invalid cell reference")
                    next_col = 0
                    for letter in match[1].upper():
                        next_col = next_col * 26 + ord(letter) - ord("A") + 1
                if not col < next_col <= 16384:
                    raise ValueError("Invalid column")
                col = next_col
                if i and col not in header:
                    continue
                raw = cell.findtext("{*}v") or ""
                if cell.get("t") == "inlineStr":
                    inline = cell.find("{*}is")
                    raw = "" if inline is None else _xlsx_text(inline)
                elif cell.get("t") == "s" and raw:
                    index = int(raw)
                    if index < 0:
                        raise ValueError("Invalid shared string")
                    raw = shared[index]
                values[col] = raw
            if not i:
                header = {c: v.strip() for c, v in values.items() if v.strip()}
                if len(set(header.values())) != len(header):
                    raise PlatformValidationError(
                        "Duplicate XLSX headings", code="IMPORT_HEADER"
                    )
                empty_row_size = len(
                    json.dumps(
                        dict.fromkeys(header.values(), ""),
                        ensure_ascii=False,
                        separators=(",", ":"),
                    ).encode()
                )
            else:
                output_size += empty_row_size + len(str(number)) + (2 if rows else 0)
                for value in values.values():
                    output_size += (
                        len(json.dumps(value, ensure_ascii=False).encode()) - 2
                    )
                    if output_size > 64 * 1024 * 1024:
                        break
                if output_size > 64 * 1024 * 1024:
                    raise PlatformValidationError(
                        "Format payload exceeds byte limit", code="REPORT_SIZE_EXCEEDED"
                    )
                rows.append({name: values.get(c, "") for c, name in header.items()})
                row_numbers.append(number)
            if not header:
                break
        if not header:
            raise PlatformValidationError("XLSX has no header", code="IMPORT_HEADER")
        return ParsedImport(rows, None, row_numbers)
    except (
        zipfile.BadZipFile,
        KeyError,
        IndexError,
        ValueError,
        ET.ParseError,
        NotImplementedError,
    ) as exc:
        raise PlatformValidationError(
            "Invalid XLSX workbook", code="IMPORT_XLSX"
        ) from exc


def _parse_geojson(data: bytes) -> ParsedImport:
    decoded, encoding = _decode_text(data)
    try:
        payload = json.loads(decoded)
    except json.JSONDecodeError as exc:
        raise PlatformValidationError("invalid GeoJSON", code="IMPORT_GEOJSON") from exc
    if (
        not isinstance(payload, dict)
        or payload.get("type") != "FeatureCollection"
        or not isinstance(payload.get("features"), list)
    ):
        raise PlatformValidationError(
            "GeoJSON FeatureCollection required", code="IMPORT_GEOJSON"
        )
    rows: list[dict[str, Any]] = []
    if len(payload["features"]) > 50_000:
        raise PlatformValidationError("too many import rows", code="IMPORT_ROW_LIMIT")
    for feature in payload["features"]:
        if not isinstance(feature, dict):
            raise PlatformValidationError(
                "GeoJSON feature object required", code="IMPORT_GEOJSON"
            )
        attrs = feature.get("properties")
        if attrs is not None and not isinstance(attrs, dict):
            raise PlatformValidationError(
                "GeoJSON feature properties must be an object", code="IMPORT_GEOJSON"
            )
        properties = dict(attrs or {})
        geometry = feature.get("geometry")
        properties["_geometry"] = geometry
        if isinstance(geometry, dict) and geometry.get("type") == "Point":
            coords = geometry.get("coordinates")
            if isinstance(coords, list) and len(coords) >= 2:
                properties["_x"] = coords[0]
                properties["_y"] = coords[1]
        rows.append(properties)
    return ParsedImport(rows, encoding)


def _parse_dxf(data: bytes) -> ParsedImport:
    decoded, encoding = _decode_text(data)
    try:
        doc = ezdxf.read(io.StringIO(decoded))
    except Exception as exc:
        raise PlatformValidationError("invalid DXF", code="IMPORT_DXF") from exc
    rows: list[dict[str, Any]] = []
    for entity in doc.modelspace():
        kind = entity.dxftype()
        if kind == "TEXT":
            point = entity.dxf.insert
            rows.append(
                {
                    "raw_number": entity.dxf.text,
                    "_x": float(point.x),
                    "_y": float(point.y),
                    "_entity": kind,
                }
            )
        elif kind == "MTEXT":
            point = entity.dxf.insert
            rows.append(
                {
                    "raw_number": entity.plain_text(),
                    "_x": float(point.x),
                    "_y": float(point.y),
                    "_entity": kind,
                }
            )
        elif kind == "INSERT":
            attrs = {attr.dxf.tag: attr.dxf.text for attr in entity.attribs}
            point = entity.dxf.insert
            attrs.update({"_x": float(point.x), "_y": float(point.y), "_entity": kind})
            rows.append(attrs)
    return ParsedImport(rows, encoding)


def _parse_shapefile_zip(data: bytes) -> ParsedImport:
    try:
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            entries = archive.infolist()
            names = [info.filename.replace("\\", "/") for info in entries]
            if (
                len(entries) > 1024
                or sum(info.file_size for info in entries) > 64 * 1024 * 1024
                or len({n.lower() for n in names}) != len(names)
                or any(
                    n.startswith("/") or ":" in n or ".." in n.split("/") for n in names
                )
                or any(
                    i.flag_bits & 1 or (i.external_attr >> 16) & 0o170000 == 0o120000
                    for i in entries
                )
            ):
                raise PlatformValidationError(
                    "unsafe shapefile archive", code="IMPORT_ARCHIVE"
                )
            parts = {
                PurePosixPath(name): info
                for name, info in zip(names, entries, strict=True)
                if not info.is_dir()
                and not name.startswith("__MACOSX/")
                and not PurePosixPath(name).name.startswith("._")
            }
            layers = [p for p in parts if p.suffix.lower() == ".shp"]
            if len(layers) != 1:
                raise ValueError("one layer required")
            members = {
                p.suffix.lower(): info
                for p, info in parts.items()
                if p.with_suffix("") == layers[0].with_suffix("")
            }
            if ".dbf" not in members:
                raise ValueError("DBF missing")
            encoding = None
            if ".cpg" in members:
                label = (
                    archive.read(members[".cpg"])
                    .decode("utf-8-sig")
                    .lower()
                    .strip()
                    .replace("_", "-")
                )
                encoding = {
                    "utf-8": "utf-8",
                    "utf-8-sig": "utf-8",
                    "utf8": "utf-8",
                    "65001": "utf-8",
                    "1258": "windows-1258",
                    "cp1258": "windows-1258",
                    "windows-1258": "windows-1258",
                    "1252": "cp1252",
                    "windows-1252": "cp1252",
                    "cp1252": "cp1252",
                    "latin1": "latin-1",
                    "latin-1": "latin-1",
                    "iso-8859-1": "latin-1",
                }.get(label)
                if not encoding:
                    raise UnicodeError("unsupported CPG")
            shp = archive.read(members[".shp"])
            dbf = archive.read(members[".dbf"])
            shx = archive.read(members[".shx"]) if ".shx" in members else None
            count = int.from_bytes(dbf[4:8], "little")
            if len(shp) < 100 or int.from_bytes(shp[24:28], "big") * 2 != len(shp):
                raise ValueError("invalid SHP length")
            if shx is not None and (
                len(shx) != 100 + 8 * count or shx[32:36] != shp[32:36]
            ):
                raise ValueError("invalid SHX")
            rows, numbers = [], []
            with shapefile.Reader(
                shp=io.BytesIO(shp),
                shx=io.BytesIO(shx) if shx is not None else None,
                dbf=io.BytesIO(dbf),
                encoding=encoding or "utf-8",
            ) as reader:
                fields = [field[0] for field in reader.fields[1:]]
                # A deleted DBF record still occupies its original SHP position.
                offset = 100
                for i, (shape, record) in enumerate(
                    zip(
                        reader.iterShapes(),
                        reader.iterRecords(deleted_as_None=True),
                        strict=True,
                    )
                ):
                    header = shp[offset : offset + 8]
                    if len(header) != 8:
                        raise ValueError("truncated geometry")
                    if shx is not None:
                        index = shx[100 + 8 * i : 108 + 8 * i]
                        if (
                            int.from_bytes(index[:4], "big") * 2 != offset
                            or index[4:] != header[4:]
                        ):
                            raise ValueError("mismatched SHX entry")
                    offset += 8 + 2 * int.from_bytes(header[4:], "big")
                    if record is None:
                        continue
                    if len(rows) == 50_000:
                        raise PlatformValidationError(
                            "too many import rows", code="IMPORT_ROW_LIMIT"
                        )
                    row = dict(zip(fields, record, strict=True))
                    if shape.shapeType in {1, 11, 21}:
                        row["_x"], row["_y"] = shape.points[0][:2]
                    row["_shape_type"] = int(shape.shapeType)
                    rows.append(row)
                    numbers.append(i + 2)
                if offset != len(shp):
                    raise ValueError("unmatched geometry")
            return ParsedImport(rows, encoding, numbers)
    except UnicodeError as exc:
        raise PlatformValidationError(
            "unsupported Shapefile encoding", code="IMPORT_ENCODING"
        ) from exc
    except (
        zipfile.BadZipFile,
        shapefile.ShapefileException,
        struct.error,
        EOFError,
        ValueError,
        IndexError,
        OSError,
    ) as exc:
        raise PlatformValidationError(
            "Invalid or mismatched Shapefile components", code="IMPORT_SHP"
        ) from exc


def parse_import(source_format: str, data: bytes) -> ParsedImport:
    if source_format not in _ALLOWED_FORMATS:
        raise PlatformValidationError("unsupported import format", code="IMPORT_FORMAT")
    parser = {
        "csv": _parse_csv,
        "xlsx": _parse_xlsx,
        "geojson": _parse_geojson,
        "dxf": _parse_dxf,
        "shapefile_zip": _parse_shapefile_zip,
    }[source_format]
    return parser(data)


def _parse_uuid(value: Any) -> UUID | None:
    if value is None or str(value).strip() == "":
        return None
    try:
        return UUID(str(value).strip())
    except ValueError:
        return None


def _parse_date(value: Any) -> date | None:
    if value is None or str(value).strip() == "":
        return None
    raw = str(value).strip()
    for fmt in ("%Y-%m-%d", "%d/%m/%Y", "%d-%m-%Y"):
        try:
            return datetime.strptime(raw, fmt).date()
        except ValueError:
            continue
    return None


class HouseNumberingImporter:
    def __init__(self, session: Session, context: AuthorizationContext) -> None:
        self.session = session
        self.context = context
        assert context.organization_id is not None and context.project_id is not None
        assert context.actor.actor_id is not None
        self.org = context.organization_id
        self.project = context.project_id
        self.actor = context.actor.actor_id

    def _prepare(self) -> None:
        from modules.house_numbering.persistence import HouseNumberingRepository

        HouseNumberingRepository(self.session, self.context).prepare("edit")

    def stage(
        self,
        *,
        filename: str,
        source_format: str,
        origin: str,
        data: bytes,
        mapping: dict[str, str],
        source_crs: int | None,
        default_source_reference: str,
        default_confidence: str = "observed",
    ) -> dict[str, Any]:
        self._prepare()
        if origin not in _ALLOWED_ORIGINS:
            raise PlatformValidationError(
                "invalid evidence origin", code="IMPORT_ORIGIN"
            )
        if default_confidence not in _ALLOWED_CONFIDENCE:
            raise PlatformValidationError(
                "invalid evidence confidence", code="IMPORT_CONFIDENCE"
            )
        if source_format in {"geojson", "dxf", "shapefile_zip"}:
            if source_crs is None:
                raise PlatformValidationError(
                    "spatial import requires an explicit source CRS",
                    code="IMPORT_CRS_REQUIRED",
                )
            known_crs = self.session.execute(
                text("SELECT 1 FROM spatial_ref_sys WHERE srid=:srid"),
                {"srid": source_crs},
            ).first()
            if known_crs is None:
                raise PlatformValidationError(
                    "spatial import CRS is unknown", code="IMPORT_CRS_UNKNOWN"
                )
        fingerprint_payload = json.dumps(
            {
                "source_format": source_format,
                "origin": origin,
                "mapping": mapping,
                "source_crs": source_crs,
            },
            sort_keys=True,
            separators=(",", ":"),
        ).encode()
        fingerprint = sha256(data + b"\0" + fingerprint_payload).hexdigest()
        existing = (
            self.session.execute(
                text("""
                SELECT * FROM house_numbering.import_batches
                WHERE organization_id=:org AND project_id=:project AND source_fingerprint=:fp
            """),
                {"org": self.org, "project": self.project, "fp": fingerprint},
            )
            .mappings()
            .first()
        )
        if existing is not None:
            return {"batch": dict(existing), "replayed": True, "rejections": []}

        parsed = parse_import(source_format, data)
        artifact = put_module_artifact(
            self.context,
            namespace="house-numbering-imports",
            filename=filename,
            content_type="application/octet-stream",
            data=data,
        )
        accepted = 0
        rejected = 0
        rejections: list[dict[str, Any]] = []
        now = datetime.now(UTC)
        batch_id = uuid4()
        for index, source_row in enumerate(parsed.rows, start=2):

            def value(name: str, row: dict[str, Any] = source_row) -> Any:
                column = mapping.get(name)
                if column is None:
                    return None
                return row.get(column)

            building_id = _parse_uuid(value("building_id"))
            route_id = _parse_uuid(value("route_id"))
            raw_number_val = value("raw_number")
            if raw_number_val is None:
                raw_number_val = value("old_number") or value("new_number")
            raw_number = (
                str(raw_number_val).strip() if raw_number_val is not None else None
            )
            source_reference_val = value("source_reference")
            source_reference = (
                str(source_reference_val).strip()
                if source_reference_val is not None
                and str(source_reference_val).strip()
                else default_source_reference.strip()
            )
            confidence_val = value("confidence")
            confidence = (
                str(confidence_val).strip().lower()
                if confidence_val is not None and str(confidence_val).strip()
                else default_confidence
            )
            evidence_date = _parse_date(value("evidence_date"))
            reasons: list[str] = []
            if not source_reference:
                reasons.append("missing_source_reference")
            if confidence not in _ALLOWED_CONFIDENCE:
                reasons.append("invalid_confidence")
            if raw_number is None or not raw_number:
                reasons.append("missing_number")
            if value("building_id") not in (None, "") and building_id is None:
                reasons.append("invalid_building_id")
            if value("route_id") not in (None, "") and route_id is None:
                reasons.append("invalid_route_id")
            if reasons:
                rejected += 1
                rejections.append({"row": parsed.row_numbers[index - 2] if parsed.row_numbers is not None else index, "reasons": reasons})
                continue
            self.session.execute(
                text("""
                    INSERT INTO house_numbering.evidence (
                        id,organization_id,project_id,building_id,route_id,origin,raw_number,
                        source_reference,evidence_date,confidence,private_ref,
                        created_by_actor_id,created_at
                    ) VALUES (
                        :id,:org,:project,:building,:route,:origin,:raw_number,
                        :source_reference,:evidence_date,:confidence,NULL,:actor,:now
                    )
                """),
                {
                    "id": uuid4(),
                    "org": self.org,
                    "project": self.project,
                    "building": building_id,
                    "route": route_id,
                    "origin": origin,
                    "raw_number": raw_number,
                    "source_reference": source_reference,
                    "evidence_date": evidence_date,
                    "confidence": confidence,
                    "actor": self.actor,
                    "now": now,
                },
            )
            accepted += 1
        validate_import_counts(len(parsed.rows), accepted, rejected)
        row = (
            self.session.execute(
                text("""
                INSERT INTO house_numbering.import_batches (
                    id,organization_id,project_id,source_fingerprint,source_name,source_crs,
                    mapping,read_count,accepted_count,rejected_count,original_artifact_id,
                    status,created_by_actor_id,created_at,committed_at
                ) VALUES (
                    :id,:org,:project,:fp,:name,:crs,CAST(:mapping AS jsonb),:read,:accepted,
                    :rejected,:artifact,'committed',:actor,:now,:now
                ) RETURNING *
            """),
                {
                    "id": batch_id,
                    "org": self.org,
                    "project": self.project,
                    "fp": fingerprint,
                    "name": filename,
                    "crs": source_crs,
                    "mapping": json.dumps(
                        {
                            **mapping,
                            "source_format": source_format,
                            "origin": origin,
                            "encoding": parsed.encoding,
                        }
                    ),
                    "read": len(parsed.rows),
                    "accepted": accepted,
                    "rejected": rejected,
                    "artifact": artifact.id,
                    "actor": self.actor,
                    "now": now,
                },
            )
            .mappings()
            .one()
        )
        self.session.commit()
        return {"batch": dict(row), "replayed": False, "rejections": rejections}

    def list_batches(self) -> list[dict[str, Any]]:
        self._prepare()
        rows = (
            self.session.execute(
                text("""
                SELECT * FROM house_numbering.import_batches
                WHERE organization_id=:org AND project_id=:project
                ORDER BY created_at DESC,id DESC
            """),
                {"org": self.org, "project": self.project},
            )
            .mappings()
            .all()
        )
        return [dict(row) for row in rows]
