import {Select} from "@openvietgis/ui-react";

type Option = {name: string; eligible: boolean; detail: string};
type NativeLayer = {table: string; epsg: number; z: number; m: number};

export function localImportOptions(layers: NativeLayer[]): Option[] {
  return layers.map(layer => {
    const reason = layer.z !== 0 || layer.m !== 0 ? "Studio cần lớp XY hai chiều"
      : layer.epsg <= 0 ? "Thiếu mã EPSG nguồn" : "";
    return {name: layer.table, eligible: !reason, detail: reason || "EPSG:" + layer.epsg};
  });
}

export function singleLocalImportLayer(layers: NativeLayer[]) {
  const eligible = localImportOptions(layers).filter(layer => layer.eligible);
  return eligible.length === 1 ? eligible[0].name : "";
}

export function ImportLayerSelect({options, value, disabled, onChange}: {
  options: Option[]; value: string; disabled: boolean; onChange: (name: string) => void;
}) {
  return <label>Lớp trong tệp
    <Select value={value} disabled={disabled} onChange={e=>onChange(e.target.value)}>
      <option value="">{options.some(option=>option.eligible) ? "— chọn lớp —" : "Không có lớp có thể nhập"}</option>
      {options.map(option=><option key={option.name} disabled={!option.eligible} value={option.name}>
        {option.name} · {option.detail}
      </option>)}
    </Select>
  </label>;
}
