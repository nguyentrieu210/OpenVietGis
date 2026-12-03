//! Optional local native adapters. No network, arbitrary SQL or renderer paths.
#[cfg(feature = "analytics-contract")]
pub mod analytics;
#[cfg(feature = "ogr")]
pub mod ogr;
pub type Result<T> = std::result::Result<T, &'static str>;

#[cfg(feature = "remote-range")]
pub mod http_range;

pub mod remote_tiff;

#[cfg(feature = "copc")]
pub mod remote_copc;
