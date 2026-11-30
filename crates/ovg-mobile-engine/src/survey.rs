//! Explicit fix quality; no invented RTK precision.
use crate::Error;
use serde::{Serialize,Deserialize};
#[derive(Debug,Clone,Serialize,Deserialize,PartialEq)]
pub struct Fix{pub lon:f64,pub lat:f64,pub accuracy_m:Option<f64>,pub altitude_m:Option<f64>,pub utc_ms:i64,pub provider:String,pub quality:String,pub satellites:Option<u8>}
pub fn validate_fix(f:&Fix)->Result<(),Error>{
 if !f.lon.is_finite()||!f.lat.is_finite()||f.lon.abs()>180.||f.lat.abs()>90.||f.utc_ms<=0||f.accuracy_m.is_some_and(|a|!a.is_finite()||a<=0.)||f.altitude_m.is_some_and(|a|!a.is_finite())||!matches!(f.provider.as_str(),"os"|"nmea")||!matches!(f.quality.as_str(),"unknown"|"standalone"|"differential"|"rtk_fixed"|"rtk_float"){return Err(Error::InvalidBatch);}
 if f.provider=="os"&&f.quality!="unknown"{return Err(Error::InvalidBatch);}Ok(())
}
fn angle(s:&str,hem:&str,lat:bool)->Result<f64,Error>{
 let value=s.parse::<f64>().map_err(|_|Error::InvalidBatch)?;
 if !value.is_finite()||value<0.{return Err(Error::InvalidBatch);}
 let deg=(value/100.).floor();let min=value-deg*100.;
 if min>=60.||deg>if lat{90.}else{180.}{return Err(Error::InvalidBatch);}
 let sign=match(hem,lat){("N",true)|("E",false)=>1.,("S",true)|("W",false)=>-1.,_=>return Err(Error::InvalidBatch)};
 Ok(sign*(deg+min/60.))
}
/// Resolve GGA time-of-day against a trusted UTC reception clock, including midnight rollover.
pub fn parse_live_gga(line:&str,received_ms:i64)->Result<Fix,Error>{
 if received_ms<=0{return Err(Error::InvalidBatch);}
 let mut fix=parse_gga(line,received_ms)?;
 let time=line.split(',').nth(1).ok_or(Error::InvalidBatch)?.parse::<f64>().map_err(|_|Error::InvalidBatch)?;
 let hours=(time/10000.).floor();
 let minutes=(time/100.).floor()%100.;
 let seconds=time%100.;
 let tod=((hours*3600.+minutes*60.+seconds)*1000.).round() as i64;
 const DAY:i64=86_400_000;
 let base=received_ms-received_ms.rem_euclid(DAY);
 let same=base.checked_add(tod).ok_or(Error::InvalidBatch)?;
 let delta=same-received_ms;
 let observed=if delta>DAY/2{same.checked_sub(DAY)}else if delta< -DAY/2{same.checked_add(DAY)}else{Some(same)}.ok_or(Error::InvalidBatch)?;
 if observed<=0||observed.abs_diff(received_ms)>30_000{return Err(Error::InvalidBatch);}
 fix.utc_ms=observed;
 Ok(fix)
}

/// GGA only. The caller supplies a trusted UTC date/time; GGA contains time of day only.
/// HDOP is not metres and is never reported as horizontal accuracy.
pub fn parse_gga(line:&str,utc_ms:i64)->Result<Fix,Error>{
 if line.len()>128||!line.is_ascii(){return Err(Error::InvalidBatch);}
 let line=line.trim_end_matches(['\r','\n']);
 let body=line.strip_prefix('$').ok_or(Error::InvalidBatch)?;
 let (data,checksum)=body.split_once('*').ok_or(Error::InvalidBatch)?;
 if checksum.len()!=2||u8::from_str_radix(checksum,16).ok()!=Some(data.bytes().fold(0,|a,b|a^b)){return Err(Error::InvalidBatch);}
 let f:Vec<&str>=data.split(',').collect();
 if f.len()<13||!matches!(f[0],"GPGGA"|"GNGGA"|"GLGGA"|"GAGGA"|"GBGGA"){return Err(Error::InvalidBatch);}
 let quality=match f[6]{"1"=>"standalone","2"=>"differential","4"=>"rtk_fixed","5"=>"rtk_float",_=>return Err(Error::InvalidBatch)};
 let satellites=f[7].parse::<u8>().map_err(|_|Error::InvalidBatch)?;
 if satellites==0||f[10]!="M"{return Err(Error::InvalidBatch);}
 let t=f[1].parse::<f64>().map_err(|_|Error::InvalidBatch)?;
 if !t.is_finite()||t<0.||t>=240000.||(t/100.).floor()%100.>=60.||t%100.>=60.{return Err(Error::InvalidBatch);}
 let fix=Fix{lon:angle(f[4],f[5],false)?,lat:angle(f[2],f[3],true)?,accuracy_m:None,altitude_m:Some(f[9].parse().map_err(|_|Error::InvalidBatch)?),utc_ms,provider:"nmea".into(),quality:quality.into(),satellites:Some(satellites)};
 validate_fix(&fix)?;Ok(fix)
}

#[cfg(test)]
mod live_tests{
 use super::*;
 fn gga(time:&str)->String{
  let body=format!("GNGGA,{time},1050.000,N,10642.000,E,4,12,0.9,20.0,M,0.0,M,,");
  format!("${body}*{:02X}",body.bytes().fold(0u8,|a,b|a^b))
 }
 #[test]
 fn live_gga_midnight_and_stale(){
  let day=20_000i64*86_400_000;
  let fix=parse_live_gga(&gga("235959.000"),day+1000).unwrap();
  assert_eq!(fix.utc_ms,day-1000);
  assert_eq!(fix.quality,"rtk_fixed");
  assert_eq!(fix.satellites,Some(12));
  assert_eq!(fix.accuracy_m,None);
  assert!(parse_live_gga(&gga("120000.000"),day+1000).is_err());
  assert_eq!(parse_live_gga(&gga("000001.000"),day-1000).unwrap().utc_ms,day+1000);
  assert!(parse_live_gga("$GNGGA,000001.000*00",day+1000).is_err());
 }
}
