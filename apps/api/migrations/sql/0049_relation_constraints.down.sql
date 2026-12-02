-- revision: 0049_relation_constraints
-- Draft converted from versions/0049_relation_constraints.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DO $$ BEGIN
          IF EXISTS (SELECT 1 FROM editing.relations) THEN
            RAISE EXCEPTION 'Remove relation constraints explicitly before downgrade';
          END IF;
        END $$;

DROP TRIGGER relation_field_type_guard ON spatial.source_fields;

DROP TRIGGER relation_source_state_guard ON spatial.data_sources;

DROP FUNCTION editing.guard_relation_metadata();

DROP TRIGGER relation_feature_update ON spatial.reference_features;

DROP TRIGGER relation_feature_insert_delete ON spatial.reference_features;

DROP TRIGGER relation_write_lock ON spatial.reference_features;

DROP FUNCTION editing.check_relation_write();

DROP FUNCTION editing.lock_relation_write();

DROP FUNCTION editing.assert_relation_key(editing.relations,text);

DROP TRIGGER relation_definition_guard ON editing.relations;

DROP FUNCTION editing.guard_relation_definition();

DROP TABLE editing.relations;

DROP FUNCTION editing.relation_key(jsonb,text);
