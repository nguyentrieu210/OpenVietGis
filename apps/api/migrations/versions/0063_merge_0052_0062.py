"""Join the relation-scope and plugin delegation migration branches."""

revision = "0063_merge_0052_0062"
down_revision = ("0052_relation_write_scope", "0062_etl_job_delegations")
branch_labels = None
depends_on = None


def upgrade() -> None:
    pass


def downgrade() -> None:
    pass
