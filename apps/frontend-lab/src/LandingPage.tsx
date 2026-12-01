import {useEffect, useRef, useState} from "react";
import {Button, Card, Dropdown, Menu, Modal, Tag} from "@openvietgis/ui-react/arco";
import {
  IconApps, IconArrowRight, IconBook, IconCamera, IconClose, IconCode,
  IconCompass, IconDesktop, IconDownload, IconGithub, IconHeart,
  IconLaunch, IconMenu, IconMobile, IconMoon, IconPublic, IconRobot,
  IconSun, IconTool
} from "@openvietgis/ui-react/arco-icons";
import type {Preferences} from "@openvietgis/ui-react/preferences/model";
import {content, repository, validRelease} from "../../web-next/src/public-site/release";
import brand from "../../web-next/public/brand/ovg-icon-192.png?url";
import gisCapture from "../../web-next/public/brand/product/gis-clean.webp?url";
import attributeCapture from "../../web-next/public/brand/product/attributes-clean.webp?url";
import donateQR from "../../web-next/public/brand/donate-qr.png?url";
import "./landing.css";

const official = "https://openvietgis.cloud";
const doc = (path: string) => repository + "/blob/main/" + path;
const captureData = [
  {id: "gis", src: gisCapture, vi: "Không gian làm việc GIS", en: "GIS workspace", detailVi: "Bản đồ, cây lớp và bộ công cụ trong giao diện thật.", detailEn: "Maps, layer tree and tools in the actual application."},
  {id: "attributes", src: attributeCapture, vi: "Bảng thuộc tính", en: "Attribute table", detailVi: "Dữ liệu không gian và thuộc tính trong cùng không gian làm việc.", detailEn: "Spatial features and attributes in the same workspace."}
] as const;
const featureIcons = {
  gis: IconCompass, cad: IconTool, "3d": IconApps, photo: IconCamera,
  field: IconMobile, ai: IconRobot, plugins: IconCode
};
const platformNames: Record<string, string> = {web:"Web", desktop:"Desktop", mobile:"Mobile"};

type Props = {
  preferences: Preferences;
  onPreferences: (preferences: Preferences) => void;
  onOpenWorkspace: () => void;
};

export default function LandingPage({preferences, onPreferences, onOpenWorkspace}: Props) {
  const lang = preferences.locale;
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const [mobileMenu, setMobileMenu] = useState(false);
  const [donate, setDonate] = useState(false);
  const [capture, setCapture] = useState<(typeof captureData)[number] | null>(null);
  const menuRef = useRef<HTMLButtonElement | null>(null);
  const nav = [
    {href:"#features", label:t("Sản phẩm","Product")},
    {href:"#workflow", label:t("Giao diện","Workspace")},
    {href:"#platforms", label:t("Tải xuống","Downloads")},
    {href:"#developers", label:t("Nhà phát triển","Developers")},
    {href:"#community", label:t("Cộng đồng","Community")}
  ];

  useEffect(() => {
    if (!mobileMenu) return;
    const close = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setMobileMenu(false);
        menuRef.current?.focus();
      }
    };
    document.addEventListener("keydown", close);
    return () => document.removeEventListener("keydown", close);
  }, [mobileMenu]);

  const available = content.releases.filter(r => validRelease(r));
  const hasStable = available.some(r => r.channel === "stable");
  const hasPreview = available.some(r => r.channel === "preview");
  const desktopStatus = hasStable ? t("Xem bản phát hành","Browse releases") :
    hasPreview ? t("Preview chưa ký","Unsigned preview") :
      t("Chưa có bộ cài hợp lệ","No verified package");

  const Brand = () => <a className="landing-brand" href="/" aria-label="OpenVietGIS">
    <img src={brand} alt="" width="36" height="36" />
    <span>OpenViet<span className="brand-accent">GIS</span></span>
  </a>;

  return <div className="landing">
    <a className="landing-skip" href="#main-content">{t("Chuyển đến nội dung","Skip to content")}</a>
    <header className="landing-header">
      <div className="landing-container landing-nav">
        <Brand />
        <nav className="landing-main-nav" aria-label={t("Điều hướng chính","Main navigation")}>
          {nav.map(item => <a key={item.href} href={item.href}>{item.label}</a>)}
        </nav>
        <div className="landing-actions">
          <Button className="landing-github-button" type="text" href={repository}
            icon={<IconGithub />} aria-label="GitHub" />
          <Button className="landing-donate-button" type="text" icon={<IconHeart />}
            onClick={() => setDonate(true)} aria-label={t("Ủng hộ OpenVietGIS","Support OpenVietGIS")}>
            {t("Ủng hộ","Donate")}
          </Button>
          <Dropdown trigger="click" position="br" droplist={
            <Menu selectedKeys={[preferences.theme]} onClickMenuItem={key => {
              if (key === "light" || key === "dark" || key === "system")
                onPreferences({...preferences, theme:key});
            }}>
              <Menu.Item key="light">{t("Giao diện sáng","Light")}</Menu.Item>
              <Menu.Item key="dark">{t("Giao diện tối","Dark")}</Menu.Item>
              <Menu.Item key="system">{t("Theo hệ thống","System")}</Menu.Item>
            </Menu>
          }>
            <Button type="text" icon={preferences.theme === "dark" ? <IconMoon /> : <IconSun />}
              aria-label={t("Chọn giao diện sáng tối","Choose color theme")} />
          </Dropdown>
          <Button type="text" className="landing-language"
            aria-label={t("Chuyển sang tiếng Anh","Switch to Vietnamese")}
            onClick={() => onPreferences({...preferences, locale:lang === "vi" ? "en" : "vi"})}>
            {lang === "vi" ? "EN" : "VI"}
          </Button>
          <Button className="landing-sign-in" type="primary" href={official + "/app"}
            aria-label={t("Đăng nhập WebGIS chính thức","Sign in to the official WebGIS")}>
            {t("Đăng nhập","Sign in")}
          </Button>
          <Button className="landing-menu-toggle" type="text"
            icon={mobileMenu ? <IconClose /> : <IconMenu />}
            aria-label={t("Menu điều hướng","Navigation menu")}
            aria-expanded={mobileMenu} aria-controls="landing-mobile-nav"
            ref={menuRef} onClick={() => setMobileMenu(v => !v)} />
        </div>
      </div>
      {mobileMenu && <nav id="landing-mobile-nav" className="landing-mobile-nav"
        aria-label={t("Điều hướng di động","Mobile navigation")}>
        {nav.map(item => <a key={item.href} href={item.href} onClick={() => setMobileMenu(false)}>{item.label}</a>)}
        <a href={repository} onClick={() => setMobileMenu(false)}>GitHub <IconLaunch /></a>
        <Button type="text" icon={<IconHeart />} onClick={() => {setMobileMenu(false);setDonate(true);}}>
          {t("Ủng hộ dự án","Support the project")}
        </Button>
        <Button type="primary" href={official + "/app"}>{t("Đăng nhập WebGIS","Sign in to WebGIS")}</Button>
      </nav>}
    </header>

    <main id="main-content">
      <section className="landing-hero">
        <div className="landing-container hero-layout">
          <div className="hero-copy">
            <div className="landing-eyebrow"><span className="landing-dot" /> OPEN SOURCE GEOSPATIAL PLATFORM</div>
            <h1>{t("Một nền tảng.","One platform.")}<br/><span>{t("Mọi chiều","Every spatial")}<br className="hero-linebreak"/>{t(" không gian."," dimension.")}</span></h1>
            <p className="hero-intro">{t("Từ bản đồ đến quyết định. Khám phá, biên tập và phân tích dữ liệu không gian với GIS, CAD, 3D, AI và công cụ hiện trường trong một hệ sinh thái mở.", "From maps to decisions. Explore, edit and analyze spatial data with GIS, CAD, 3D, AI and field tools in one open ecosystem.")}</p>
            <div className="hero-actions">
              <Button size="large" type="primary" onClick={onOpenWorkspace}>
                {t("Thử giao diện mới","Try the new workspace")} <IconArrowRight />
              </Button>
              <Button size="large" type="outline" href="#platforms" icon={<IconDownload />}>
                {t("Tải xuống","Downloads")}
              </Button>
            </div>
            <div className="hero-meta">
              <a href={repository}><IconGithub /> AGPL-3.0</a>
              <span className="hero-meta-divider" />
              <span>{t("Phát triển tại Việt Nam","Built in Vietnam")}</span>
            </div>
            <p className="hero-preview"><Tag color="arcoblue">Preview</Tag>{t("Frontend Lab · Chưa kết nối dữ liệu thực", "Frontend Lab · Not connected to live data")}</p>
            <button className="hero-support" type="button" onClick={() => setDonate(true)}>
              <img src={donateQR} width="56" height="56" alt={t("Mã VietQR ủng hộ dự án","Project donation VietQR")} />
              <span><strong>{t("Cùng xây dựng mã nguồn mở","Support open source")}</strong><small>{t("Đóng góp tự nguyện cho cộng đồng","Voluntary community support")}</small></span>
              <IconArrowRight className="support-arrow" />
            </button>
          </div>
          <figure className="hero-visual">
            <div className="hero-product-frame">
              <div className="hero-frame-header">
                <div className="frame-title"><img src={brand} width="22" height="22" alt="" /> OpenVietGIS <span>Studio</span></div>
                <Tag color="gray">{t("Ảnh thực tế","Actual capture")}</Tag>
                <Button size="mini" type="text" icon={<IconLaunch />}
                  aria-label={t("Xem ảnh giao diện kích thước lớn","View full-size screenshot")}
                  onClick={() => setCapture(captureData[0])} />
              </div>
              <button className="hero-image-button" type="button" onClick={() => setCapture(captureData[0])}
                aria-label={t("Phóng to ảnh chụp GIS Studio","Enlarge GIS Studio screenshot")}>
                <img src={gisCapture} width="1440" height="900" fetchPriority="high"
                  alt={t("Ảnh chụp thật của OpenVietGIS Studio hiển thị dữ liệu Natural Earth.", "Actual OpenVietGIS Studio screenshot displaying Natural Earth data.")} />
              </button>
              <div className="hero-frame-footer">
                <span><span className="landing-dot" /> GIS / CAD / 3D</span>
                <span>Natural Earth · {t("Dữ liệu công khai","Public data")}</span>
              </div>
            </div>
            <figcaption>{t("Giao diện OpenVietGIS hiện có · môi trường kiểm thử · không phải ảnh giả lập.", "Existing OpenVietGIS interface · test environment · not a simulated UI.")}</figcaption>
          </figure>
        </div>
      </section>

      <section className="landing-principles" aria-label={t("Kiến trúc sản phẩm","Product architecture")}>
        <div className="landing-container principles-inner">
          <div><IconApps /><span><strong>{t("Một sản phẩm","One product")}</strong><small>{t("Giao diện thống nhất","Unified experience")}</small></span></div>
          <div><IconCode /><span><strong>Rust Core</strong><small>{t("Lõi nghiệp vụ dùng chung","Shared spatial core")}</small></span></div>
          <div><IconDesktop /><span><strong>Web & Desktop</strong><small>{t("Một mã nguồn React đích","One target React frontend")}</small></span></div>
          <div><IconMobile /><span><strong>Mobile Native</strong><small>{t("Flutter · dùng chung Core","Flutter · shared core")}</small></span></div>
        </div>
      </section>

      <section className="landing-section landing-container" id="features">
        <div className="landing-section-heading">
          <div><span className="landing-kicker">THE PLATFORM</span><h2>{t("Mạnh mẽ từ bản đồ.","Powerful by design.")}<br/>{t("Mở rộng theo nhu cầu.","Built to extend.")}</h2></div>
          <p>{t("Một nền tảng không gian mở, kết nối các công cụ chuyên môn từ khảo sát đến phân tích và xuất bản dữ liệu.", "An open spatial platform that connects professional tools from fieldwork to analysis and publishing.")}</p>
        </div>
        <div className="landing-feature-grid">
          {content.capabilities.map((feature, index) => {
            const Icon = featureIcons[feature.id as keyof typeof featureIcons] ?? IconApps;
            return <Card key={feature.id} className={"landing-feature-card" + (index === 0 ? " landing-feature-primary" : "")} bordered={true}>
              <div className="feature-icon"><Icon /></div>
              <div className="feature-platforms">{feature.platforms.map(p => platformNames[p] ?? p).join(" · ")}</div>
              <h3>{feature.title[lang]}</h3>
              <p>{feature.summary[lang]}</p>
              <a className="landing-inline-link" href={repository + "/tree/main/" + feature.evidence}>
                {t("Khám phá","Explore")} <IconArrowRight />
              </a>
            </Card>;
          })}
        </div>
        <p className="landing-section-note">{t("Các nhóm chức năng lấy từ danh mục OpenVietGIS hiện có. Mức hỗ trợ tùy bản build, quyền và kết quả nghiệm thu.", "Capabilities follow the existing OpenVietGIS registry. Support varies by build, permissions and qualification.")}</p>
        <Button type="outline" href={official + "/features"}>{t("Xem toàn bộ tính năng","View all features")} <IconArrowRight /></Button>
      </section>

      <section className="landing-section landing-gallery-section" id="workflow">
        <div className="landing-container">
          <div className="landing-section-heading">
            <div><span className="landing-kicker">PRODUCT GALLERY</span><h2>{t("Không gian làm việc thực tế.","See the workspace in action.")}</h2></div>
            <p>{t("Ảnh chụp trực tiếp từ GIS Studio với dữ liệu địa lý công khai, không sử dụng hình ảnh mô phỏng sản phẩm.", "Actual GIS Studio screenshots with public geographic data, not fabricated product visuals.")}</p>
          </div>
          <div className="landing-gallery-grid">
            {captureData.map(item => <figure className="landing-gallery-card" key={item.id}>
              <button type="button" className="gallery-image-button" onClick={() => setCapture(item)}
                aria-label={t("Xem ảnh lớn: ","View full image: ") + item[lang]}>
                <img src={item.src} width="1440" height="900" alt={item[lang]} loading="lazy" />
              </button>
              <figcaption><div><h3>{item[lang]}</h3><p>{lang === "vi" ? item.detailVi : item.detailEn}</p></div>
                <Button type="text" icon={<IconLaunch />} onClick={() => setCapture(item)}
                  aria-label={t("Phóng to ảnh","Enlarge screenshot")} />
              </figcaption>
            </figure>)}
          </div>
          <p className="landing-section-note">Natural Earth · {t("Dữ liệu công khai · Ảnh chụp OpenVietGIS 30/11/2026 · API kiểm thử.", "Public data · OpenVietGIS captures, 30 Nov 2026 · test API.")} <a href={repository + "/blob/main/apps/web-next/public/brand/product/README.md"}>{t("Nguồn ảnh","Provenance")} <IconLaunch /></a></p>
        </div>
      </section>

      <section className="landing-section landing-container" id="platforms">
        <div className="landing-section-heading">
          <div><span className="landing-kicker">ONE CORE / MULTIPLE PLATFORMS</span><h2>{t("Một nền tảng. Nhiều thiết bị.","One platform. Many devices.")}</h2></div>
          <p>{t("Trình duyệt, máy tính và thiết bị hiện trường cùng hướng đến một trải nghiệm nhất quán. Kiểm tra phiên bản thực tế trước khi cài đặt.", "A consistent product direction across browsers, desktops and field devices. Verify release availability before installation.")}</p>
        </div>
        <div className="landing-platform-grid">
          <Card className="landing-platform-card" bordered={true}>
            <div className="platform-top"><IconPublic /><Tag color="arcoblue">Web</Tag></div>
            <h3>WebGIS</h3><p>{t("Truy cập từ trình duyệt, không cần cài đặt.","Use your browser. No installation needed.")}</p>
            <Button type="primary" href={official + "/app"}>{t("Mở WebGIS chính thức","Open official WebGIS")} <IconArrowRight /></Button>
          </Card>
          <Card className="landing-platform-card" bordered={true}>
            <div className="platform-top"><IconDesktop /><Tag color={hasStable ? "green" : "gray"}>{desktopStatus}</Tag></div>
            <h3>Desktop Studio</h3><p>{t("GIS, CAD và công cụ native. Kiểm tra hệ điều hành, chữ ký và checksum trong trung tâm tải xuống.","GIS, CAD and native tools. Check OS support, signatures and checksums in the download center.")}</p>
            <Button type="outline" href={official + "/download"} icon={<IconDownload />}>{t("Xem bộ cài","Browse downloads")}</Button>
          </Card>
          <Card className="landing-platform-card" bordered={true}>
            <div className="platform-top"><IconMobile /><Tag color="gray">{t("Đang tích hợp","In integration")}</Tag></div>
            <h3>Mobile</h3><p>{t("Thu thập dữ liệu, GNSS, khảo sát hiện trường và làm việc offline theo phạm vi đã hỗ trợ.","Field collection, GNSS, surveying and offline workflows within supported scope.")}</p>
            <Button type="outline" href={official + "/download"}>{t("Xem tình trạng","Check availability")} <IconArrowRight /></Button>
          </Card>
        </div>
        <p className="landing-section-note">{t("Tải xuống sử dụng trung tâm phát hành chính thức. Bản thử nghiệm không được quảng cáo là Stable.", "Downloads use the official release center. Preview builds are not advertised as Stable.")}</p>
      </section>

      <section className="landing-developer-section" id="developers">
        <div className="landing-container developer-layout">
          <div>
            <span className="landing-kicker">BUILD WITH OPENVIETGIS</span>
            <h2>{t("Nền tảng mở cho người xây dựng.","An open platform for builders.")}</h2>
            <p>{t("Mở rộng quy trình bằng SDK, plugin và MCP. Kết nối hệ thống hiện có hoặc phát triển module riêng trên hợp đồng chuẩn của OpenVietGIS.", "Extend workflows with SDKs, plugins and MCP. Integrate existing systems or build your own modules on OpenVietGIS contracts.")}</p>
            <div className="hero-actions">
              <Button type="primary" size="large" href={official + "/docs"} icon={<IconBook />}>{t("Tài liệu phát triển","Developer docs")}</Button>
              <Button type="outline" size="large" href={official + "/plugins"}>{t("Chợ ứng dụng","Plugin marketplace")} <IconArrowRight /></Button>
            </div>
            <a className="landing-inline-link developer-house" href={official + "/plugins"}>{t("Khám phá plugin Quản lý và đánh số nhà","Explore the House Numbering plugin")} <IconArrowRight /></a>
          </div>
          <div className="landing-architecture" aria-label={t("Sơ đồ kiến trúc mục tiêu","Target architecture")}>
            <div className="architecture-title"><IconCode /> OPENVIETGIS / ARCHITECTURE</div>
            <div className="architecture-hosts"><div><IconPublic /> Web</div><div><IconDesktop /> Desktop</div><div><IconMobile /> Mobile</div></div>
            <div className="architecture-link" aria-hidden="true" />
            <div className="architecture-node">SDK · API · IPC · FFI · MCP</div>
            <div className="architecture-link" aria-hidden="true" />
            <div className="architecture-core"><IconCode /><strong>Rust Core</strong><span>GIS / CAD / 3D / Processing / Sync</span></div>
            <div className="architecture-link" aria-hidden="true" />
            <div className="architecture-node">PostGIS · SQLite · Files</div>
            <small>{t("Kiến trúc mục tiêu SPEC 084 · không phải chứng nhận parity.", "SPEC 084 target architecture · not parity certification.")}</small>
          </div>
        </div>
      </section>

      <section className="landing-section landing-container" id="community">
        <div className="community-panel">
          <div><span className="landing-kicker">OPEN SOURCE / BUILT IN VIETNAM</span>
            <h2>{t("Cùng kiến tạo một thế giới mở.","Build an open world together.")}</h2>
            <p>{t("OpenVietGIS được phát triển vì cộng đồng. Hãy tham gia đóng góp mã nguồn, phản hồi và ý tưởng.", "OpenVietGIS is built for the community. Contribute code, feedback and ideas.")}</p>
          </div>
          <div className="hero-actions">
            <Button size="large" type="primary" href={repository} icon={<IconGithub />}>GitHub</Button>
            <Button size="large" type="outline" icon={<IconHeart />} onClick={() => setDonate(true)}>{t("Ủng hộ dự án","Donate")}</Button>
          </div>
        </div>
      </section>
    </main>

    <footer className="landing-footer">
      <div className="landing-container footer-grid">
        <div className="footer-brand"><Brand /><p>{t("Nền tảng địa không gian mã nguồn mở. Một lõi, nhiều nền tảng.", "Open-source geospatial platform. One core, multiple platforms.")}</p><small>AGPL-3.0 · {t("Phát triển tại Việt Nam","Built in Vietnam")}</small></div>
        <div><h3>{t("Sản phẩm","Product")}</h3><a href="#features">{t("Tính năng","Features")}</a><a href="#workflow">{t("Giao diện","Workspace")}</a><a href={official + "/download"}>{t("Tải xuống","Downloads")}</a><a href={official + "/plugins"}>Plugin Marketplace</a></div>
        <div><h3>{t("Phát triển","Develop")}</h3><a href={official + "/docs"}>{t("Tài liệu","Documentation")}</a><a href={repository}>GitHub</a><a href={doc("ROADMAP.md")}>Roadmap</a><a href={doc("SECURITY.md")}>{t("Bảo mật","Security")}</a></div>
        <div><h3>{t("Cộng đồng","Community")}</h3><a href={repository + "/issues"}>{t("Gửi phản hồi","Report issues")}</a><a href={doc("CONTRIBUTING.md")}>{t("Đóng góp","Contribute")}</a><a href={doc("LICENSE")}>{t("Giấy phép","License")}</a><Button type="text" size="small" icon={<IconHeart />} onClick={() => setDonate(true)}>{t("Ủng hộ","Donate")}</Button></div>
      </div>
      <div className="landing-container footer-bottom"><span>© OpenVietGIS · Open source</span><span>Frontend Lab · SPEC 084 · Preview</span></div>
    </footer>

    <Modal title={t("Ủng hộ OpenVietGIS","Support OpenVietGIS")} visible={donate}
      onCancel={() => setDonate(false)} footer={null} style={{width:440,maxWidth:"calc(100vw - 32px)"}} focusLock autoFocus escToExit>
      <div className="landing-donation-modal">
        <p>{t("Cảm ơn bạn đã đồng hành. Mọi đóng góp đều hoàn toàn tự nguyện.", "Thank you for supporting the project. All donations are voluntary.")}</p>
        <img src={donateQR} alt={t("Mã VietQR chính thức của OpenVietGIS","Official OpenVietGIS VietQR")} width="280" height="280" />
        <strong>VietinBank · VietQR / Napas 247</strong>
        <span>NGUYEN TRONG TRIEU</span>
        <p className="landing-section-note">{t("Quét mã và xác nhận người nhận trong ứng dụng ngân hàng. Mã QR lấy nguyên từ trang chính thức.", "Scan the code and verify the recipient in your banking app. The QR is reused from the official site.")}</p>
        <Button type="outline" href={donateQR} download="openvietgis-donate-qr.png" icon={<IconDownload />}>{t("Lưu ảnh QR","Save QR image")}</Button>
        <Button type="text" href={official + "/"}>{t("Thông tin tại website chính thức","Official website information")} <IconLaunch /></Button>
      </div>
    </Modal>
    <Modal title={capture?.[lang]} visible={capture !== null} onCancel={() => setCapture(null)}
      footer={null} style={{width:"min(1200px, calc(100vw - 32px))"}} focusLock escToExit>
      {capture && <figure className="landing-full-capture"><img src={capture.src} alt={capture[lang]} width="1440" height="900" /><figcaption>{t("Ảnh chụp thật · Natural Earth · môi trường kiểm thử","Actual screenshot · Natural Earth · test environment")} · <a href={capture.src} target="_blank" rel="noreferrer">{t("Mở ảnh gốc","Open original")} <IconLaunch /></a></figcaption></figure>}
    </Modal>
  </div>;
}
