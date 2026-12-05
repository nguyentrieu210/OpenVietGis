-- revision: 0076_ogc_publications
-- down_revision: 0071_region_history_fork_lineage
-- SPEC 090: per-layer OGC publishing switch. A row means the layer is published; default off.
CREATE TABLE spatial.ogc_publications (
            organization_id uuid NOT NULL,
            project_id uuid NOT NULL,
            layer_id uuid NOT NULL,
            published_by_actor_id uuid NOT NULL,
            published_at timestamptz NOT NULL,
            PRIMARY KEY (organization_id, project_id, layer_id),
            FOREIGN KEY (organization_id, project_id, layer_id)
                REFERENCES spatial.layers (organization_id, project_id, id) ON DELETE CASCADE
        );

ALTER TABLE spatial.ogc_publications ENABLE ROW LEVEL SECURITY;

ALTER TABLE spatial.ogc_publications FORCE ROW LEVEL SECURITY;

CREATE POLICY ogc_publications_project_scope ON spatial.ogc_publications
        FOR ALL TO openvietgis_runtime
        USING (
            organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
            AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            AND NOT gis_access.scoped(organization_id, project_id)
        )
        WITH CHECK (
            organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
            AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            AND NOT gis_access.scoped(organization_id, project_id)
        );

GRANT SELECT, INSERT, DELETE ON spatial.ogc_publications TO openvietgis_runtime;
