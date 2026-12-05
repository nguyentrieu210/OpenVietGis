-- revision: 0074_project_data_rules
-- down_revision: 0071_region_history_fork_lineage
-- SPEC 092: one versioned data-rules document per project (domains, subtypes, attribute and
-- topology rules). The Rust commit path validates and enforces it; this table only stores it.
-- 0074 is reserved for this change; whichever of 0072 (#191) / 0073 (#188) merges first, this
-- revision's parent must be re-pointed to the head it lands on.
CREATE TABLE editing.project_rules (
        organization_id uuid NOT NULL,
        project_id uuid NOT NULL,
        revision integer NOT NULL,
        document jsonb NOT NULL,
        updated_by uuid NOT NULL,
        updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
        PRIMARY KEY (organization_id, project_id),
        CHECK (revision >= 1),
        CHECK (jsonb_typeof(document) = 'object'),
        CHECK (octet_length(document::text) <= 1048576)
      );

ALTER TABLE editing.project_rules ENABLE ROW LEVEL SECURITY;

ALTER TABLE editing.project_rules FORCE ROW LEVEL SECURITY;

CREATE POLICY project_rules_project_scope ON editing.project_rules FOR ALL TO openvietgis_runtime
        USING (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
          AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid)
        WITH CHECK
            (organization_id=NULLIF(current_setting('openvietgis.organization_id',true),'')::uuid
          AND project_id=NULLIF(current_setting('openvietgis.project_id',true),'')::uuid);

GRANT SELECT,INSERT,UPDATE ON editing.project_rules TO openvietgis_runtime;
