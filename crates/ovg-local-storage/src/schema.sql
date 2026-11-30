CREATE TABLE gpkg_extensions(table_name TEXT,column_name TEXT,extension_name TEXT NOT NULL,definition TEXT NOT NULL,scope TEXT NOT NULL,UNIQUE(table_name,column_name,extension_name));
CREATE TABLE features(fid INTEGER PRIMARY KEY AUTOINCREMENT,stable_id TEXT NOT NULL UNIQUE,revision INTEGER NOT NULL CHECK(revision>0),geom GEOMETRY NOT NULL,attributes TEXT NOT NULL CHECK(json_valid(attributes)));
INSERT INTO gpkg_contents(table_name,data_type,identifier,srs_id) VALUES('features','features','OpenVietGIS local features',4326);
INSERT INTO gpkg_geometry_columns VALUES('features','geom','GEOMETRY',4326,0,0);
CREATE VIRTUAL TABLE rtree_features_geom USING rtree(id,minx,maxx,miny,maxy);
INSERT INTO gpkg_extensions VALUES('features','geom','gpkg_rtree_index','http://www.geopackage.org/spec/#extension_rtree','write-only');
CREATE TRIGGER rtree_features_geom_insert AFTER INSERT ON features BEGIN
  INSERT OR REPLACE INTO rtree_features_geom VALUES(new.fid,ST_MinX(new.geom),ST_MaxX(new.geom),ST_MinY(new.geom),ST_MaxY(new.geom));
END;
CREATE TRIGGER rtree_features_geom_update AFTER UPDATE OF geom,fid ON features BEGIN
  DELETE FROM rtree_features_geom WHERE id=old.fid;
  INSERT OR REPLACE INTO rtree_features_geom VALUES(new.fid,ST_MinX(new.geom),ST_MaxX(new.geom),ST_MinY(new.geom),ST_MaxY(new.geom));
END;
CREATE TRIGGER rtree_features_geom_delete AFTER DELETE ON features BEGIN
  DELETE FROM rtree_features_geom WHERE id=old.fid;
END;
CREATE TABLE ovg_local_metadata(singleton INTEGER PRIMARY KEY CHECK(singleton=1),schema_version INTEGER NOT NULL);
INSERT INTO ovg_local_metadata VALUES(1,1);
CREATE TABLE ovg_feature_revision(stable_id TEXT PRIMARY KEY,revision INTEGER NOT NULL,deleted INTEGER NOT NULL CHECK(deleted IN(0,1)));
CREATE TABLE ovg_journal(operation_id TEXT PRIMARY KEY,stable_id TEXT NOT NULL,payload_hash BLOB NOT NULL CHECK(length(payload_hash)=32),revision INTEGER NOT NULL,payload BLOB NOT NULL);
