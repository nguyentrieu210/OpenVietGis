import {it,expect} from "vitest";
import {filterCrs} from "@openvietgis/ui-react/gis/model";
import {DISPLAY_CRS,displayInEpsg} from "../crs-display";
it("shared CRS search keeps Vietnamese diacritic and EPSG matching",()=>{
 const catalog=DISPLAY_CRS.map(c=>({...c,description:"EPSG:"+(c.epsg??"")}));
 expect(filterCrs(catalog,"binh phuoc").some(c=>c.id==="VN2000-TM3-106.25")).toBe(true);
 expect(filterCrs(catalog,"EPSG:9212").some(c=>c.epsg===9212)).toBe(true);
 expect(filterCrs(catalog,"not-a-real-crs")).toHaveLength(0);
});it("SPEC 101 measure shows a point in the layer CRS within the 5 cm display tolerance",()=>{
 // PostGIS/PROJ EPSG:6960 reference points (crates/ovg-spatial/tests/fixtures/vn2000_postgis_differential.json).
 const [x,y]=displayInEpsg(105.851882673,21.029014035,5897)!;
 expect(Math.hypot(x-588350.7579250344,y-2326400.9359893156)).toBeLessThan(0.05);
 const [u,v]=displayInEpsg(103.501892881,21.499042874,3405)!;
 expect(Math.hypot(u-344618.7896252613,v-2378231.1999719082)).toBeLessThan(0.05);
 const [lon,lat]=displayInEpsg(105.851882673,21.029014035,4756)!;
 expect(Math.max(Math.abs(lon-105.85000000760397),Math.abs(lat-21.02999999584738))).toBeLessThan(5e-7);
 expect(displayInEpsg(105.85,21.03,4326)).toEqual([105.85,21.03]);
 expect(displayInEpsg(105.85,21.03,2154)).toBeUndefined();
});
