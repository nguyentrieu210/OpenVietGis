-- revision: hn_0004_survey_gps_delegation
-- Draft converted from versions/0004_survey_gps_delegation.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
ALTER TABLE house_numbering.surveys
        DROP CONSTRAINT IF EXISTS ck_hn_survey_payload_fingerprint,
        DROP CONSTRAINT IF EXISTS ck_hn_survey_gps_deviation,
        DROP CONSTRAINT IF EXISTS ck_hn_survey_gps_accuracy,
        DROP COLUMN payload_fingerprint,
        DROP COLUMN warnings,
        DROP COLUMN gps_deviation_m,
        DROP COLUMN gps_accuracy_m;
