//! Independent qualification workspace under the canonical native provider.
//! No product route, plugin installation, or renderer capability is enabled.
pub use ovg_native_providers::Result;

#[cfg(feature = "columnar-analytics")]
pub mod columnar;
#[cfg(feature = "mlt-candidate")]
pub mod mlt;
#[cfg(feature = "gpu-candidate")]
pub mod gpu;
#[cfg(feature = "sandbox-candidate")]
pub mod sandbox;
#[cfg(feature = "cubecl-candidate")]
pub mod raster_compute;
