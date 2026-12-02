-- revision: 0009_editing_changesets
-- down_revision: 0008_import_export
-- Draft converted from versions/0009_editing_changesets.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
CREATE SCHEMA editing;

GRANT USAGE ON SCHEMA editing TO openvietgis_runtime;

CREATE OR REPLACE FUNCTION editing.reject_mutation() RETURNS trigger
        LANGUAGE plpgsql AS $$
        BEGIN
            RAISE EXCEPTION 'editing audit rows are append-only';
        END;
        $$;

CREATE TABLE editing.changesets (
            id uuid PRIMARY KEY,
            organization_id uuid NOT NULL,
            project_id uuid NOT NULL,
            source_id uuid NOT NULL,
            actor_type varchar(32) NOT NULL,
            actor_id uuid NOT NULL,
            actor_display_snapshot varchar(200) NOT NULL,
            operation_id varchar(128) NOT NULL,
            base_content_revision varchar(64) NOT NULL,
            resulting_content_revision varchar(64) NOT NULL,
            base_catalog_revision bigint NOT NULL,
            resulting_catalog_revision bigint NOT NULL,
            summary varchar(500) NOT NULL,
            status varchar(32) NOT NULL,
            operation_count integer NOT NULL,
            audit_event_id uuid NOT NULL,
            reverted_from_changeset_id uuid NULL,
            created_at timestamptz NOT NULL,
            CONSTRAINT uq_editing_changesets_scope UNIQUE (organization_id, project_id, id),
            CONSTRAINT uq_editing_changesets_op UNIQUE (
                organization_id, project_id, source_id, operation_id
            ),
            CONSTRAINT ck_editing_changeset_status CHECK (status IN ('committed', 'reverted')),
            CONSTRAINT ck_editing_changeset_revs CHECK (
                base_content_revision ~ '^[a-f0-9]{64}$'
                AND resulting_content_revision ~ '^[a-f0-9]{64}$'
                AND base_catalog_revision >= 1
                AND resulting_catalog_revision = base_catalog_revision + 1
            ),
            CONSTRAINT ck_editing_changeset_count CHECK (operation_count >= 1),
            CONSTRAINT fk_editing_changesets_source
                FOREIGN KEY (organization_id, project_id, source_id)
                REFERENCES spatial.data_sources(organization_id, project_id, id)
                ON DELETE RESTRICT,
            CONSTRAINT fk_editing_changesets_audit
                FOREIGN KEY (organization_id, audit_event_id)
                REFERENCES audit.audit_events(organization_id, id)
                ON DELETE RESTRICT
        );

CREATE TABLE editing.changeset_operations (
            id uuid PRIMARY KEY,
            organization_id uuid NOT NULL,
            project_id uuid NOT NULL,
            changeset_id uuid NOT NULL,
            ordinal integer NOT NULL,
            op_type varchar(16) NOT NULL,
            feature_id varchar(128) NOT NULL,
            before_geometry_wkb bytea NULL,
            after_geometry_wkb bytea NULL,
            before_properties jsonb NULL,
            after_properties jsonb NULL,
            created_at timestamptz NOT NULL,
            CONSTRAINT uq_editing_op_ord UNIQUE (changeset_id, ordinal),
            CONSTRAINT ck_editing_op_type CHECK (op_type IN ('create', 'update', 'delete')),
            CONSTRAINT ck_editing_op_ord CHECK (ordinal >= 0),
            CONSTRAINT fk_editing_ops_changeset
                FOREIGN KEY (organization_id, project_id, changeset_id)
                REFERENCES editing.changesets(organization_id, project_id, id)
                ON DELETE RESTRICT
        );

ALTER TABLE editing.changesets ENABLE ROW LEVEL SECURITY;

ALTER TABLE editing.changesets FORCE ROW LEVEL SECURITY;

CREATE POLICY editing_changesets_project_scope ON editing.changesets
            FOR ALL TO openvietgis_runtime
            USING (
                organization_id = NULLIF(
                    current_setting('openvietgis.organization_id', true), ''
                )::uuid
                AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            )
            WITH CHECK (
                organization_id = NULLIF(
                    current_setting('openvietgis.organization_id', true), ''
                )::uuid
                AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            );

CREATE TRIGGER trg_editing_changesets_immutable
            BEFORE UPDATE OR DELETE ON editing.changesets
            FOR EACH ROW EXECUTE FUNCTION editing.reject_mutation();

GRANT SELECT, INSERT ON editing.changesets TO openvietgis_runtime;

ALTER TABLE editing.changeset_operations ENABLE ROW LEVEL SECURITY;

ALTER TABLE editing.changeset_operations FORCE ROW LEVEL SECURITY;

CREATE POLICY editing_changeset_operations_project_scope ON editing.changeset_operations
            FOR ALL TO openvietgis_runtime
            USING (
                organization_id = NULLIF(
                    current_setting('openvietgis.organization_id', true), ''
                )::uuid
                AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            )
            WITH CHECK (
                organization_id = NULLIF(
                    current_setting('openvietgis.organization_id', true), ''
                )::uuid
                AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            );

CREATE TRIGGER trg_editing_changeset_operations_immutable
            BEFORE UPDATE OR DELETE ON editing.changeset_operations
            FOR EACH ROW EXECUTE FUNCTION editing.reject_mutation();

GRANT SELECT, INSERT ON editing.changeset_operations TO openvietgis_runtime;

GRANT DELETE ON spatial.reference_features TO openvietgis_runtime;

ALTER TABLE spatial.catalog_changes DROP CONSTRAINT ck_change_resource;

ALTER TABLE spatial.catalog_changes ADD CONSTRAINT ck_change_resource CHECK (COALESCE(
            (resource_type='data_source' AND source_id=resource_id AND layer_id IS NULL
                AND operation IN (
                    'register_source','import_source','edit_features','update_source',
                    'correct_source_crs','retire_source','refresh_reference_fixture'
                )
            ) OR (
                resource_type='layer' AND layer_id=resource_id AND source_id IS NULL
                AND operation IN ('create_layer','rename_layer','retire_layer')
            ), false
        ));
