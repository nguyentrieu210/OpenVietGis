"""Compare Rust -> Web GeoTIFF output to an independent GDAL warp oracle."""
import sys
from pathlib import Path

import numpy as np
import rasterio
from rasterio.transform import from_origin
from rasterio.warp import Resampling, reproject


def verify(directory):
    nodata = -1e100
    src = np.array([[1., 2.], [nodata, 4.]], dtype=np.float64)
    expected = np.full((2, 3), nodata, dtype=np.float64)
    reproject(src, expected, src_transform=from_origin(100,240,10,10),
              src_crs="EPSG:3857", src_nodata=nodata,
              dst_transform=from_origin(90,240,10,10), dst_crs="EPSG:3857",
              dst_nodata=nodata, resampling=Resampling.nearest)
    with rasterio.open(directory/"warp.tif") as ds:
        assert ds.crs.to_epsg()==3857
        assert (ds.width,ds.height,ds.count)==(3,2,1)
        assert ds.dtypes==("float64",)
        assert ds.nodata==nodata
        assert tuple(ds.bounds)==(90,220,120,240)
        assert ds.transform==from_origin(90,240,10,10)
        np.testing.assert_array_equal(ds.read(1),expected)
        np.testing.assert_array_equal(ds.read_masks(1),np.where(expected==nodata,0,255))
    print("SPEC075_RUST_WEB_GDAL_WARP_ORACLE_PASS")
if __name__=="__main__":
    verify(Path(sys.argv[1]))
