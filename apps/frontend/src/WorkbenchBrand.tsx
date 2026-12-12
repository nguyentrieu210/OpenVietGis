import brandMark from "./assets/brand-mark.svg";
import "./brand.css";

export function Brand({ onHome }: { onHome?: () => void }) {
  const contents = <>
    <img className="logo brand-mark" src={brandMark} width={40} height={40} alt="" />
    <span className="brand-wordmark"><b>OpenVietGIS</b><small>STUDIO · V1.0</small></span>
  </>;
  return onHome
    ? <button type="button" className="brand ovg-project-home" aria-label="Dự án OpenVietGIS"
        title="Dự án OpenVietGIS" onClick={onHome}>{contents}</button>
    : <div className="brand" aria-label="OpenVietGIS Studio">{contents}</div>;
}
