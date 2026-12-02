-- revision: hn_0011_survey_signoffs
-- Draft converted from versions/0011_survey_signoffs.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP TRIGGER trg_hn_guard_signed_survey_point_delete ON spatial.reference_features;
      DROP TRIGGER trg_hn_guard_signed_survey_point_insert ON spatial.reference_features;
      DROP TRIGGER trg_hn_guard_signed_survey_point ON spatial.reference_features;
      DROP FUNCTION house_numbering.guard_signed_survey_point();
      DROP TABLE house_numbering.survey_signoffs;
