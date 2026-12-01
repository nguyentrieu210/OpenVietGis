//! Bounded A4 raster-layout PDF. No arbitrary PDF syntax from the renderer.
type R<T>=Result<T,&'static str>;
fn jpeg_size(data:&[u8])->R<(u16,u16)>{
 if data.len()<16||data.len()>8*1024*1024||!data.starts_with(&[255,216])||!data.ends_with(&[255,217]){return Err("INVALID_LAYOUT_JPEG")}
 let mut p=2;let mut size=None;let mut scan=false;
 while p+4<=data.len(){
  if data[p]!=255{return Err("INVALID_LAYOUT_JPEG")}while p<data.len()&&data[p]==255{p+=1}
  let marker=*data.get(p).ok_or("INVALID_LAYOUT_JPEG")?;p+=1;
  if marker==0||marker==216||marker==217||marker==1||(208..=215).contains(&marker){return Err("INVALID_LAYOUT_JPEG")}
  let len=u16::from_be_bytes(data.get(p..p+2).ok_or("INVALID_LAYOUT_JPEG")?.try_into().unwrap())as usize;
  if len<2||p+len>data.len(){return Err("INVALID_LAYOUT_JPEG")}
  let segment=&data[p+2..p+len];
  match marker{
   0xc0|0xc2=>{
    if size.is_some()||segment.len()!=15||segment[0]!=8||segment[5]!=3{return Err("INVALID_LAYOUT_JPEG")}
    let h=u16::from_be_bytes([segment[1],segment[2]]);let w=u16::from_be_bytes([segment[3],segment[4]]);
    if !matches!((w,h),(1754,1240)|(1240,1754)){return Err("INVALID_LAYOUT_SIZE")}size=Some((w,h));
   },
   0xda=>{if size.is_none()||segment.len()<6||p+len>=data.len()-2{return Err("INVALID_LAYOUT_JPEG")}scan=true;break},
   0xc1|0xc3|0xc5..=0xcf if !matches!(marker,0xc4|0xcc)=>return Err("INVALID_LAYOUT_JPEG"),
   _=>{}
  }
  p+=len;
 }
 if !scan{return Err("INVALID_LAYOUT_JPEG")}size.ok_or("INVALID_LAYOUT_JPEG")
}
pub fn encode(jpeg:&[u8])->R<Vec<u8>>{
 let (w,h)=jpeg_size(jpeg)?;
 // A4 exactly 210 x 297 mm in PDF points, with no scaling beyond page fit.
 let (pw,ph)=if w<h{("595.275591","841.889764")}else{("841.889764","595.275591")};
 let mut pdf=b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();let mut offsets=vec![0usize];
 let mut object=|id:usize,head:&str,stream:Option<&[u8]>|{
  offsets.push(pdf.len());pdf.extend_from_slice(format!("{id} 0 obj\n{head}").as_bytes());
  if let Some(bytes)=stream{pdf.extend_from_slice(b"\nstream\n");pdf.extend_from_slice(bytes);pdf.extend_from_slice(b"\nendstream");}
  pdf.extend_from_slice(b"\nendobj\n");
 };
 object(1,"<< /Type /Catalog /Pages 2 0 R >>",None);
 object(2,"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",None);
 object(3,&format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw} {ph}] /Resources << /XObject << /Map 4 0 R >> >> /Contents 5 0 R >>"),None);
 // ASCIIHex wrapping ensures untrusted JPEG bytes cannot contain PDF tokens.
 let mut hex=Vec::with_capacity(jpeg.len()*2+1);const DIGITS:&[u8]=b"0123456789ABCDEF";
 for b in jpeg{hex.push(DIGITS[(b>>4)as usize]);hex.push(DIGITS[(b&15)as usize]);}hex.push(b'>');
 object(4,&format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter [/ASCIIHexDecode /DCTDecode] /Length {} >>",hex.len()),Some(&hex));
 let content=format!("q\n{pw} 0 0 {ph} 0 0 cm\n/Map Do\nQ\n");
 object(5,&format!("<< /Length {} >>",content.len()),Some(content.as_bytes()));drop(object);
 let xref=pdf.len();pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
 for n in offsets.iter().skip(1){pdf.extend_from_slice(format!("{n:010} 00000 n \n").as_bytes())}
 pdf.extend_from_slice(format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
 Ok(pdf)
}
pub fn save_new(path: &std::path::Path, pdf: &[u8]) -> R<()> {
 use std::io::Write;
 if !path.extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("pdf")) {
  return Err("UNSUPPORTED_FORMAT")
 }
 let mut stage = tempfile::NamedTempFile::new_in(path.parent().ok_or("INVALID_STORAGE")?).map_err(|_|"STORAGE_UNAVAILABLE")?;
 stage.write_all(pdf).and_then(|_|stage.as_file().sync_all()).map_err(|_|"STORAGE_UNAVAILABLE")?;
 stage.persist_noclobber(path).map_err(|_|"DESTINATION_UNAVAILABLE")?;
 Ok(())
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn a4_structure_and_limits(){
  // Synthetic marker-only JPEG; verifies PDF structure, not image decode.
  let mut j=vec![255,216,255,192,0,17,8,6,218,4,216,3,1,17,0,2,17,0,3,17,0,255,218,0,8,1,1,0,0,63,0,1,255,217];
  let p=encode(&j).unwrap();let t=String::from_utf8_lossy(&p);
  assert!(t.contains("/MediaBox [0 0 595.275591 841.889764]"));
  assert!(t.contains("/Width 1240 /Height 1754"));
  assert!(p.ends_with(b"%%EOF\n"));
  for id in 1..=5{let s=format!("{id} 0 obj\n");let off=p.windows(s.len()).position(|a|a==s.as_bytes()).unwrap();assert!(t.contains(&format!("{off:010} 00000 n")))}
  j[10]=0;assert!(encode(&j).is_err());assert!(encode(b"invalid").is_err());
 }
}
