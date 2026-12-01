//! Deliberate current-user URL scheme registration for a portable managed
//! candidate. No elevation, PowerShell policy change, or default-build hook.
//! The exact current executable, its compiled pins, and ownership marker must
//! match. An existing registration (including HKLM via HKCR) is never replaced.
#![cfg(all(windows,feature="managed-candidate"))]
use crate::managed_launcher;
use sha2::{Digest,Sha256};
use std::{fs,io::{self,Read},path::Path};
use winreg::{enums::{HKEY_CLASSES_ROOT,HKEY_CURRENT_USER,REG_CREATED_NEW_KEY},RegKey};

const SCHEME:&str="openvietgis-desktop";
const REG_PATH:&str=r"Software\Classes\openvietgis-desktop";
const OWNER:&str="OVGManagedPackageOwner";
const COMMAND:&str=r"shell\open\command";
type Result<T>=std::result::Result<T,&'static str>;
fn own_exe_hash(path:&Path)->Result<String>{
    let metadata=fs::symlink_metadata(path).map_err(|_|"MANAGED_PROTOCOL_BINARY")?;
    use std::os::windows::fs::MetadataExt;
    if !metadata.is_file()||metadata.file_attributes()&0x400!=0||metadata.len()==0||metadata.len()>128*1024*1024{
        return Err("MANAGED_PROTOCOL_BINARY");
    }
    let mut file=fs::File::open(path).map_err(|_|"MANAGED_PROTOCOL_BINARY")?;
    let mut hash=Sha256::new();let mut read=0u64;let mut buf=[0;16384];
    loop{
        let n=file.read(&mut buf).map_err(|_|"MANAGED_PROTOCOL_BINARY")?;
        if n==0{break}
        read+=n as u64;if read>metadata.len(){return Err("MANAGED_PROTOCOL_BINARY")}
        hash.update(&buf[..n]);
    }
    if read!=metadata.len(){return Err("MANAGED_PROTOCOL_BINARY")}
    Ok(format!("{:x}",hash.finalize()))
}
fn absent(base:&RegKey,path:&str)->Result<bool>{
    match base.open_subkey(path){
        Ok(_)=>Ok(false),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(true),
        Err(_)=>Err("MANAGED_PROTOCOL_REGISTRY"),
    }
}
fn owned(key:&RegKey,owner:&str,command:&str)->bool{
    key.get_value::<String,_>(OWNER).is_ok_and(|value|value==owner)&&
        key.open_subkey(COMMAND).and_then(|cmd|cmd.get_value::<String,_>("")).is_ok_and(|value|value==command)
}
fn run(register:bool,qa:bool)->Result<()> {
    let profile=ovg_desktop_managed_bridge::enrollment::EnrollmentProfile::configured().map_err(|_|"MANAGED_PROTOCOL_PROFILE")?;
    if profile.qa_namespace().is_some()!=qa{return Err("MANAGED_PROTOCOL_PROFILE")}
    let exe=std::env::current_exe().map_err(|_|"MANAGED_PROTOCOL_BINARY")?;
    let path=exe.to_str().ok_or("MANAGED_PROTOCOL_BINARY")?;
    if !exe.is_absolute()||path.contains(['"','%','|'])||path.chars().any(char::is_control){return Err("MANAGED_PROTOCOL_BINARY")}
    let owner=format!("OVG-managed-v1:{}:{}",profile.fingerprint(),own_exe_hash(&exe)?);
    let command=format!("\"{path}\" \"%1\"");
    let user=RegKey::predef(HKEY_CURRENT_USER);
    if !register{
        let key=user.open_subkey(REG_PATH).map_err(|_|"MANAGED_PROTOCOL_NOT_OWNED")?;
        if !owned(&key,&owner,&command){return Err("MANAGED_PROTOCOL_NOT_OWNED")}
        drop(key);
        user.delete_subkey_all(REG_PATH).map_err(|_|"MANAGED_PROTOCOL_REGISTRY")?;
        if !absent(&user,REG_PATH)?{return Err("MANAGED_PROTOCOL_REGISTRY")}
        return Ok(())
    }
    managed_launcher::package_preflight().map_err(|_|"MANAGED_PROTOCOL_PACKAGE")?;
    let classes=RegKey::predef(HKEY_CLASSES_ROOT);
    if !absent(&classes,SCHEME)?||!absent(&user,REG_PATH)?{
        return Err("MANAGED_PROTOCOL_EXISTS");
    }
    let (key,disposition)=user.create_subkey(REG_PATH).map_err(|_|"MANAGED_PROTOCOL_REGISTRY")?;
    if disposition!=REG_CREATED_NEW_KEY{return Err("MANAGED_PROTOCOL_EXISTS")}
    let write=(||->io::Result<()>{
        key.set_value(OWNER,&owner)?;
        key.set_value("",&"URL:OpenVietGIS Managed Candidate")?;
        key.set_value("URL Protocol",&"")?;
        let (cmd,_)=key.create_subkey(COMMAND)?;
        cmd.set_value("",&command)?;
        Ok(())
    })();
    let verified=write.is_ok()&&owned(&key,&owner,&command);
    let own_marker=key.get_value::<String,_>(OWNER).is_ok_and(|value|value==owner);
    drop(key);
    if !verified{
        // Only a key created by this invocation and bearing our exact marker
        // may be rolled back. Never remove an unrelated handler.
        if own_marker{let _=user.delete_subkey_all(REG_PATH);}
        return Err("MANAGED_PROTOCOL_REGISTRY");
    }
    Ok(())
}
pub fn cli(mode:&str)->Option<Result<()>>{
    Some(match mode{
        "--managed-protocol-register"=>run(true,false),
        "--managed-protocol-unregister"=>run(false,false),
        "--managed-protocol-register-qa"=>run(true,true),
        "--managed-protocol-unregister-qa"=>run(false,true),
        _=>return None,
    })
}
