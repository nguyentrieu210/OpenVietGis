import brandMark from "../../frontend-lab/src/assets/brand-mark.svg";
import "./brand.css";

export function Brand(){
 return <div className="brand" aria-label="OpenVietGIS Studio">
  <img className="logo brand-mark" src={brandMark} width={40} height={40} alt=""/>
  <div className="brand-wordmark"><b>OpenVietGIS</b><small>STUDIO · V1.0</small></div>
 </div>;
}
