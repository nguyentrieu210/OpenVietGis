-- revision: 0052_relation_write_scope
-- Draft converted from versions/0052_relation_write_scope.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
-- Restore the exact pre-0052 behavior from migration 0049.

CREATE OR REPLACE FUNCTION editing.lock_relation_write() RETURNS trigger
        LANGUAGE plpgsql SET search_path=pg_catalog AS $$
        DECLARE org uuid; project uuid; source uuid;
        BEGIN
          IF TG_OP='UPDATE' THEN
            IF NEW.attributes IS NOT DISTINCT FROM OLD.attributes THEN RETURN NEW; END IF;
          END IF;
          IF TG_OP='DELETE' THEN
            org:=OLD.organization_id; project:=OLD.project_id; source:=OLD.source_id;
          ELSE
            org:=NEW.organization_id; project:=NEW.project_id; source:=NEW.source_id;
          END IF;
          PERFORM 1 FROM workspace.projects p
            WHERE p.organization_id=org AND p.id=project FOR UPDATE;
          IF NOT FOUND THEN
            RAISE EXCEPTION USING ERRCODE='OV409', MESSAGE='Relation write scope unavailable';
          END IF;
          IF current_user='openvietgis_runtime' AND gis_access.scoped(org,project)
            AND EXISTS (SELECT 1 FROM editing.relations r
               WHERE r.organization_id=org AND r.project_id=project
               AND (r.source_id=source OR r.target_source_id=source))
          THEN
            RAISE EXCEPTION USING ERRCODE='OV409',
              MESSAGE='Relation-bound writes require unrestricted project access';
          END IF;
          IF TG_OP='DELETE' THEN RETURN OLD; END IF;
          RETURN NEW;
        END $$;
