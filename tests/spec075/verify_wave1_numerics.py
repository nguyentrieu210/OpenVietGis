"""Independent NumPy/PROJ checks of actual Rust candidate outputs, no live data."""
import itertools
import json
import sys

import numpy as np
from pyproj import Transformer


def verify(path):
    with open(path, encoding="utf-8") as source:
        data = json.load(source)
    s=data["PLG-005"]["input"]; r=data["PLG-005"]["output"]
    xy=np.array([[p["x"],p["y"]] for p in s["samples"]]); v=np.array([p["value"] for p in s["samples"]])
    n=len(v); w=(np.linalg.norm(xy[:,None]-xy[None,:],axis=2)<=s["distance_band"]).astype(float); np.fill_diagonal(w,0)
    z=v-v.mean()
    stat=lambda x: n/w.sum()*(x@w@x)/(x@x)
    np.testing.assert_allclose(r["moran_i"],stat(z),rtol=0,atol=1e-12)
    np.testing.assert_allclose(r["density_per_map_km2"],n*1e6/s["area_m2"])
    # Independently enumerate the finite label population for this four-point case.
    exact=sum(abs(stat(np.array(p))+1/(n-1))>=abs(stat(z)+1/(n-1))-1e-12 for p in itertools.permutations(z))/24
    m=r["permutation_test"]
    assert m["seed"]==s["seed"] and m["permutations"]==s["permutations"]
    np.testing.assert_allclose(m["pseudo_p_value"],(m["extreme_count"]+1)/(m["permutations"]+1))
    assert abs(m["pseudo_p_value"]-exact)<0.18, (m,exact)
    print("MORAN_REFERENCE_PASS",r["moran_i"],"permutation_p",m["pseudo_p_value"],"exact",exact)
    s=data["PLG-006"]["input"]; r=data["PLG-006"]["output"]
    xy=np.array([[p["x"],p["y"]] for p in s["samples"]]); z=np.array([p["value"] for p in s["samples"]])
    model=r["model"]; a,si,nu=model["range"],model["partial_sill"],model["nugget"]
    cov=lambda u,v:si*np.exp(-np.linalg.norm(u[:,None]-v[None,:],axis=2)/a)
    n=len(z); c=cov(xy,xy)+np.eye(n)*nu
    system=np.block([[c,np.ones((n,1))],[np.ones((1,n)),np.zeros((1,1))]])
    grid=r["grid"]; xmin,_ymin,_xmax,ymax=grid["bounds"]; dx,dy=grid["pixel_size"]
    target=np.array([[xmin+(col+.5)*dx,ymax-(row+.5)*dy] for row in range(grid["height"]) for col in range(grid["width"])])
    rhs=np.vstack([cov(xy,target),np.ones((1,len(target)))])
    sol=np.linalg.solve(system,rhs)
    np.testing.assert_allclose(grid["values"],z@sol[:-1],rtol=1e-9,atol=1e-9)
    np.testing.assert_allclose(grid["model_variance"],si-np.sum(sol[:-1]*rhs[:-1],axis=0)-sol[-1],rtol=1e-9,atol=1e-9)
    print("KRIGING_DIRECT_SOLVE_PASS",len(target),"cells")
    s=data["PLG-007"]["input"];r=data["PLG-007"]["output"]
    t=Transformer.from_crs(s["source_crs"],s["target_crs"],always_xy=True)
    expected=[t.transform(p["x"],p["y"]) for p in s["points"]]
    np.testing.assert_allclose([[p["x"],p["y"]] for p in r["points"]],expected,rtol=0,atol=1e-6)
    print("PROJ_CONTROL_POINT_PASS",len(expected))
if __name__=="__main__":
    verify(sys.argv[1])
