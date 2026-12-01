# Deliberate, current-user-only protocol registration for a portable candidate.
# Never changes an existing handler, trusts no runtime origin or credentials,
# and never deletes a handler owned by another package. QA registration is
# temporary and must be removed by the acceptance harness.
param(
 [Parameter(Mandatory=$true)][string]$PackageRoot,
 [Parameter(Mandatory=$true)][ValidateSet("Register","Unregister")][string]$Mode,
 [switch]$TransientQa
)
$ErrorActionPreference="Stop"
if([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT){throw "Windows required"}
if(-not [IO.Path]::IsPathRooted($PackageRoot)){throw "Absolute package root required"}
$root=(Resolve-Path -LiteralPath $PackageRoot).ProviderPath
if($root -match '["%|\x00-\x1f]'){throw "Unsafe executable path"}
$manifest=Get-Content -LiteralPath (Join-Path $root "package-manifest.json") -Raw | ConvertFrom-Json
if($manifest.format -ne 1 -or $manifest.release_qualified -ne $false -or $manifest.identity.profile_fingerprint -notmatch '^[0-9a-f]{64}$'){throw "Unexpected candidate manifest"}
if(($manifest.mode -eq "offline-qa") -ne $TransientQa.IsPresent){throw "QA must use the explicit transient registration option"}
$studio=Join-Path $root "OpenVietGIS-Studio.exe"
$hostExe=Join-Path $root "managed\OpenVietGIS-ManagedHost.exe"
foreach($file in @(@($studio,$manifest.files.'OpenVietGIS-Studio.exe'),@($hostExe,$manifest.files.'managed/OpenVietGIS-ManagedHost.exe'))){
 $item=Get-Item -LiteralPath $file[0]
 if($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $item.Length -ne $file[1].bytes -or
    (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash.ToLowerInvariant() -ne $file[1].sha256){throw "Package digest verification failed"}
}
$scheme="openvietgis-desktop"
$sub="Software\Classes\"+$scheme
$command='"'+$studio+'" "%1"'
$owner="OVG-managed-v1:"+$manifest.identity.profile_fingerprint+":"+$manifest.files.'OpenVietGIS-Studio.exe'.sha256
$base=[Microsoft.Win32.Registry]::CurrentUser
$classes=[Microsoft.Win32.Registry]::ClassesRoot
function Read-OwnedRegistration {
 $key=$base.OpenSubKey($sub)
 if($null -eq $key){return $false}
 try {
  $cmd=$key.OpenSubKey("shell\open\command")
  if($null -eq $cmd){return $false}
  try {
   return ($key.GetValue("OVGManagedPackageOwner","") -ceq $owner -and
           $cmd.GetValue("","") -ceq $command)
  }finally{$cmd.Dispose()}
 }finally{$key.Dispose()}
}
if($Mode -eq "Unregister"){
 if(-not (Read-OwnedRegistration)){throw "Refusing to remove an absent or differently owned handler"}
 $base.DeleteSubKeyTree($sub)
 $probe=$base.OpenSubKey($sub)
 if($null -ne $probe){$probe.Dispose();throw "Owned registry entry was not removed"}
 Write-Output "Owned candidate protocol removed."
 exit 0
}
$effective=$classes.OpenSubKey($scheme)
if($null -ne $effective){$effective.Dispose();throw "Existing protocol handler; refusing to overwrite"}
$key=$base.OpenSubKey($sub)
if($null -ne $key){$key.Dispose();throw "Existing user protocol handler; refusing to overwrite"}
# The executable's compiled parent/sidecar pin must match before registration.
$start=New-Object Diagnostics.ProcessStartInfo
$start.FileName=$studio
$start.Arguments="--managed-package-check"
$start.UseShellExecute=$false
$start.RedirectStandardOutput=$true
$start.RedirectStandardError=$true
$start.CreateNoWindow=$true
$process=[Diagnostics.Process]::Start($start)
try{
 $stdout=$process.StandardOutput.ReadToEndAsync()
 $stderr=$process.StandardError.ReadToEndAsync()
 if(-not $process.WaitForExit(15000)){$process.Kill();throw "Package preflight timed out"}
 if($process.ExitCode -ne 0){throw "Package preflight failed"}
 $receipt=$stdout.GetAwaiter().GetResult() | ConvertFrom-Json
 if($receipt.kind -ne "managed-package-preflight" -or $receipt.parent.profile_fingerprint -cne $manifest.identity.profile_fingerprint -or
    $receipt.child.profile_fingerprint -cne $manifest.identity.profile_fingerprint -or
    $receipt.sidecar_sha256 -cne $manifest.files.'managed/OpenVietGIS-ManagedHost.exe'.sha256){throw "Package preflight mismatch"}
}finally{$process.Dispose()}
$created=$false
try {
 $key=$base.CreateSubKey($sub)
 $created=$true
 try{
  $key.SetValue("OVGManagedPackageOwner",$owner,[Microsoft.Win32.RegistryValueKind]::String)
  $key.SetValue("","URL:OpenVietGIS Managed Candidate",[Microsoft.Win32.RegistryValueKind]::String)
  $key.SetValue("URL Protocol","",[Microsoft.Win32.RegistryValueKind]::String)
  $cmd=$key.CreateSubKey("shell\open\command")
  try{$cmd.SetValue("",$command,[Microsoft.Win32.RegistryValueKind]::String)}finally{$cmd.Dispose()}
 }finally{$key.Dispose()}
 if(-not (Read-OwnedRegistration)){throw "Protocol registration verification failed"}
 Write-Output "Current-user candidate protocol registered. No existing handler was overwritten."
}catch{
 if($created -and (Read-OwnedRegistration)){$base.DeleteSubKeyTree($sub)}
 throw
}
