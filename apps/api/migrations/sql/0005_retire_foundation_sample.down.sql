-- revision: 0005_retire_foundation_sample
-- Converted from versions/0005_retire_foundation_sample.py downgrade(). UNVERIFIED.
-- Reconstructs the empty disposable structure; sample data is not recoverable.
CREATE TABLE foundation.sample_records (
  id UUID NOT NULL,
  label VARCHAR(120) NOT NULL,
  created_at TIMESTAMP WITH TIME ZONE NOT NULL,
  updated_at TIMESTAMP WITH TIME ZONE NOT NULL,
  PRIMARY KEY (id)
);
GRANT SELECT, INSERT, UPDATE ON foundation.sample_records TO openvietgis_runtime;
