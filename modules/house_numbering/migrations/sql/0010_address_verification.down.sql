-- revision: hn_0010_address_verification
-- Draft converted from versions/0010_address_verification.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP TABLE house_numbering.geometry_address_reviews; ALTER TABLE house_numbering.geometry_reviews DROP CONSTRAINT uq_hn_geometry_review_scope;
