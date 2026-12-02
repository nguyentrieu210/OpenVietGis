//! Shared tile geometry owner. MVT and MLT consume the same revision-pinned,
//! clipped, quantized feature records; the render geometry never mutates GIS data.
use geo::{BooleanOps, Coord, Geometry, LineString, MapCoords, MultiLineString, MultiPoint, MultiPolygon, Point, Polygon, Rect};
use ovg_spatial::{parse_xy_wkb, ValidationLimits};
use std::sync::atomic::{AtomicBool, Ordering};

pub const TILE_EXTENT: u32 = 4096;
const EXTENT: i32 = TILE_EXTENT as i32;
const BUFFER: i32 = 64;
const MAX_FEATURES: u32 = 512;
const MAX_TILE: usize = 4 * 1024 * 1024;
const MAX_INPUT: usize = 16 * 1024 * 1024;
type Result<T> = std::result::Result<T, &'static str>;

pub struct TileRecord {
    pub id: uuid::Uuid,
    pub geometry: Geometry<i32>,
}

fn varint(mut n: u64, out: &mut Vec<u8>) {
    while n >= 128 { out.push((n as u8 & 127) | 128); n >>= 7; }
    out.push(n as u8);
}
fn number(field: u64, n: u64, out: &mut Vec<u8>) {
    varint(field << 3, out); varint(n, out);
}
fn bytes(field: u64, b: &[u8], out: &mut Vec<u8>) {
    varint((field << 3) | 2, out); varint(b.len() as u64, out); out.extend_from_slice(b);
}
fn zig(n: i32) -> u64 { ((n << 1) ^ (n >> 31)) as u32 as u64 }
fn command(id: u64, count: usize, out: &mut Vec<u8>) { varint((count as u64) << 3 | id, out); }
fn quant(c: Coord<f64>) -> Coord<i32> {
    Coord {
        x: c.x.round().clamp(-BUFFER as f64, (EXTENT + BUFFER) as f64) as i32,
        y: c.y.round().clamp(-BUFFER as f64, (EXTENT + BUFFER) as f64) as i32,
    }
}
fn delta(p: Coord<i32>, last: &mut Coord<i32>, out: &mut Vec<u8>) {
    varint(zig(p.x-last.x), out); varint(zig(p.y-last.y), out); *last = p;
}
fn area(p: &[Coord<i32>]) -> i64 {
    p.iter().zip(p.iter().cycle().skip(1)).take(p.len())
        .map(|(a,b)| i64::from(a.x)*i64::from(b.y)-i64::from(b.x)*i64::from(a.y)).sum()
}
fn quantized_path(line: &LineString<f64>, ring: Option<bool>) -> Option<LineString<i32>> {
    let mut p: Vec<_> = line.0.iter().copied().map(quant).collect();
    p.dedup();
    if let Some(exterior) = ring {
        if p.first() == p.last() { p.pop(); }
        let a = area(&p);
        if p.len() < 3 || a == 0 { return None; }
        if (a > 0) != exterior { p.reverse(); }
        p.push(p[0]);
    } else if p.len() < 2 { return None; }
    Some(LineString(p))
}
fn lat(y:f64)->f64{(std::f64::consts::PI*(1.-2.*y)).sinh().atan().to_degrees()}
pub fn bounds(z:u8,x:u32,y:u32)->Result<[f64;4]>{
    if z>22||x>=1u32<<z||y>=1u32<<z{return Err("INVALID_TILE")}
    let n=(1u32<<z)as f64;let b=BUFFER as f64/EXTENT as f64;
    Ok([((x as f64-b)/n*360.-180.).max(-180.),lat((y as f64+1.+b)/n),((x as f64+1.+b)/n*360.-180.).min(180.),lat((y as f64-b)/n)])
}

/// Produce the identical integer grid, clipping rectangle and ring orientation
/// for both codecs. Only this boundary converts authoritative f64 geometry.
fn clip_geometry(g: Geometry<f64>, z:u8,x:u32,y:u32)->Result<Option<Geometry<i32>>>{
    let n=(1u32<<z)as f64;
    let g=g.map_coords(|c|{
        let r=c.y.clamp(-85.0511287798066,85.0511287798066).to_radians();
        Coord{x:((c.x+180.)/360.*n-x as f64)*EXTENT as f64,y:((1.-r.tan().asinh()/std::f64::consts::PI)/2.*n-y as f64)*EXTENT as f64}
    });
    let min=-f64::from(BUFFER);let max=f64::from(EXTENT+BUFFER);
    let rect:Polygon<f64>=Rect::new(Coord{x:min,y:min},Coord{x:max,y:max}).to_polygon();
    let points=|ps:Vec<Point<f64>>|{
        let mut p:Vec<_>=ps.into_iter().filter(|p|p.x()>=min&&p.x()<=max&&p.y()>=min&&p.y()<=max).map(|p|Point(quant(p.0))).collect();
        match p.len(){0=>None,1=>Some(Geometry::Point(p.remove(0))),_=>Some(Geometry::MultiPoint(MultiPoint(p)))}
    };
    let lines=|ls:MultiLineString<f64>|{
        let mut p:Vec<_>=rect.clip(&ls,false).0.iter().filter_map(|l|quantized_path(l,None)).collect();
        match p.len(){0=>None,1=>Some(Geometry::LineString(p.remove(0))),_=>Some(Geometry::MultiLineString(MultiLineString(p)))}
    };
    let polys=|ps:MultiPolygon<f64>|{
        let mut p:Vec<_>=rect.intersection(&ps).0.iter().filter_map(|p|{
            let exterior=quantized_path(p.exterior(),Some(true))?;
            let holes=p.interiors().iter().filter_map(|h|quantized_path(h,Some(false))).collect();
            Some(Polygon::new(exterior,holes))
        }).collect();
        match p.len(){0=>None,1=>Some(Geometry::Polygon(p.remove(0))),_=>Some(Geometry::MultiPolygon(MultiPolygon(p)))}
    };
    Ok(match g {
        Geometry::Point(p)=>points(vec![p]), Geometry::MultiPoint(p)=>points(p.0),
        Geometry::LineString(l)=>lines(MultiLineString(vec![l])),Geometry::MultiLineString(l)=>lines(l),
        Geometry::Polygon(p)=>polys(MultiPolygon(vec![p])),Geometry::MultiPolygon(p)=>polys(p),
        _=>return Err("UNSUPPORTED_GEOMETRY"),
    })
}
fn checked_record(id:uuid::Uuid,wkb:&[u8],z:u8,x:u32,y:u32)->Result<Option<TileRecord>>{
    let g=parse_xy_wkb(wkb,&ValidationLimits::default()).map_err(|_|"INVALID_GEOMETRY")?.geometry;
    let geometry=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||clip_geometry(g,z,x,y))).map_err(|_|"INVALID_GEOMETRY")??;
    Ok(geometry.map(|geometry|TileRecord{id,geometry}))
}
/// Shared read path, with existing density, cancellation and revision limits.
pub fn query_tile_records(store:&crate::Store,layer:uuid::Uuid,revision:u64,z:u8,x:u32,y:u32,cancel:&AtomicBool)->Result<Vec<TileRecord>>{
    let bbox=bounds(z,x,y)?;
    let mut after=0;
    let mut records=Vec::new();
    let mut count=0usize;
    let mut size=0usize;
    loop{
        if cancel.load(Ordering::Acquire){return Err("CANCELLED")}
        let page=store.query(layer,bbox,after,200,revision).map_err(|e|if e==crate::Error::Conflict{"STALE_REVISION"}else{"STORAGE_UNAVAILABLE"})?;
        for r in page.rows{
            if cancel.load(Ordering::Acquire){return Err("CANCELLED")}
            count=count.saturating_add(1);size=size.saturating_add(r.image.wkb.len());
            if size>MAX_INPUT||count>MAX_FEATURES as usize{return Err("TILE_DENSITY_LIMIT")}
            if let Some(record)=checked_record(r.id,&r.image.wkb,z,x,y)?{records.push(record);}
        }
        match page.next{Some(n) if n>after=>after=n,Some(_)=>return Err("INVALID_CURSOR"),None=>break}
    }
    if cancel.load(Ordering::Acquire){return Err("CANCELLED")}
    if store.revision().map_err(|_|"STORAGE_UNAVAILABLE")?!=revision{return Err("STALE_REVISION")}
    Ok(records)
}

fn encode_path(line:&LineString<i32>,ring:bool,last:&mut Coord<i32>,out:&mut Vec<u8>){
    let p=if ring{&line.0[..line.0.len()-1]}else{&line.0};
    command(1,1,out);delta(p[0],last,out);command(2,p.len()-1,out);
    for q in &p[1..]{delta(*q,last,out);}
    if ring{command(7,1,out);}
}
fn encode_geometry(g:&Geometry<i32>)->Result<(u64,Vec<u8>)>{
    let mut last=Coord{x:0,y:0};let mut out=Vec::new();
    let points=|ps:&[Point<i32>],last:&mut Coord<i32>,out:&mut Vec<u8>|{
        command(1,ps.len(),out);for p in ps{delta(p.0,last,out)}
    };
    let polygon=|p:&Polygon<i32>,last:&mut Coord<i32>,out:&mut Vec<u8>|{
        encode_path(p.exterior(),true,last,out);for h in p.interiors(){encode_path(h,true,last,out);}
    };
    let kind=match g{
        Geometry::Point(p)=>{points(&[*p],&mut last,&mut out);1},
        Geometry::MultiPoint(p)=>{points(&p.0,&mut last,&mut out);1},
        Geometry::LineString(l)=>{encode_path(l,false,&mut last,&mut out);2},
        Geometry::MultiLineString(l)=>{for p in &l.0{encode_path(p,false,&mut last,&mut out);}2},
        Geometry::Polygon(p)=>{polygon(p,&mut last,&mut out);3},
        Geometry::MultiPolygon(p)=>{for p in &p.0{polygon(p,&mut last,&mut out);}3},
        _=>return Err("UNSUPPORTED_GEOMETRY"),
    };
    Ok((kind,out))
}
pub fn unified_tile(store:&crate::Store,layer:uuid::Uuid,revision:u64,z:u8,x:u32,y:u32,cancel:&AtomicBool)->Result<Vec<u8>>{
    named_tile(store,layer,revision,z,x,y,"local",cancel)
}
/// MVT remains an explicit interchange/older-host codec, not the MLT producer.
pub fn named_tile(store:&crate::Store,layer:uuid::Uuid,revision:u64,z:u8,x:u32,y:u32,name:&str,cancel:&AtomicBool)->Result<Vec<u8>>{
    let records=query_tile_records(store,layer,revision,z,x,y,cancel)?;
    let result=encode_mvt_records(records,name,cancel)?;
    if store.revision().map_err(|_|"STORAGE_UNAVAILABLE")?!=revision{return Err("STALE_REVISION")}
    Ok(result)
}
pub fn encode(rows:impl IntoIterator<Item=(uuid::Uuid,Vec<u8>)>,z:u8,x:u32,y:u32,cancel:&AtomicBool)->Result<Vec<u8>>{
    bounds(z,x,y)?;
    let mut records=Vec::new();let mut total=0usize;
    for (index,(id,wkb)) in rows.into_iter().enumerate(){
        if cancel.load(Ordering::Acquire){return Err("CANCELLED")}
        total=total.saturating_add(wkb.len());
        if index>=MAX_FEATURES as usize||total>MAX_INPUT{return Err("TILE_DENSITY_LIMIT")}
        if let Some(record)=checked_record(id,&wkb,z,x,y)?{records.push(record);}
    }
    encode_mvt_records(records,"local",cancel)
}
fn encode_mvt_records(records:Vec<TileRecord>,name:&str,cancel:&AtomicBool)->Result<Vec<u8>>{
    if name.is_empty()||name.len()>64{return Err("INVALID_LAYER")}
    let mut layer=Vec::new();bytes(1,name.as_bytes(),&mut layer);number(15,2,&mut layer);number(5,EXTENT as u64,&mut layer);
    bytes(3,b"stable_id",&mut layer);
    let mut values=Vec::new();
    for r in records{
        if cancel.load(Ordering::Acquire){return Err("CANCELLED")}
        let (kind,geom)=encode_geometry(&r.geometry)?;
        let mut value=Vec::new();bytes(1,r.id.to_string().as_bytes(),&mut value);
        let mut tags=Vec::new();varint(0,&mut tags);varint(values.len() as u64,&mut tags);values.push(value);
        let mut feature=Vec::new();bytes(2,&tags,&mut feature);number(3,kind,&mut feature);bytes(4,&geom,&mut feature);bytes(2,&feature,&mut layer);
        if layer.len()>MAX_TILE{return Err("RESOURCE_LIMIT")}
    }
    if cancel.load(Ordering::Acquire){return Err("CANCELLED")}
    for v in values{bytes(4,&v,&mut layer);}
    let mut out=Vec::new();bytes(3,&layer,&mut out);
    if out.len()>MAX_TILE{return Err("RESOURCE_LIMIT")}Ok(out)
}
#[cfg(test)]
mod tests{
    use super::*;
    fn geometry(g:Geometry<f64>,z:u8,x:u32,y:u32)->Result<(u64,Vec<u8>)>{
        encode_geometry(&clip_geometry(g,z,x,y)?.ok_or("EMPTY_GEOMETRY")?)
    }
    #[test]fn point_geometry(){let(k,b)=geometry(Geometry::Point(Point::new(0.,0.)),0,0,0).unwrap();assert_eq!(k,1);assert_eq!(b,vec![9,128,32,128,32]);}
    #[test]fn rejects_invalid_xyz(){assert!(bounds(23,0,0).is_err());assert!(bounds(1,2,0).is_err());}
    #[test]fn clip_line_and_polygon(){let l=LineString::from(vec![(-170.,0.),(170.,0.)]);let(k,b)=geometry(Geometry::LineString(l),2,1,2).unwrap();assert_eq!(k,2);assert!(!b.is_empty());let p=Rect::new(Coord{x:-100.,y:-20.},Coord{x:0.,y:20.}).to_polygon();let(k,b)=geometry(Geometry::Polygon(p),2,1,2).unwrap();assert_eq!(k,3);assert_eq!(b.last(),Some(&15));}
    #[test]fn quantized_polygon_preserves_closed_exterior_and_hole_orientation(){
        let exterior=LineString::from(vec![(0.,0.),(10.,0.),(10.,10.),(0.,10.),(0.,0.)]);
        let interior=LineString::from(vec![(3.,3.),(7.,3.),(7.,7.),(3.,7.),(3.,3.)]);
        let p=Polygon::new(exterior,vec![interior]);
        let Some(Geometry::Polygon(q))=clip_geometry(Geometry::Polygon(p),0,0,0).unwrap() else{panic!("polygon")};
        assert_eq!(q.exterior().0.first(),q.exterior().0.last());
        assert!(area(&q.exterior().0)>0);
        assert_eq!(q.interiors().len(),1);
        assert!(area(&q.interiors()[0].0)<0);
    }
}
