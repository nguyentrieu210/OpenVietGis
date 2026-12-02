-- revision: 0033_feature_comments
-- Draft converted from versions/0033_feature_comments.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
-- Never silently turn saved feature comments into regular chat messages.

ALTER TABLE collaboration.messages NO FORCE ROW LEVEL SECURITY;

ALTER TABLE collaboration.tasks NO FORCE ROW LEVEL SECURITY;

DO $$ BEGIN IF EXISTS(SELECT 1 FROM collaboration.messages WHERE source_id IS
    NOT NULL)
      OR EXISTS(SELECT 1 FROM collaboration.tasks WHERE source_id IS NOT NULL) THEN
      RAISE EXCEPTION 'Feature-linked collaboration data exists; explicit migration required';
      END IF; END $$;

ALTER TABLE collaboration.messages FORCE ROW LEVEL SECURITY;

ALTER TABLE collaboration.tasks FORCE ROW LEVEL SECURITY;

DROP TABLE collaboration.comment_mentions;

DROP FUNCTION collaboration.publish_mention_read();

ALTER TABLE collaboration.tasks DROP COLUMN source_id, DROP COLUMN feature_id;

ALTER TABLE collaboration.messages DROP COLUMN source_id, DROP COLUMN feature_id, DROP COLUMN longitude, DROP COLUMN latitude, DROP COLUMN mentions;
