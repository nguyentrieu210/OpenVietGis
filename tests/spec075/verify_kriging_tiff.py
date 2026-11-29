"""Independent GDAL/Rasterio oracle for the Web synthetic TIFF fixtures."""
import sys
from pathlib import Path

import numpy as np
import rasterio


def verify(directory: Path):
    for band, expected in [
        ("prediction", [-1.25, 2.5, 3.125, 4.5, 5.625, 6.75]),
        ("variance", [0, 0.01, 0.2, 0.3, 0.4, 0.5]),
    ]:
        with rasterio.open(directory / (band + ".tif")) as ds:
            assert ds.crs.to_epsg() == 3857
            assert (ds.width, ds.height, ds.count) == (3, 2, 1)
            assert ds.dtypes == ("float64",)
            assert tuple(ds.bounds) == (100, 200, 130, 240)
            np.testing.assert_array_equal(ds.read(1).ravel(), expected)
            assert tuple(ds.transform)[:6] == (10, 0, 100, 0, -20, 240)
            print("GDAL_RASTERIO_ORACLE_PASS", band)

if __name__ == "__main__":
    verify(Path(sys.argv[1]))
