//! Bounded terrain algorithms on metric north-up grids, shared by photogrammetry and the
//! native raster worker. No I/O, CRS or GDAL: callers own georeferencing and validation.
pub mod drainage;
pub mod hydrology;
pub mod terrain_derivatives;
pub mod volume;

/// North-up grid: top-left corner, square cell size in metres, and size in cells.
#[derive(Debug, Clone, Copy)]
pub struct Grid {
    pub origin_x: f64,
    pub origin_y: f64,
    pub gsd: f64,
    pub width: u32,
    pub height: u32,
}
