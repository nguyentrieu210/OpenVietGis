use super::InputError;

const BYTES: usize = 50 * 1024 * 1024;
const ENTRIES: usize = 64;
pub(crate) use ovg_formats::shp::{Groups, Parts};

/// The Web archive profile, also applied to KMZ and GeoParquet conversion.
pub(crate) const PROFILE: ovg_formats::Limits = ovg_formats::Limits {
    archive_entries: ENTRIES,
    archive_bytes: BYTES,
    parquet_bytes: BYTES,
};

impl From<ovg_formats::Error> for InputError {
    fn from(e: ovg_formats::Error) -> Self {
        let error = if e.limit {
            Self::limit(e.code, e.message)
        } else {
            Self::invalid(e.code, e.message)
        };
        Self {
            record: e.record,
            ..error
        }
    }
}

pub(super) fn unpack(data: &[u8]) -> Result<Groups, InputError> {
    unpack_with_limits(data, ENTRIES, BYTES)
}

pub(crate) fn unpack_with_limits(
    data: &[u8],
    max_entries: usize,
    max_bytes: usize,
) -> Result<Groups, InputError> {
    ovg_formats::shp::unpack(data, max_entries, max_bytes).map_err(InputError::from)
}
