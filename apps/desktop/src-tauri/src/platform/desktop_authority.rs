//! Origin check for the one packaged local main WebView. This is not cloud auth.
pub fn trusted(label:&str,scheme:&str,host:Option<&str>,port:Option<u16>,username:&str,password:Option<&str>)->bool{
 label=="main"&&port.is_none()&&username.is_empty()&&password.is_none()&&matches!((scheme,host),("tauri",Some("localhost"))|("http"|"https",Some("tauri.localhost")))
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
}
