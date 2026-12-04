import {Button, Card} from "@openvietgis/ui-react/arco";
import {IconArrowRight, IconFolder, IconFolderAdd, IconPushpin, IconStorage} from "@openvietgis/ui-react/arco-icons";
import type {Project} from "./project-data";
import "./project-start-page.css";

type Lang = "vi" | "en";

type StartPageProps = {
  lang: Lang;
  recent?: readonly Project[];
  pinned?: readonly Project[];
  onOpen: (project: Project) => void;
  onBrowse: () => void;
  onBasemap?: () => void;
  onCreateOrganization?: () => void;
  onCreate?: () => void;
  setupNotice?: string;
  loadError?: string;
  onRetry?: () => void;
};

export function ProjectStartPage({lang, recent = [], pinned = [], onOpen, onBrowse, onBasemap, onCreateOrganization, onCreate, setupNotice, loadError, onRetry}: StartPageProps) {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const pinnedIds = new Set(pinned.map(project => project.id));
  const otherRecent = recent.filter(project => !pinnedIds.has(project.id));

  function projectRows(projects: readonly Project[], isPinned: boolean) {
    return <ul className="ovg-project-start-list">
      {projects.map(project => <li key={project.id}>
        <Button className="ovg-project-start-row" type="text" long
          icon={isPinned ? <IconPushpin aria-hidden="true" /> : <IconFolder aria-hidden="true" />}
          onClick={() => onOpen(project)} title={project.name}>
          <span className="ovg-project-start-name">{project.name}</span>
        </Button>
      </li>)}
    </ul>;
  }

  return <section className="ovg-project-start" aria-labelledby="ovg-project-start-title">
    <div className="ovg-project-start-content">
      <header className="ovg-project-start-header">
        <h1 id="ovg-project-start-title">{t("Trang dự án", "Project home")}</h1>
        <div className="ovg-project-start-actions">
          {onCreateOrganization && <Button type="primary" icon={<IconFolderAdd/>} onClick={onCreateOrganization}>{t("Tạo tổ chức", "Create organization")}</Button>}
          {!onCreateOrganization && onCreate && <Button type="primary" icon={<IconFolderAdd/>} onClick={onCreate}>{t("Tạo dự án", "Create project")}</Button>}
          <Button type={onCreateOrganization || onCreate ? "secondary" : "primary"} icon={<IconFolder />} onClick={onBrowse}>{t("Mở dự án", "Open project")}</Button>
          {onBasemap && <Button icon={<IconStorage />} onClick={onBasemap}>{t("Mở bản đồ nền", "Open basemap")}</Button>}
        </div>
      </header>
      {setupNotice && <p role="status">{setupNotice}</p>}
      {loadError && <p role="alert">{loadError} {onRetry && <Button type="text" onClick={onRetry}>{t("Thử lại", "Retry")}</Button>}</p>}
      <Card className="ovg-project-start-recent" title={<h2>{t("Dự án gần đây", "Recent projects")}</h2>}>
        {pinned.length > 0 && <div>
          <h3>{t("Đã ghim", "Pinned")}</h3>
          {projectRows(pinned, true)}
        </div>}
        {otherRecent.length > 0 && <div>
          {pinned.length > 0 && <h3>{t("Đã mở gần đây", "Recently opened")}</h3>}
          {projectRows(otherRecent, false)}
        </div>}
        {recent.length === 0 && pinned.length === 0 && <p>
          {t("Các dự án bạn mở hoặc ghim sẽ xuất hiện ở đây.", "Projects you open or pin will appear here.")}
        </p>}
      </Card>
    </div>
  </section>;
}

export function ProjectNews({lang, onBrowser}: {lang: Lang; onBrowser?: () => void}) {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  return <section className="ovg-project-start ovg-project-start-dock" aria-label={t("Tin cập nhật", "Updates")}>
    <h2>{t("Tin cập nhật", "Updates")}</h2>
    <article>
      <h3>{t("Trình duyệt và Lớp dữ liệu", "Browser and Layers")}</h3>
      <p>{t("Mở dự án từ khung Trình duyệt. Dùng khung Lớp dữ liệu để bật, tắt hoặc xem thông tin lớp.",
        "Open projects from the Browser panel. Use Layers to toggle visibility or inspect a layer.")}</p>
      {onBrowser && <Button type="text" className="ovg-project-start-inline" onClick={onBrowser}>
        {t("Mở Trình duyệt", "Open Browser")} <IconArrowRight aria-hidden="true" />
      </Button>}
    </article>
  </section>;
}

export function ProjectTemplates({lang, onCreate, onCreateOrganization}: {lang: Lang; onCreate?: () => void; onCreateOrganization?: () => void}) {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  return <section className="ovg-project-start ovg-project-start-dock" aria-label={t("Mẫu dự án", "Project templates")}>
    <h2>{t("Mẫu dự án", "Project templates")}</h2>
    {onCreateOrganization ? <Button className="ovg-project-start-row" type="outline" long icon={<IconFolderAdd />} onClick={onCreateOrganization}>{t("Tạo tổ chức", "Create organization")}</Button>
      : onCreate ? <Button className="ovg-project-start-row" type="outline" long
      icon={<IconFolderAdd />} onClick={onCreate}>{t("Dự án trống", "Blank project")}</Button>
      : <p>{t("Bạn cần quyền tạo dự án để dùng mẫu.", "Project creation permission is required to use templates.")}</p>}
  </section>;
}

export default ProjectStartPage;
