-- revision: 0032_feature_edit_leases
-- Draft converted from versions/0032_feature_edit_leases.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP TABLE collaboration.feature_edit_leases;

DROP FUNCTION collaboration.publish_lease_change();
