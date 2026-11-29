import "./platform-downloads.css";
const repo = "https://github.com/nguyentrieu210/OpenVietGis";
const platforms: ReadonlyArray<{name:string;format:string;arch:string;workflow:string;status:string;artifact?:string}> = [
 {name:"Windows",format:"NSIS (.exe)",arch:"x64",workflow:"spec076-desktop-package.yml",status:"Ứng viên Desktop chưa ký · a52ff34c",artifact:"46278749730/artifacts/15318291056"},
 {name:"Linux",format:"Debian (.deb)",arch:"x64",workflow:"spec076-desktop-package.yml",status:"Ứng viên Desktop · a52ff34c",artifact:"46278749730/artifacts/15318350639"},
 {name:"macOS",format:"Disk image (.dmg)",arch:"Apple Silicon",workflow:"spec076-desktop-package.yml",status:"Chưa ký / notarize"},
 {name:"Android",format:"APK (debug)",arch:"ARM64",workflow:"spec073-wave1-flutter.yml",status:"Ứng viên Mobile, chưa phát hành"},
 {name:"iOS",format:"Bản thử nghiệm",arch:"ARM64",workflow:"spec073-wave7-ios.yml",status:"Chưa có bản cài ký chính thức"},
] as const;
const capabilities = [
 ["GIS Core & WebGIS","Layer, thuộc tính, biên tập hình học, CRS, xử lý không gian và bản đồ."],
 ["Native Desktop","Không gian làm việc Tauri/Rust, dự án cục bộ, GeoPackage, CAD và tài nguyên raster/point cloud."],
 ["Mobile & hiện trường","Flutter/Rust, khảo sát GPS, workspace offline, đồng bộ và SDK plugin đang tích hợp."],
 ["CAD & 3D","Cầu nối CAD, dữ liệu LAS/LAZ/COPC, mô hình 3D và tileset."],
 ["Ảnh hàng không & địa hình","Photogrammetry, GCP, DSM/DTM, orthomosaic, point cloud và mesh đang nghiệm thu."],
 ["AI, MCP & hệ sinh thái plugin","Copilot, công cụ AI, SDK, tích hợp QGIS và plugin nghiệp vụ theo quyền."],
] as const;
export function PlatformDownloads(){
 return <section className="ovg-platform-section" id="downloads" aria-labelledby="platform-title">
  <div className="landing-container">
   <div className="section-copy"><div><span className="landing-section-kicker">OPENVIETGIS · ĐA NỀN TẢNG</span><h2 id="platform-title">Một hệ sinh thái GIS mở.</h2></div><p>Web, Desktop và Mobile cùng chia sẻ lõi GIS. Các thành phần mới đã được đưa vào mã nguồn main; khả năng sử dụng còn tùy bản build và nghiệm thu.</p></div>
   <div className="ovg-platform-grid">{capabilities.map(([title,description])=><article key={title}><h3>{title}</h3><p>{description}</p></article>)}</div>
   <h3 className="ovg-download-heading">Tải xuống theo nền tảng</h3>
   <p className="ovg-download-note">Windows và Linux đã có artifact thử nghiệm từ commit a52ff34c, yêu cầu đăng nhập GitHub và chưa được nghiệm thu phân phối. Chưa có bộ cài đa nền tảng được phát hành chính thức. Xem GitHub Releases để tải khi có bản công bố; các trang build bên dưới cung cấp thông tin ứng viên kiểm thử, không phải link tải bộ cài đã nghiệm thu.</p>
   <div className="ovg-download-grid">{platforms.map(p=><article key={p.name}><h4>{p.name}</h4><p>{p.format} · {p.arch}</p><small>{p.status}</small>{p.artifact&&<a href={repo+"/actions/runs/"+p.artifact}>Tải ứng viên (GitHub)</a>}<a href={repo+"/actions/workflows/"+p.workflow}>Xem bản build</a></article>)}</div>
   <div className="ovg-download-actions"><a className="landing-primary" href={repo+"/releases"}>GitHub Releases ↗</a><a href={repo+"/blob/main/docs/DOWNLOADS.md"}>Hướng dẫn tải &amp; cài đặt ↗</a><a href={repo+"/tree/main"}>Mã nguồn main ↗</a></div>
  </div>
 </section>;
}
