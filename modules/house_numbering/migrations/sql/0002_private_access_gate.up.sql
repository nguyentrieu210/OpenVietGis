-- revision: hn_0002_private_access_gate
-- down_revision: hn_0001_house_numbering
-- Draft converted from versions/0002_private_access_gate.py upgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP POLICY IF EXISTS hn_restricted_households_project_scope ON house_numbering.restricted_households;
CREATE POLICY hn_restricted_households_project_scope
        ON house_numbering.restricted_households
        FOR ALL TO openvietgis_runtime
        USING (
            organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
            AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            AND current_setting('openvietgis.extension_private_access', true) = 'house_numbering'
        )
        WITH CHECK (
            organization_id = NULLIF(current_setting('openvietgis.organization_id', true), '')::uuid
            AND project_id = NULLIF(current_setting('openvietgis.project_id', true), '')::uuid
            AND current_setting('openvietgis.extension_private_access', true) = 'house_numbering'
        );
