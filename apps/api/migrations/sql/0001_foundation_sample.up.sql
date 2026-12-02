-- revision: 0001_foundation_sample
-- down_revision: none
-- Converted from versions/0001_foundation_sample.py upgrade(). UNVERIFIED.
CREATE SCHEMA IF NOT EXISTS foundation;
CREATE TABLE foundation.sample_records (
  id UUID NOT NULL,
  label VARCHAR(120) NOT NULL,
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  updated_at TIMESTAMP WITH TIME ZONE NOT NULL,
  PRIMARY KEY (id)
);
