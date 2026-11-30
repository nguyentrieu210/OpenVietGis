//! Packaged-origin authority for the main owner window and bounded read-only detached windows.
fn packaged_origin(scheme:&str,host:Option<&str>,port:Option<u16>,username:&str,password:Option<&str>)->bool{
 port.is_none()&&username.is_empty()&&password.is_none()&&matches!((scheme,host),("tauri",Some("localhost"))|("http"|"https",Some("tauri.localhost")))
}
pub fn trusted(label:&str,scheme:&str,host:Option<&str>,port:Option<u16>,username:&str,password:Option<&str>)->bool{
 label=="main"&&packaged_origin(scheme,host,port,username,password)
}
pub fn trusted_detached(label:&str,scheme:&str,host:Option<&str>,port:Option<u16>,username:&str,password:Option<&str>)->bool{
 let Some(id)=label.strip_prefix("detached-") else{return false};
 id.len()==32&&id.bytes().all(|b|b.is_ascii_hexdigit())&&packaged_origin(scheme,host,port,username,password)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn packaged_origins_only(){
  for (s,h) in [("tauri","localhost"),("http","tauri.localhost"),("https","tauri.localhost")]{assert!(trusted("main",s,Some(h),None,"",None))}
  for (s,h) in [("https","localhost"),("https","tauri.localhost.evil"),("file","localhost"),("http","127.0.0.1")]{assert!(!trusted("main",s,Some(h),None,"",None))}
  assert!(!trusted("preview","tauri",Some("localhost"),None,"",None));
  assert!(!trusted("main","http",Some("tauri.localhost"),Some(8080),"",None));
  assert!(!trusted("main","http",Some("tauri.localhost"),None,"user",Some("secret")));
 }
 #[test]fn detached_authority_is_read_plane_label_only(){
  let label="detached-0123456789abcdef0123456789abcdef";assert!(trusted_detached(label,"tauri",Some("localhost"),None,"",None));
  assert!(!trusted_detached("detached-preview","tauri",Some("localhost"),None,"",None));
  assert!(!trusted_detached("main","tauri",Some("localhost"),None,"",None));
  assert!(!trusted_detached(label,"https",Some("example.com"),None,"",None));
 }
}
