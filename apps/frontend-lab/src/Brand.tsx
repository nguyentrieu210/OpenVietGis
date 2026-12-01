import mark from "./assets/brand-mark.svg";
export {mark as brandMark};
export function Brand({href="/", compact=false}: {href?:string; compact?:boolean}) {
  return <a className={"landing-brand"+(compact?" brand-compact":"")} href={href} aria-label="OpenVietGIS">
    <img src={mark} alt="" width={compact?26:32} height={compact?26:32}/>
    <span>OpenViet<span className="brand-accent">GIS</span></span>
  </a>;
}
